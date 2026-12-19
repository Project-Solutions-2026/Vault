//! Ethereum, plus USDT and USDC (ERC-20 tokens on Ethereum).
//! Talks to any Ethereum JSON-RPC server; builds and signs EIP-1559 transactions here.

use bitcoin::secp256k1::{Message, Secp256k1, SecretKey};
use serde_json::{json, Value};

use super::addr::keccak256;

pub struct Token {
    pub id: &'static str,
    pub symbol: &'static str,
    pub contract: [u8; 20],
    pub decimals: u32,
}

fn h20(s: &str) -> [u8; 20] {
    let mut out = [0u8; 20];
    for i in 0..20 {
        out[i] = u8::from_str_radix(&s[2 + i * 2..4 + i * 2], 16).unwrap_or(0);
    }
    out
}

/// USDT and USDC on Ethereum mainnet; on the Sepolia test network only Circle's test USDC exists.
pub fn tokens(test: bool) -> Vec<Token> {
    if test {
        vec![Token { id: "usdc", symbol: "USDC", contract: h20("0x1c7D4B196Cb0C7B01d743Fbc6116a902379C7238"), decimals: 6 }]
    } else {
        vec![
            Token { id: "usdt", symbol: "USDT", contract: h20("0xdAC17F958D2ee523a2206206994597C13D831ec7"), decimals: 6 },
            Token { id: "usdc", symbol: "USDC", contract: h20("0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48"), decimals: 6 },
        ]
    }
}

pub fn chain_id(test: bool) -> u64 {
    if test { 11_155_111 } else { 1 }
}

pub fn default_rpc(test: bool) -> &'static str {
    if test { "https://ethereum-sepolia-rpc.publicnode.com" } else { "https://ethereum-rpc.publicnode.com" }
}

pub fn explorer(test: bool) -> &'static str {
    if test { "https://sepolia.etherscan.io" } else { "https://etherscan.io" }
}

pub struct Rpc {
    http: reqwest::Client,
    url: String,
}

fn hexs(b: &[u8]) -> String {
    format!("0x{}", b.iter().map(|x| format!("{x:02x}")).collect::<String>())
}

fn q(v: &Value) -> u128 {
    v.as_str().and_then(|s| u128::from_str_radix(s.trim_start_matches("0x"), 16).ok()).unwrap_or(0)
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
        let v: Value = r.json().await.map_err(|_| "The Ethereum server sent something unexpected.".to_string())?;
        if let Some(e) = v.get("error") {
            return Err(format!("The Ethereum network said: {}", e["message"].as_str().unwrap_or("error")));
        }
        Ok(v["result"].clone())
    }

    pub async fn check_chain(&self, test: bool) -> Result<(), String> {
        let id = q(&self.call("eth_chainId", json!([])).await?);
        if id != chain_id(test) as u128 {
            return Err(format!("That Ethereum server is for a different network (chain {id})."));
        }
        Ok(())
    }

    pub async fn balance(&self, addr: &str) -> Result<u128, String> {
        Ok(q(&self.call("eth_getBalance", json!([addr, "latest"])).await?))
    }

    pub async fn token_balance(&self, token: &Token, owner: &[u8; 20]) -> Result<u128, String> {
        let mut data = vec![0x70, 0xa0, 0x82, 0x31]; // balanceOf(address)
        data.extend_from_slice(&[0u8; 12]);
        data.extend_from_slice(owner);
        let r = self.call("eth_call", json!([{ "to": hexs(&token.contract), "data": hexs(&data) }, "latest"])).await?;
        Ok(q(&r))
    }

    pub async fn nonce(&self, addr: &str) -> Result<u128, String> {
        Ok(q(&self.call("eth_getTransactionCount", json!([addr, "pending"])).await?))
    }

    /// (base fee per gas, priority fee per gas), in wei.
    pub async fn fees(&self) -> Result<(u128, u128), String> {
        let block = self.call("eth_getBlockByNumber", json!(["latest", false])).await?;
        let base = q(&block["baseFeePerGas"]);
        let tip = self.call("eth_maxPriorityFeePerGas", json!([])).await.map(|v| q(&v)).unwrap_or(1_000_000_000);
        Ok((base, tip.max(10_000_000)))
    }

    pub async fn estimate_gas(&self, from: &str, to: &[u8; 20], value: u128, data: &[u8]) -> Result<u128, String> {
        let r = self
            .call("eth_estimateGas", json!([{ "from": from, "to": hexs(to), "value": format!("0x{value:x}"), "data": hexs(data) }]))
            .await?;
        Ok(q(&r))
    }

    pub async fn send_raw(&self, raw: &[u8]) -> Result<String, String> {
        Ok(self.call("eth_sendRawTransaction", json!([hexs(raw)])).await?.as_str().unwrap_or_default().to_string())
    }

    /// "pending", "confirmed" or "failed".
    pub async fn status(&self, txid: &str) -> Result<String, String> {
        let r = self.call("eth_getTransactionReceipt", json!([txid])).await?;
        if r.is_null() {
            return Ok("pending".into());
        }
        Ok(if q(&r["status"]) == 1 { "confirmed".into() } else { "failed".into() })
    }
}

