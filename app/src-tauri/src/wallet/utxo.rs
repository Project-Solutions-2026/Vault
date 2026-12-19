//! BTC, LTC and DOGE: finding your addresses, balance and history, choosing coins,
//! fees, and signing. Data comes from an Esplora server (mempool.space, litecoinspace.org,
//! or your own), BlockCypher (DOGE), or your own Blockbook server.

use std::collections::{BTreeMap, HashMap};

use bitcoin::{
    absolute::LockTime,
    consensus::encode::serialize_hex,
    hashes::Hash,
    script::{Builder, PushBytesBuf},
    secp256k1::{Message, Secp256k1, SecretKey},
    sighash::{EcdsaSighashType, SighashCache},
    transaction::Version,
    Amount, OutPoint, ScriptBuf, Sequence, Transaction, TxIn, TxOut, Txid, Witness,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{
    addr,
    keys::{self, Coin, Seed},
};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Utxo {
    pub txid: String,
    pub vout: u32,
    pub value: u64,
    pub confirmed: bool,
    pub chain: u32,
    pub index: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct HistoryItem {
    pub txid: String,
    /// Net change to the wallet in the coin's smallest unit (negative = sent, fee included).
    pub delta: i64,
    pub time: i64,
    pub confirmed: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct State {
    /// First unused receive address and next change address.
    pub recv: u32,
    pub change: u32,
    pub utxos: Vec<Utxo>,
    pub history: Vec<HistoryItem>,
    pub checked: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Esplora,
    BlockCypher,
    Blockbook,
}

#[derive(Clone, Debug)]
pub struct Source {
    pub kind: Kind,
    pub url: String,
}

/// The public servers used unless you set your own.
pub fn default_source(coin: Coin, test: bool) -> Option<Source> {
    let (kind, url) = match (coin, test) {
        (Coin::Btc, false) => (Kind::Esplora, "https://mempool.space/api"),
        (Coin::Btc, true) => (Kind::Esplora, "https://mempool.space/testnet4/api"),
        (Coin::Ltc, false) => (Kind::Esplora, "https://litecoinspace.org/api"),
        (Coin::Ltc, true) => (Kind::Esplora, "https://litecoinspace.org/testnet/api"),
        (Coin::Doge, false) => (Kind::BlockCypher, "https://api.blockcypher.com/v1/doge/main"),
        _ => return None,
    };
    Some(Source { kind, url: url.into() })
}

pub fn parse_source(v: &Value) -> Option<Source> {
    let url = v["url"].as_str()?.trim().trim_end_matches('/').to_string();
    if url.is_empty() {
        return None;
    }
    let kind = match v["kind"].as_str().unwrap_or("esplora") {
        "blockcypher" => Kind::BlockCypher,
        "blockbook" => Kind::Blockbook,
        _ => Kind::Esplora,
    };
    Some(Source { kind, url })
}

/// Smallest amount worth sending or keeping as change.
pub fn dust(coin: Coin) -> u64 {
    match coin {
        Coin::Doge => 1_000_000, // 0.01 DOGE
        _ => 546,
    }
}

/// How many unused addresses in a row to check before stopping.
fn gap(coin: Coin, chain: u32) -> u32 {
    match (coin, chain) {
        (Coin::Doge, 0) => 3, // BlockCypher's free limits are tight
        (Coin::Doge, _) => 2,
        (_, 0) => 10,
        _ => 5,
    }
}

pub fn address_of(seed: &Seed, coin: Coin, test: bool, chain: u32, index: u32) -> Result<(String, ScriptBuf), String> {
    let k = keys::utxo_key(seed, coin, test, chain, index)?;
    let h = keys::pubkey_hash(&k);
    Ok((addr::own_address(coin, test, &h), addr::own_script(coin, &h)))
}

// ------------------------------------------------------------------ talking to servers

pub struct Net {
    http: reqwest::Client,
    src: Source,
}

struct AddrInfo {
    used: bool,
    utxos: Vec<(String, u32, u64, bool)>,
    /// txid -> (net change for this address, time, confirmed)
    deltas: Vec<(String, i64, i64, bool)>,
}

impl Net {
    pub fn new(src: Source) -> Result<Net, String> {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(25))
            .user_agent("Vault")
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Net { http, src })
    }

    async fn get_json(&self, url: &str) -> Result<Value, String> {
        let r = self.http.get(url).send().await.map_err(|_| self.down())?;
        let code = r.status();
        if code.as_u16() == 429 {
            return Err("The server is busy (too many requests). Try again in a few minutes.".into());
        }
        if code.as_u16() == 400 || code.as_u16() == 404 {
            // Esplora answers 400/404 for an address it has never seen on some setups.
            return Ok(Value::Null);
        }
        if !code.is_success() {
            return Err(self.down());
        }
        r.json().await.map_err(|_| "The server sent something unexpected.".to_string())
    }

    fn down(&self) -> String {
        format!("Couldn't reach {}. Check your connection, or the server in Vault settings.", host(&self.src.url))
    }

    async fn addr_info(&self, address: &str) -> Result<AddrInfo, String> {
        let base = &self.src.url;
        match self.src.kind {
            Kind::Esplora => {
                let info = self.get_json(&format!("{base}/address/{address}")).await?;
                let n = info["chain_stats"]["tx_count"].as_u64().unwrap_or(0) + info["mempool_stats"]["tx_count"].as_u64().unwrap_or(0);
                if n == 0 {
                    return Ok(AddrInfo { used: false, utxos: vec![], deltas: vec![] });
                }
                let u = self.get_json(&format!("{base}/address/{address}/utxo")).await?;
                let utxos = u
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| Some((x["txid"].as_str()?.to_string(), x["vout"].as_u64()? as u32, x["value"].as_u64()?, x["status"]["confirmed"].as_bool().unwrap_or(false))))
                            .collect()
                    })
                    .unwrap_or_default();
                let txs = self.get_json(&format!("{base}/address/{address}/txs")).await?;
                let mut deltas = Vec::new();
                for t in txs.as_array().cloned().unwrap_or_default() {
                    let mut d: i64 = 0;
                    for o in t["vout"].as_array().cloned().unwrap_or_default() {
                        if o["scriptpubkey_address"].as_str() == Some(address) {
                            d += o["value"].as_i64().unwrap_or(0);
                        }
                    }
                    for i in t["vin"].as_array().cloned().unwrap_or_default() {
                        if i["prevout"]["scriptpubkey_address"].as_str() == Some(address) {
                            d -= i["prevout"]["value"].as_i64().unwrap_or(0);
                        }
                    }
                    let confirmed = t["status"]["confirmed"].as_bool().unwrap_or(false);
                    let time = t["status"]["block_time"].as_i64().unwrap_or(0) * 1000;
                    deltas.push((t["txid"].as_str().unwrap_or_default().to_string(), d, time, confirmed));
                }
                Ok(AddrInfo { used: true, utxos, deltas })
            }
            Kind::BlockCypher => {
                let v = self.get_json(&format!("{base}/addrs/{address}?limit=50")).await?;
                if v.is_null() || v["final_n_tx"].as_u64().unwrap_or(0) == 0 {
                    return Ok(AddrInfo { used: false, utxos: vec![], deltas: vec![] });
                }
                let mut utxos = Vec::new();
                let mut by_tx: BTreeMap<String, (i64, i64, bool)> = BTreeMap::new();
                for (list, confirmed) in [("txrefs", true), ("unconfirmed_txrefs", false)] {
                    for r in v[list].as_array().cloned().unwrap_or_default() {
                        let txid = r["tx_hash"].as_str().unwrap_or_default().to_string();
                        let value = r["value"].as_i64().unwrap_or(0);
                        let received = r["tx_input_n"].as_i64() == Some(-1);
                        let time = r["confirmed"].as_str().or(r["received"].as_str()).map(iso_ms).unwrap_or(0);
                        let e = by_tx.entry(txid.clone()).or_insert((0, time, confirmed));
                        e.0 += if received { value } else { -value };
                        if received && !r["spent"].as_bool().unwrap_or(false) && r["double_spend"].as_bool() != Some(true) {
                            utxos.push((txid, r["tx_output_n"].as_u64().unwrap_or(0) as u32, value as u64, confirmed));
                        }
                    }
                }
                let deltas = by_tx.into_iter().map(|(k, (d, t, c))| (k, d, t, c)).collect();
                Ok(AddrInfo { used: true, utxos, deltas })
            }
            Kind::Blockbook => {
                let v = self.get_json(&format!("{base}/api/v2/address/{address}?details=txs&pageSize=50")).await?;
                if v.is_null() || v["txs"].as_u64().unwrap_or(0) + v["unconfirmedTxs"].as_u64().unwrap_or(0) == 0 {
                    return Ok(AddrInfo { used: false, utxos: vec![], deltas: vec![] });
                }
                let u = self.get_json(&format!("{base}/api/v2/utxo/{address}")).await?;
                let utxos = u
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| {
                                Some((x["txid"].as_str()?.to_string(), x["vout"].as_u64()? as u32, x["value"].as_str()?.parse().ok()?, x["confirmations"].as_u64().unwrap_or(0) > 0))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let mut deltas = Vec::new();
                for t in v["transactions"].as_array().cloned().unwrap_or_default() {
                    let mut d: i64 = 0;
                    let has = |x: &Value| x["addresses"].as_array().map(|a| a.iter().any(|s| s.as_str() == Some(address))).unwrap_or(false);
                    for o in t["vout"].as_array().cloned().unwrap_or_default() {
                        if has(&o) {
                            d += o["value"].as_str().and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
                        }
                    }
                    for i in t["vin"].as_array().cloned().unwrap_or_default() {
                        if has(&i) {
                            d -= i["value"].as_str().and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
                        }
                    }
                    deltas.push((t["txid"].as_str().unwrap_or_default().to_string(), d, t["blockTime"].as_i64().unwrap_or(0) * 1000, t["confirmations"].as_u64().unwrap_or(0) > 0));
                }
                Ok(AddrInfo { used: true, utxos, deltas })
            }
        }
    }

    /// Fee rates for (slow, normal, fast), in the smallest unit per virtual byte.
    pub async fn fee_rates(&self, coin: Coin) -> Result<(f64, f64, f64), String> {
        let base = &self.src.url;
        let (s, n, f) = match self.src.kind {
            Kind::Esplora => {
                let v = self.get_json(&format!("{base}/fee-estimates")).await?;
                let g = |k: &str| v[k].as_f64();
                let fast = g("1").or(g("2")).unwrap_or(5.0);
                let normal = g("6").or(g("3")).unwrap_or(fast);
                let slow = g("144").or(g("25")).or(g("12")).unwrap_or(normal);
                (slow, normal, fast)
            }
            Kind::BlockCypher => {
                let v = self.get_json(base).await?;
                let per_byte = |k: &str| v[k].as_f64().map(|x| x / 1000.0);
                (per_byte("low_fee_per_kb").unwrap_or(1000.0), per_byte("medium_fee_per_kb").unwrap_or(1000.0), per_byte("high_fee_per_kb").unwrap_or(2000.0))
            }
            Kind::Blockbook => {
                let est = |n: u32| async move {
                    let v = self.get_json(&format!("{base}/api/v2/estimatefee/{n}")).await.ok()?;
                    // coins per kB -> smallest unit per byte
                    v["result"].as_str()?.parse::<f64>().ok().map(|x| x * 1e8 / 1000.0)
                };
                let fast = est(2).await.unwrap_or(1000.0);
                let normal = est(6).await.unwrap_or(fast);
                let slow = est(24).await.unwrap_or(normal);
                (slow, normal, fast)
            }
        };
        // Floors: 1 sat/vB, and Dogecoin's recommended 0.01 DOGE per kB.
        let floor = if coin == Coin::Doge { 1000.0 } else { 1.0 };
        let fix = |x: f64| if x.is_finite() { x.max(floor) } else { floor };
        let (s, n, f) = (fix(s), fix(n), fix(f));
        Ok((s.min(n), n, f.max(n)))
    }

    /// Sends a signed transaction. Returns its id.
    pub async fn broadcast(&self, hex: &str) -> Result<String, String> {
        let base = &self.src.url;
        let (r, json_reply) = match self.src.kind {
            Kind::Esplora => (self.http.post(format!("{base}/tx")).body(hex.to_string()).send().await, false),
            Kind::BlockCypher => (self.http.post(format!("{base}/txs/push")).json(&json!({ "tx": hex })).send().await, true),
            Kind::Blockbook => (self.http.post(format!("{base}/api/v2/sendtx/")).body(hex.to_string()).send().await, true),
        };
        let r = r.map_err(|_| self.down())?;
        let ok = r.status().is_success();
        let text = r.text().await.unwrap_or_default();
        if !ok {
            return Err(format!("The network refused the transaction: {}", text.chars().take(200).collect::<String>()));
        }
        if !json_reply {
            return Ok(text.trim().to_string());
        }
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        Ok(v["tx"]["hash"].as_str().or(v["result"].as_str()).unwrap_or_default().to_string())
    }
}

