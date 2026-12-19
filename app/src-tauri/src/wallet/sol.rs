//! Solana: balance, recent history and SOL transfers through any Solana JSON-RPC server.
//! Transactions are built and signed here (legacy message with one system transfer).

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{json, Value};

/// Fee for a one-signature transaction, in lamports.
pub const FEE: u64 = 5_000;
/// The least a brand-new Solana account must hold (rent exemption for an empty account).
pub const MIN_NEW_ACCOUNT: u64 = 890_880;

pub fn default_rpc(test: bool) -> &'static str {
    if test { "https://api.devnet.solana.com" } else { "https://api.mainnet-beta.solana.com" }
}

pub fn explorer_tx(test: bool, sig: &str) -> String {
    format!("https://explorer.solana.com/tx/{sig}{}", if test { "?cluster=devnet" } else { "" })
}

pub struct Rpc {
    http: reqwest::Client,
    url: String,
}

impl Rpc {
    pub fn new(url: &str) -> Result<Rpc, String> {
        let http = reqwest::Client::builder().timeout(std::time::Duration::from_secs(25)).build().map_err(|e| e.to_string())?;
        Ok(Rpc { http, url: url.trim().to_string() })
    }

    async fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let host = self.url.split("://").nth(1).unwrap_or(&self.url).split('/').next().unwrap_or("").to_string();
        let r = self.http.post(&self.url).json(&body).send().await.map_err(|_| format!("Couldn't reach {host}. Check your connection, or the server in Vault settings."))?;
        if r.status().as_u16() == 429 {
            return Err("The Solana server is busy. Try again in a minute.".into());
        }
        let v: Value = r.json().await.map_err(|_| "The Solana server sent something unexpected.".to_string())?;
        if let Some(e) = v.get("error") {
            return Err(format!("The Solana network said: {}", e["message"].as_str().unwrap_or("error")));
        }
        Ok(v["result"].clone())
    }

    pub async fn balance(&self, addr: &str) -> Result<u64, String> {
        Ok(self.call("getBalance", json!([addr, { "commitment": "confirmed" }])).await?["value"].as_u64().unwrap_or(0))
    }

    /// Whether an account exists (holds any SOL) yet.
    pub async fn exists(&self, addr: &str) -> Result<bool, String> {
        Ok(self.balance(addr).await? > 0)
    }

    pub async fn blockhash(&self) -> Result<[u8; 32], String> {
        let r = self.call("getLatestBlockhash", json!([{ "commitment": "confirmed" }])).await?;
        let s = r["value"]["blockhash"].as_str().ok_or("No blockhash from the server")?;
        let raw = bs58::decode(s).into_vec().map_err(|_| "Bad blockhash")?;
        raw.try_into().map_err(|_| "Bad blockhash".to_string())
    }

    pub async fn send(&self, tx: &[u8]) -> Result<String, String> {
        let r = self.call("sendTransaction", json!([B64.encode(tx), { "encoding": "base64", "preflightCommitment": "confirmed" }])).await?;
        Ok(r.as_str().unwrap_or_default().to_string())
    }

    /// Recent transactions touching the address: (signature, time ms, failed).
    pub async fn history(&self, addr: &str) -> Result<Vec<(String, i64, bool)>, String> {
        let r = self.call("getSignaturesForAddress", json!([addr, { "limit": 25 }])).await?;
        Ok(r.as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter_map(|x| Some((x["signature"].as_str()?.to_string(), x["blockTime"].as_i64().unwrap_or(0) * 1000, !x["err"].is_null())))
            .collect())
    }

    /// The change to `addr` in a transaction, in lamports (fee included when it paid).
    pub async fn delta(&self, sig: &str, addr: &str) -> Result<i64, String> {
        let r = self.call("getTransaction", json!([sig, { "encoding": "json", "maxSupportedTransactionVersion": 0, "commitment": "confirmed" }])).await?;
        let keys = r["transaction"]["message"]["accountKeys"].as_array().cloned().unwrap_or_default();
        let Some(i) = keys.iter().position(|k| k.as_str() == Some(addr)) else { return Ok(0) };
        let pre = r["meta"]["preBalances"][i].as_i64().unwrap_or(0);
        let post = r["meta"]["postBalances"][i].as_i64().unwrap_or(0);
        Ok(post - pre)
    }
}

fn compact(n: usize, out: &mut Vec<u8>) {
    let mut v = n;
    loop {
        let mut b = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            break;
        }
    }
}

/// A signed SOL transfer.
pub fn transfer(key: &SigningKey, to: &[u8; 32], lamports: u64, blockhash: &[u8; 32]) -> Vec<u8> {
    let from = key.verifying_key().to_bytes();
    let system = [0u8; 32]; // 11111111111111111111111111111111
    let mut msg = vec![1u8, 0, 1]; // 1 signature; 0 read-only signed; 1 read-only unsigned
    compact(3, &mut msg);
    msg.extend_from_slice(&from);
    msg.extend_from_slice(to);
    msg.extend_from_slice(&system);
    msg.extend_from_slice(blockhash);
    compact(1, &mut msg); // one instruction
    msg.push(2); // program: system
    compact(2, &mut msg);
    msg.extend_from_slice(&[0, 1]);
    let mut data = 2u32.to_le_bytes().to_vec(); // Transfer
    data.extend_from_slice(&lamports.to_le_bytes());
    compact(data.len(), &mut msg);
    msg.extend_from_slice(&data);
    let sig = key.sign(&msg);
    let mut tx = Vec::new();
    compact(1, &mut tx);
    tx.extend_from_slice(&sig.to_bytes());
    tx.extend_from_slice(&msg);
    tx
}