/// ERC-20 transfer(to, amount) call data.
pub fn transfer_data(to: &[u8; 20], amount: u128) -> Vec<u8> {
    let mut d = vec![0xa9, 0x05, 0x9c, 0xbb];
    d.extend_from_slice(&[0u8; 12]);
    d.extend_from_slice(to);
    d.extend_from_slice(&[0u8; 16]);
    d.extend_from_slice(&amount.to_be_bytes());
    d
}

// ---- RLP ----

fn rlp_bytes(b: &[u8]) -> Vec<u8> {
    if b.len() == 1 && b[0] < 0x80 {
        return b.to_vec();
    }
    let mut out = rlp_len(b.len(), 0x80);
    out.extend_from_slice(b);
    out
}

fn rlp_len(len: usize, offset: u8) -> Vec<u8> {
    if len < 56 {
        vec![offset + len as u8]
    } else {
        let lb: Vec<u8> = len.to_be_bytes().iter().copied().skip_while(|x| *x == 0).collect();
        let mut v = vec![offset + 55 + lb.len() as u8];
        v.extend(lb);
        v
    }
}

fn rlp_uint(n: u128) -> Vec<u8> {
    let b: Vec<u8> = n.to_be_bytes().iter().copied().skip_while(|x| *x == 0).collect();
    rlp_bytes(&b)
}

fn rlp_list(items: &[Vec<u8>]) -> Vec<u8> {
    let body: Vec<u8> = items.concat();
    let mut out = rlp_len(body.len(), 0xc0);
    out.extend(body);
    out
}

pub struct TxFields {
    pub chain_id: u64,
    pub nonce: u128,
    pub max_priority: u128,
    pub max_fee: u128,
    pub gas: u128,
    pub to: [u8; 20],
    pub value: u128,
    pub data: Vec<u8>,
}

/// Signs an EIP-1559 (type 2) transaction. Returns the raw bytes and the transaction hash.
pub fn sign(key: &SecretKey, t: &TxFields) -> (Vec<u8>, String) {
    let fields = vec![
        rlp_uint(t.chain_id as u128),
        rlp_uint(t.nonce),
        rlp_uint(t.max_priority),
        rlp_uint(t.max_fee),
        rlp_uint(t.gas),
        rlp_bytes(&t.to),
        rlp_uint(t.value),
        rlp_bytes(&t.data),
        rlp_list(&[]),
    ];
    let mut unsigned = vec![0x02];
    unsigned.extend(rlp_list(&fields));
    let h = keccak256(&unsigned);
    let secp = Secp256k1::new();
    let sig = secp.sign_ecdsa_recoverable(&Message::from_digest(h), key);
    let (rec, rs) = sig.serialize_compact();
    let strip = |b: &[u8]| b.iter().copied().skip_while(|x| *x == 0).collect::<Vec<u8>>();
    let mut all = fields;
    all.push(rlp_uint(rec.to_i32() as u128));
    all.push(rlp_bytes(&strip(&rs[..32])));
    all.push(rlp_bytes(&strip(&rs[32..])));
    let mut raw = vec![0x02];
    raw.extend(rlp_list(&all));
    let txh = keccak256(&raw);
    (raw, hexs(&txh))
}

/// "1.5" with 18 decimals -> 1500000000000000000.
pub fn parse_amount(text: &str, decimals: u32) -> Result<u128, String> {
    let t = text.trim().replace(',', "");
    if t.is_empty() {
        return Err("Enter an amount.".into());
    }
    let (w, f) = t.split_once('.').unwrap_or((&t, ""));
    if !w.chars().all(|c| c.is_ascii_digit()) || !f.chars().all(|c| c.is_ascii_digit()) {
        return Err("That amount isn't a number.".into());
    }
    if f.len() > decimals as usize {
        return Err(format!("Too many decimal places (at most {decimals})."));
    }
    let scale = 10u128.pow(decimals);
    let whole: u128 = if w.is_empty() { 0 } else { w.parse().map_err(|_| "Amount too large.")? };
    let frac: u128 = if f.is_empty() { 0 } else { format!("{f:0<width$}", width = decimals as usize).parse().map_err(|_| "Bad amount.")? };
    whole.checked_mul(scale).and_then(|x| x.checked_add(frac)).ok_or_else(|| "Amount too large.".to_string())
}

pub fn fmt_amount(v: u128, decimals: u32) -> String {
    let scale = 10u128.pow(decimals);
    let frac = format!("{:0width$}", v % scale, width = decimals as usize);
    let frac = frac.trim_end_matches('0');
    if frac.is_empty() { format!("{}", v / scale) } else { format!("{}.{frac}", v / scale) }
}

pub fn pubkey_addr(key: &SecretKey) -> (String, [u8; 20]) {
    let secp = Secp256k1::new();
    let pk = key.public_key(&secp).serialize_uncompressed();
    let a = super::addr::eth_address(&pk);
    let raw = super::addr::eth_parse(&a).unwrap_or([0u8; 20]);
    (a, raw)
}