fn host(url: &str) -> String {
    url.split("://").nth(1).unwrap_or(url).split('/').next().unwrap_or(url).to_string()
}

fn iso_ms(s: &str) -> i64 {
    // "2026-12-17T21:05:33Z" -> ms. Good enough for showing a date.
    let p: Vec<i64> = s.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).take(6).filter_map(|x| x.parse().ok()).collect();
    if p.len() < 6 {
        return 0;
    }
    let (y, m, d) = (p[0], p[1], p[2]);
    let (y2, m2) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * m2 + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    ((days * 86400) + p[3] * 3600 + p[4] * 60 + p[5]) * 1000
}

// ------------------------------------------------------------------ refreshing

/// Walks your receive and change addresses and gathers balance, coins and history.
pub async fn refresh(seed: &Seed, coin: Coin, test: bool, src: Source, prev: &State) -> Result<State, String> {
    let net = Net::new(src)?;
    let mut utxos = Vec::new();
    let mut by_tx: HashMap<String, (i64, i64, bool)> = HashMap::new();
    let mut next = [0u32; 2];
    for chain in [0u32, 1] {
        let known = if chain == 0 { prev.recv } else { prev.change };
        let mut unused_run = 0;
        let mut i = 0u32;
        // Always look at least as far as addresses already handed out.
        while unused_run < gap(coin, chain) || i < known {
            let (a, _) = address_of(seed, coin, test, chain, i)?;
            let info = net.addr_info(&a).await?;
            if info.used {
                unused_run = 0;
                next[chain as usize] = i + 1;
                for (txid, vout, value, confirmed) in info.utxos {
                    utxos.push(Utxo { txid, vout, value, confirmed, chain, index: i });
                }
                for (txid, d, time, confirmed) in info.deltas {
                    let e = by_tx.entry(txid).or_insert((0, time, confirmed));
                    e.0 += d;
                    if e.1 == 0 {
                        e.1 = time;
                    }
                }
            } else {
                unused_run += 1;
            }
            i += 1;
            if i > 500 {
                break;
            }
        }
    }
    let mut history: Vec<HistoryItem> = by_tx.into_iter().map(|(txid, (delta, time, confirmed))| HistoryItem { txid, delta, time, confirmed }).collect();
    history.sort_by(|a, b| (!a.confirmed, a.time).cmp(&(!b.confirmed, b.time)).reverse());
    Ok(State {
        recv: next[0].max(prev.recv),
        change: next[1].max(prev.change),
        utxos,
        history,
        checked: crate::now_ms(),
    })
}

pub fn balances(st: &State) -> (u64, u64) {
    let c = st.utxos.iter().filter(|u| u.confirmed).map(|u| u.value).sum();
    let p = st.utxos.iter().filter(|u| !u.confirmed).map(|u| u.value).sum();
    (c, p)
}

// ------------------------------------------------------------------ building and signing

pub struct Plan {
    pub inputs: Vec<Utxo>,
    pub amount: u64,
    pub fee: u64,
    pub change: u64,
}

fn out_size(spk: &ScriptBuf) -> f64 {
    (8 + 1 + spk.len()) as f64
}

/// Estimated size in virtual bytes.
fn size(coin: Coin, inputs: usize, outs: &[f64]) -> f64 {
    let o: f64 = outs.iter().sum();
    match coin {
        Coin::Doge => 10.0 + 148.0 * inputs as f64 + o,
        _ => 10.5 + 68.0 * inputs as f64 + o,
    }
}

/// Picks coins for a payment. `max` sends everything (fee taken from the amount).
pub fn plan(coin: Coin, st: &State, to: &ScriptBuf, amount: u64, rate: f64, max: bool) -> Result<Plan, String> {
    let mut coins: Vec<Utxo> = st.utxos.clone();
    // Confirmed first, then largest first.
    coins.sort_by(|a, b| (b.confirmed, b.value).cmp(&(a.confirmed, a.value)));
    let to_size = out_size(to);
    let change_size = out_size(&addr::own_script(coin, &[0u8; 20]));
    if coins.is_empty() {
        return Err("There's nothing to send yet.".into());
    }
    if max {
        let total: u64 = coins.iter().map(|u| u.value).sum();
        let fee = (size(coin, coins.len(), &[to_size]) * rate).ceil() as u64;
        if total <= fee + dust(coin) {
            return Err("The balance is too small to cover the network fee.".into());
        }
        return Ok(Plan { amount: total - fee, fee, change: 0, inputs: coins });
    }
    if amount < dust(coin) {
        return Err(format!("That's below the smallest amount the network accepts ({}).", fmt_units(coin, dust(coin))));
    }
    let mut picked = Vec::new();
    let mut total = 0u64;
    for u in coins {
        total += u.value;
        picked.push(u);
        let fee_with_change = (size(coin, picked.len(), &[to_size, change_size]) * rate).ceil() as u64;
        if total >= amount + fee_with_change {
            let change = total - amount - fee_with_change;
            if change >= dust(coin) {
                return Ok(Plan { inputs: picked, amount, fee: fee_with_change, change });
            }
            // Change too small to keep: it goes to the fee instead.
            let fee = total - amount;
            return Ok(Plan { inputs: picked, amount, fee, change: 0 });
        }
        let fee_no_change = (size(coin, picked.len(), &[to_size]) * rate).ceil() as u64;
        if total >= amount + fee_no_change {
            return Ok(Plan { inputs: picked, amount, fee: total - amount, change: 0 });
        }
    }
    Err("Not enough to cover that amount plus the network fee.".into())
}

/// Builds and signs the transaction for a plan. Returns its hex.
pub fn sign(seed: &Seed, coin: Coin, test: bool, plan: &Plan, to: &ScriptBuf, change_index: u32) -> Result<String, String> {
    let secp = Secp256k1::new();
    let segwit = coin != Coin::Doge;
    let mut outputs = vec![TxOut { value: Amount::from_sat(plan.amount), script_pubkey: to.clone() }];
    if plan.change > 0 {
        let (_, spk) = address_of(seed, coin, test, 1, change_index)?;
        outputs.push(TxOut { value: Amount::from_sat(plan.change), script_pubkey: spk });
    }
    let sequence = if segwit { Sequence::ENABLE_RBF_NO_LOCKTIME } else { Sequence::MAX };
    let inputs = plan
        .inputs
        .iter()
        .map(|u| {
            Ok(TxIn {
                previous_output: OutPoint { txid: u.txid.parse::<Txid>().map_err(|_| "Bad coin id".to_string())?, vout: u.vout },
                script_sig: ScriptBuf::new(),
                sequence,
                witness: Witness::new(),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let mut tx = Transaction { version: if segwit { Version::TWO } else { Version::ONE }, lock_time: LockTime::ZERO, input: inputs, output: outputs };

    let keys: Vec<SecretKey> = plan.inputs.iter().map(|u| keys::utxo_key(seed, coin, test, u.chain, u.index)).collect::<Result<_, _>>()?;
    if segwit {
        let mut sigs = Vec::new();
        {
            let mut cache = SighashCache::new(&tx);
            for (i, (u, k)) in plan.inputs.iter().zip(&keys).enumerate() {
                let spk = addr::own_script(coin, &keys::pubkey_hash(k));
                let h = cache.p2wpkh_signature_hash(i, &spk, Amount::from_sat(u.value), EcdsaSighashType::All).map_err(|e| e.to_string())?;
                let sig = secp.sign_ecdsa_low_r(&Message::from_digest(h.to_byte_array()), k);
                let mut der = sig.serialize_der().to_vec();
                der.push(EcdsaSighashType::All as u8);
                sigs.push((der, k.public_key(&secp).serialize().to_vec()));
            }
        }
        for (i, (der, pk)) in sigs.into_iter().enumerate() {
            tx.input[i].witness = Witness::from_slice(&[der, pk]);
        }
    } else {
        let mut script_sigs = Vec::new();
        {
            let cache = SighashCache::new(&tx);
            for (i, k) in keys.iter().enumerate() {
                let spk = addr::own_script(coin, &keys::pubkey_hash(k));
                let h = cache.legacy_signature_hash(i, &spk, EcdsaSighashType::All as u32).map_err(|e| e.to_string())?;
                let sig = secp.sign_ecdsa_low_r(&Message::from_digest(h.to_byte_array()), k);
                let mut der = sig.serialize_der().to_vec();
                der.push(EcdsaSighashType::All as u8);
                let pk = k.public_key(&secp).serialize();
                let s = Builder::new()
                    .push_slice(PushBytesBuf::try_from(der).map_err(|e| e.to_string())?)
                    .push_slice(pk)
                    .into_script();
                script_sigs.push(s);
            }
        }
        for (i, s) in script_sigs.into_iter().enumerate() {
            tx.input[i].script_sig = s;
        }
    }
    Ok(serialize_hex(&tx))
}

/// Amount in coins, for messages.
pub fn fmt_units(coin: Coin, v: u64) -> String {
    let sym = match coin {
        Coin::Btc => "BTC",
        Coin::Ltc => "LTC",
        _ => "DOGE",
    };
    let whole = v / 100_000_000;
    let frac = format!("{:08}", v % 100_000_000);
    let frac = frac.trim_end_matches('0');
    if frac.is_empty() { format!("{whole} {sym}") } else { format!("{whole}.{frac} {sym}") }
}
