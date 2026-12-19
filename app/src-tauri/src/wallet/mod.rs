//! Vault: a non-custodial wallet for BTC, LTC, DOGE, ETH (with USDT and USDC) and SOL.
//! Keys are made on this computer from one recovery phrase and never leave it.
//! Everything is locked with the Vault password.

pub mod addr;
pub mod eth;
pub mod keys;
pub mod scan;
pub mod sol;
pub mod store;
pub mod utxo;

use std::sync::Mutex;

use serde::Serialize;
use serde_json::{json, Value};
use tauri::AppHandle;
use zeroize::Zeroizing;

use keys::Coin;

static PENDING: Mutex<Option<Zeroizing<String>>> = Mutex::new(None);

// ---------------------------------------------------------------- assets

struct Asset {
    id: &'static str,
    name: &'static str,
    symbol: &'static str,
    coin: Coin,
    decimals: u32,
}

const ASSETS: &[Asset] = &[
    Asset { id: "btc", name: "Bitcoin", symbol: "BTC", coin: Coin::Btc, decimals: 8 },
    Asset { id: "ltc", name: "Litecoin", symbol: "LTC", coin: Coin::Ltc, decimals: 8 },
    Asset { id: "doge", name: "Dogecoin", symbol: "DOGE", coin: Coin::Doge, decimals: 8 },
    Asset { id: "eth", name: "Ethereum", symbol: "ETH", coin: Coin::Eth, decimals: 18 },
    Asset { id: "usdt", name: "Tether USD", symbol: "USDT", coin: Coin::Eth, decimals: 6 },
    Asset { id: "usdc", name: "USD Coin", symbol: "USDC", coin: Coin::Eth, decimals: 6 },
    Asset { id: "sol", name: "Solana", symbol: "SOL", coin: Coin::Sol, decimals: 9 },
];

fn asset(id: &str) -> Result<&'static Asset, String> {
    ASSETS.iter().find(|a| a.id == id).ok_or_else(|| "Unknown coin.".to_string())
}

fn test_mode() -> bool {
    store::with(|d| d.test).unwrap_or(false)
}

fn state_key(id: &str, test: bool) -> String {
    format!("{id}:{}", if test { "test" } else { "main" })
}

fn utxo_source(coin: Coin, id: &str, test: bool) -> Option<utxo::Source> {
    let own = store::with(|d| d.servers.get(&state_key(id, test)).cloned()).ok().flatten();
    own.as_ref().and_then(utxo::parse_source).or_else(|| utxo::default_source(coin, test))
}

fn rpc_url(id: &str, test: bool, default: &str) -> String {
    store::with(|d| d.servers.get(&state_key(id, test)).and_then(|v| v["url"].as_str().map(String::from)))
        .ok()
        .flatten()
        .filter(|u| !u.trim().is_empty())
        .unwrap_or_else(|| default.to_string())
}

fn available(a: &Asset, test: bool) -> bool {
    match a.coin {
        Coin::Doge => !test || utxo_source(Coin::Doge, "doge", true).is_some(),
        Coin::Eth if a.id != "eth" => eth::tokens(test).iter().any(|t| t.id == a.id),
        _ => true,
    }
}

fn seed() -> Result<keys::Seed, String> {
    let phrase = store::with(|d| Zeroizing::new(d.phrase.clone()))?;
    let m = keys::parse_phrase(&phrase)?;
    Ok(keys::seed_of(&m))
}

fn fmt(v: u128, decimals: u32) -> String {
    eth::fmt_amount(v, decimals)
}

fn explorer_tx(a: &Asset, test: bool, txid: &str) -> String {
    match (a.coin, test) {
        (Coin::Btc, false) => format!("https://mempool.space/tx/{txid}"),
        (Coin::Btc, true) => format!("https://mempool.space/testnet4/tx/{txid}"),
        (Coin::Ltc, false) => format!("https://litecoinspace.org/tx/{txid}"),
        (Coin::Ltc, true) => format!("https://litecoinspace.org/testnet/tx/{txid}"),
        (Coin::Doge, _) => format!("https://live.blockcypher.com/doge/tx/{txid}/"),
        (Coin::Eth, _) => format!("{}/tx/{txid}", eth::explorer(test)),
        (Coin::Sol, _) => sol::explorer_tx(test, txid),
    }
}

// ---------------------------------------------------------------- setting up

#[derive(Serialize)]
pub struct Status {
    exists: bool,
    unlocked: bool,
    test: bool,
}

#[tauri::command]
pub fn vault_status(app: AppHandle) -> Status {
    Status { exists: store::exists(&app), unlocked: store::is_unlocked(), test: test_mode() }
}

/// A brand-new recovery phrase to show and write down (kept here until it's confirmed).
#[tauri::command]
pub fn vault_new_phrase(words: usize) -> Result<Vec<String>, String> {
    let m = keys::new_phrase(if words == 24 { 24 } else { 12 })?;
    let out = m.words().map(String::from).collect();
    *PENDING.lock().map_err(|_| "busy")? = Some(Zeroizing::new(m.to_string()));
    Ok(out)
}

#[tauri::command]
pub fn vault_create(app: AppHandle, password: String) -> Result<(), String> {
    let phrase = PENDING.lock().map_err(|_| "busy")?.take().ok_or("Start again: the new phrase was lost.")?;
    store::create(&app, &password, store::WalletData { phrase: phrase.to_string(), created: crate::now_ms(), ..Default::default() })
}

/// Restores from a phrase you already have (as words, or as BIP39 numbers).
#[tauri::command]
pub fn vault_restore(app: AppHandle, password: String, text: String, numbers: bool) -> Result<(), String> {
    let m = if numbers { keys::phrase_from_numbers(&text)? } else { keys::parse_phrase(&text)? };
    store::create(&app, &password, store::WalletData { phrase: m.to_string(), created: crate::now_ms(), ..Default::default() })
}

#[tauri::command]
pub fn vault_unlock(app: AppHandle, password: String) -> Result<bool, String> {
    store::unlock(&app, &password)
}

#[tauri::command]
pub fn vault_lock() {
    store::lock();
}

#[tauri::command]
pub fn vault_change_password(app: AppHandle, old: String, new: String) -> Result<(), String> {
    store::change_password(&app, &old, &new)
}

#[tauri::command]
pub fn vault_delete(app: AppHandle, password: String) -> Result<(), String> {
    store::delete(&app, &password)
}

// ---------------------------------------------------------------- your recovery phrase

fn recovery_text(format: &str) -> Result<String, String> {
    let phrase = store::with(|d| Zeroizing::new(d.phrase.clone()))?;
    let m = keys::parse_phrase(&phrase)?;
    Ok(if format == "numbers" {
        keys::phrase_numbers(&m).iter().enumerate().map(|(i, n)| format!("{:>2}. {n}", i + 1)).collect::<Vec<_>>().join("\n")
    } else {
        m.words().enumerate().map(|(i, w)| format!("{:>2}. {w}", i + 1)).collect::<Vec<_>>().join("\n")
    })
}

/// Shows the recovery phrase, as words or as BIP39 numbers (needs the Vault password).
#[tauri::command]
pub fn vault_reveal(app: AppHandle, password: String, format: String) -> Result<String, String> {
    if !store::verify(&app, &password)? {
        return Err("That Vault password isn't right.".into());
    }
    recovery_text(&format)
}

/// Saves the recovery phrase to a .txt file you choose (needs the Vault password).
#[tauri::command]
pub fn vault_export(app: AppHandle, password: String, format: String, path: String) -> Result<(), String> {
    if !store::verify(&app, &password)? {
        return Err("That Vault password isn't right.".into());
    }
    let body = recovery_text(&format)?;
    let what = if format == "numbers" {
        "BIP39 word numbers (position in the BIP39 English word list, counting from 1)"
    } else {
        "recovery phrase (BIP39, English)"
    };
    let text = format!(
        "Vault (Project Solutions) - {what}\r\n\r\nAnyone with this can take your coins. Keep it offline and private.\r\nPaths: BTC m/84'/0'/0', LTC m/84'/2'/0', DOGE m/44'/3'/0', ETH m/44'/60'/0'/0/0, SOL m/44'/501'/0'/0'\r\n\r\n{}\r\n",
        body.replace('\n', "\r\n")
    );
    std::fs::write(&path, text).map_err(|e| format!("Couldn't save the file: {e}"))
}

// ---------------------------------------------------------------- balances

#[derive(Serialize)]
pub struct AssetView {
    id: String,
    name: String,
    symbol: String,
    balance: String,
    pending: String,
    checked: i64,
    available: bool,
}

#[derive(Serialize)]
pub struct HistoryView {
    txid: String,
    amount: String,
    incoming: bool,
    time: i64,
    status: String,
    link: String,
}

fn cached(id: &str, test: bool) -> Value {
    store::with(|d| d.coins.get(&state_key(id, test)).cloned().unwrap_or(Value::Null)).unwrap_or(Value::Null)
}

fn view_of(a: &Asset, test: bool) -> AssetView {
    let c = cached(a.id, test);
    let (bal, pend, checked) = match a.coin {
        Coin::Btc | Coin::Ltc | Coin::Doge => {
            let st: utxo::State = serde_json::from_value(c).unwrap_or_default();
            let (b, p) = utxo::balances(&st);
            (b as u128, p as u128, st.checked)
        }
        _ => (c["bal"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0), 0, c["checked"].as_i64().unwrap_or(0)),
    };
    AssetView {
        id: a.id.into(),
        name: a.name.into(),
        symbol: a.symbol.into(),
        balance: fmt(bal, a.decimals),
        pending: if pend > 0 { fmt(pend, a.decimals) } else { String::new() },
        checked,
        available: available(a, test),
    }
}

#[tauri::command]
pub fn vault_overview() -> Result<Vec<AssetView>, String> {
    let test = test_mode();
    store::with(|_| ())?;
    Ok(ASSETS.iter().map(|a| view_of(a, test)).collect())
}

fn eth_addr() -> Result<(String, [u8; 20]), String> {
    Ok(eth::pubkey_addr(&keys::eth_key(&seed()?)?))
}

fn sol_addr() -> Result<String, String> {
    Ok(addr::sol_address(&keys::sol_key(&seed()?)?.verifying_key().to_bytes()))
}

/// Checks the network for one coin and returns its balance and history.
#[tauri::command]
pub async fn vault_refresh(app: AppHandle, asset_id: String) -> Result<Value, String> {
    let a = asset(&asset_id)?;
    let test = test_mode();
    if !available(a, test) {
        return Err(format!("{} isn't available on the test networks.", a.name));
    }
    let key = state_key(a.id, test);
    match a.coin {
        Coin::Btc | Coin::Ltc | Coin::Doge => {
            let src = utxo_source(a.coin, a.id, test).ok_or("No server set for this coin.")?;
            let prev: utxo::State = serde_json::from_value(cached(a.id, test)).unwrap_or_default();
            let s = seed()?;
            let st = utxo::refresh(&s, a.coin, test, src, &prev).await?;
            store::update(&app, |d| { d.coins.insert(key, serde_json::to_value(&st).unwrap_or(Value::Null)); })?;
        }
        Coin::Eth => {
            let rpc = eth::Rpc::new(&rpc_url("eth", test, eth::default_rpc(test)))?;
            rpc.check_chain(test).await?;
            let (address, raw) = eth_addr()?;
            let bal = if a.id == "eth" {
                rpc.balance(&address).await?
            } else {
                let t = eth::tokens(test).into_iter().find(|t| t.id == a.id).ok_or("Not on this network.")?;
                rpc.token_balance(&t, &raw).await?
            };
            // Update the status of sends made from here.
            let sent = store::with(|d| d.sent.clone())?;
            let mut changed = Vec::new();
            for (i, s) in sent.iter().enumerate() {
                if s["chain"] == "eth" && s["test"] == test && s["status"] == "pending" {
                    if let Ok(st) = rpc.status(s["txid"].as_str().unwrap_or_default()).await {
                        if st != "pending" {
                            changed.push((i, st));
                        }
                    }
                }
            }
            store::update(&app, |d| {
                d.coins.insert(key, json!({ "bal": bal.to_string(), "checked": crate::now_ms() }));
                for (i, st) in changed {
                    d.sent[i]["status"] = json!(st);
                }
            })?;
        }
        Coin::Sol => {
            let rpc = sol::Rpc::new(&rpc_url("sol", test, sol::default_rpc(test)))?;
            let address = sol_addr()?;
            let bal = rpc.balance(&address).await?;
            let mut known: serde_json::Map<String, Value> = cached("sol", test)["deltas"].as_object().cloned().unwrap_or_default();
            let mut hist = Vec::new();
            for (sig, time, failed) in rpc.history(&address).await?.into_iter().take(15) {
                let d = match known.get(&sig).and_then(|v| v.as_i64()) {
                    Some(d) => d,
                    None => {
                        let d = rpc.delta(&sig, &address).await.unwrap_or(0);
                        known.insert(sig.clone(), json!(d));
                        d
                    }
                };
                hist.push(json!({ "txid": sig, "delta": d, "time": time, "failed": failed }));
            }
            store::update(&app, |d| {
                d.coins.insert(key, json!({ "bal": bal.to_string(), "checked": crate::now_ms(), "history": hist, "deltas": known }));
            })?;
        }
    }
    vault_coin(asset_id)
}

/// Balance and history for one coin, from what was last checked.
#[tauri::command]
pub fn vault_coin(asset_id: String) -> Result<Value, String> {
    let a = asset(&asset_id)?;
    let test = test_mode();
    let v = view_of(a, test);
    let c = cached(a.id, test);
    let mut history: Vec<HistoryView> = Vec::new();
    match a.coin {
        Coin::Btc | Coin::Ltc | Coin::Doge => {
            let st: utxo::State = serde_json::from_value(c).unwrap_or_default();
            for h in st.history.iter().take(50) {
                history.push(HistoryView {
                    txid: h.txid.clone(),
                    amount: fmt(h.delta.unsigned_abs() as u128, a.decimals),
                    incoming: h.delta >= 0,
                    time: h.time,
                    status: if h.confirmed { "confirmed".into() } else { "pending".into() },
                    link: explorer_tx(a, test, &h.txid),
                });
            }
        }
        Coin::Eth => {
            let sent = store::with(|d| d.sent.clone())?;
            for s in sent.iter().rev().filter(|s| s["asset"] == a.id && s["test"] == test).take(50) {
                history.push(HistoryView {
                    txid: s["txid"].as_str().unwrap_or_default().into(),
                    amount: s["amount"].as_str().unwrap_or_default().into(),
                    incoming: false,
                    time: s["time"].as_i64().unwrap_or(0),
                    status: s["status"].as_str().unwrap_or("pending").into(),
                    link: explorer_tx(a, test, s["txid"].as_str().unwrap_or_default()),
                });
            }
        }
        Coin::Sol => {
            for h in c["history"].as_array().cloned().unwrap_or_default() {
                let d = h["delta"].as_i64().unwrap_or(0);
                let txid = h["txid"].as_str().unwrap_or_default().to_string();
                history.push(HistoryView {
                    amount: fmt(d.unsigned_abs() as u128, 9),
                    incoming: d >= 0,
                    time: h["time"].as_i64().unwrap_or(0),
                    status: if h["failed"].as_bool().unwrap_or(false) { "failed".into() } else { "confirmed".into() },
                    link: explorer_tx(a, test, &txid),
                    txid,
                });
            }
        }
    }
    let explorer_address = match a.coin {
        Coin::Eth => eth_addr().ok().map(|(x, _)| format!("{}/address/{x}", eth::explorer(test))),
        _ => None,
    };
    Ok(json!({ "asset": v, "history": history, "explorer": explorer_address, "test": test }))
}

// ---------------------------------------------------------------- receiving

/// Your address for receiving, and its QR code. `next` moves on to a fresh address (BTC, LTC, DOGE).
#[tauri::command]
pub fn vault_receive(app: AppHandle, asset_id: String, next: bool) -> Result<Value, String> {
    let a = asset(&asset_id)?;
    let test = test_mode();
    let s = seed()?;
    let address = match a.coin {
        Coin::Btc | Coin::Ltc | Coin::Doge => {
            let key = state_key(a.id, test);
            let mut st: utxo::State = serde_json::from_value(cached(a.id, test)).unwrap_or_default();
            if next {
                st.recv += 1;
                let v = serde_json::to_value(&st).map_err(|e| e.to_string())?;
                store::update(&app, |d| { d.coins.insert(key, v); })?;
            }
            utxo::address_of(&s, a.coin, test, 0, st.recv)?.0
        }
        Coin::Eth => eth::pubkey_addr(&keys::eth_key(&s)?).0,
        Coin::Sol => addr::sol_address(&keys::sol_key(&s)?.verifying_key().to_bytes()),
    };
    let qr = qrcode::QrCode::new(address.as_bytes()).map_err(|e| e.to_string())?;
    let svg = qr.render::<qrcode::render::svg::Color>().min_dimensions(240, 240).dark_color(qrcode::render::svg::Color("#0e0f13")).light_color(qrcode::render::svg::Color("#ffffff")).build();
    // The squares themselves, so the download can draw a sharp picture.
    let w = qr.width();
    let colors = qr.to_colors();
    let modules: Vec<String> = (0..w).map(|y| (0..w).map(|x| if colors[y * w + x] == qrcode::Color::Dark { '1' } else { '0' }).collect()).collect();
    let note = match a.id {
        "usdt" | "usdc" => "This is your Ethereum address. Only send USDT or USDC on Ethereum (ERC-20) to it.",
        "eth" => "Only send ETH or Ethereum tokens to this address.",
        "sol" => "Only send SOL on the Solana network to this address.",
        _ => "",
    };
    Ok(json!({ "address": address, "qr": svg, "modules": modules, "note": note, "fresh": matches!(a.coin, Coin::Btc | Coin::Ltc | Coin::Doge) }))
}

/// Saves bytes (the QR code picture) to a path the person chose.
#[tauri::command]
pub fn vault_save_file(path: String, data: String) -> Result<(), String> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data.as_bytes()).map_err(|_| "Bad picture data.".to_string())?;
    std::fs::write(&path, bytes).map_err(|e| format!("Couldn't save the file: {e}"))
}

// ---------------------------------------------------------------- sending

/// Checks a pasted address for this coin.
#[tauri::command]
pub fn vault_check_address(asset_id: String, address: String) -> Result<String, String> {
    let a = asset(&asset_id)?;
    let test = test_mode();
    match a.coin {
        Coin::Btc | Coin::Ltc | Coin::Doge => addr::utxo_script(a.coin, test, &address).map(|_| "ok".into()),
        Coin::Eth => addr::eth_parse(&address).map(|_| "ok".into()),
        Coin::Sol => addr::sol_parse(&address).map(|_| "ok".into()),
    }
}

#[derive(Serialize, Default)]
pub struct Quote {
    amount: String,
    fee: String,
    #[serde(rename = "feeSymbol")]
    fee_symbol: String,
    total: String,
    note: String,
}

struct Prepared {
    quote: Quote,
    raw: Option<Vec<u8>>,
    hex: Option<String>,
    log_amount: String,
}

async fn prepare(app: &AppHandle, asset_id: &str, to: &str, amount: &str, speed: &str, max: bool, sign_it: bool) -> Result<Prepared, String> {
    let a = asset(asset_id)?;
    let test = test_mode();
    let s = seed()?;
    let pick = |r: (f64, f64, f64)| match speed {
        "slow" => r.0,
        "fast" => r.2,
        _ => r.1,
    };
    match a.coin {
        Coin::Btc | Coin::Ltc | Coin::Doge => {
            let script = addr::utxo_script(a.coin, test, to)?;
            let src = utxo_source(a.coin, a.id, test).ok_or("No server set for this coin.")?;
            let st: utxo::State = serde_json::from_value(cached(a.id, test)).unwrap_or_default();
            let net = utxo::Net::new(src.clone())?;
            let rate = pick(net.fee_rates(a.coin).await?);
            let value = if max { 0 } else { eth::parse_amount(amount, 8)? as u64 };
            let plan = utxo::plan(a.coin, &st, &script, value, rate, max)?;
            let quote = Quote {
                amount: fmt(plan.amount as u128, 8),
                fee: fmt(plan.fee as u128, 8),
                fee_symbol: a.symbol.into(),
                total: fmt((plan.amount + plan.fee) as u128, 8),
                note: if plan.inputs.iter().any(|u| !u.confirmed) { "Uses coins that aren't confirmed yet.".into() } else { String::new() },
            };
            let hex = if sign_it {
                // A change address that hasn't been used yet.
                let change_index = st.change;
                let hex = utxo::sign(&s, a.coin, test, &plan, &script, change_index)?;
                if plan.change > 0 {
                    let mut st2 = st.clone();
                    st2.change += 1;
                    let v = serde_json::to_value(&st2).map_err(|e| e.to_string())?;
                    store::update(app, |d| { d.coins.insert(state_key(a.id, test), v); })?;
                }
                Some(hex)
            } else {
                None
            };
            Ok(Prepared { log_amount: quote.amount.clone(), quote, raw: None, hex })
        }
        Coin::Eth => {
            let to20 = addr::eth_parse(to)?;
            let rpc = eth::Rpc::new(&rpc_url("eth", test, eth::default_rpc(test)))?;
            rpc.check_chain(test).await?;
            let key = keys::eth_key(&s)?;
            let (from, _) = eth::pubkey_addr(&key);
            let eth_bal = rpc.balance(&from).await?;
            let (base, tip) = rpc.fees().await?;
            let tip = match speed {
                "slow" => tip,
                "fast" => tip * 2 + 1_000_000_000,
                _ => tip + tip / 2,
            };
            let max_fee = base * 2 + tip;
            let token = eth::tokens(test).into_iter().find(|t| t.id == a.id);
            let (target, value, data, gas, sent_amount) = match &token {
                None => {
                    let gas = rpc.estimate_gas(&from, &to20, 0, &[]).await.unwrap_or(21_000).max(21_000);
                    let value = if max {
                        let cost = gas * max_fee;
                        if eth_bal <= cost {
                            return Err("The balance is too small to cover the network fee.".into());
                        }
                        eth_bal - cost
                    } else {
                        eth::parse_amount(amount, 18)?
                    };
                    (to20, value, vec![], gas, value)
                }
                Some(t) => {
                    let tbal = rpc.token_balance(t, &addr::eth_parse(&from)?).await?;
                    let units = if max { tbal } else { eth::parse_amount(amount, t.decimals)? };
                    if units == 0 {
                        return Err("Enter an amount.".into());
                    }
                    if units > tbal {
                        return Err(format!("You only have {} {}.", fmt(tbal, t.decimals), t.symbol));
                    }
                    let data = eth::transfer_data(&to20, units);
                    let gas = rpc.estimate_gas(&from, &t.contract, 0, &data).await?;
                    (t.contract, 0, data, gas + gas / 5, units)
                }
            };
            let fee_cap = gas * max_fee;
            let expected_fee = gas * (base + tip);
            if value + fee_cap > eth_bal {
                return Err(if token.is_some() {
                    format!("You need about {} ETH for the network fee. Add some ETH first.", fmt(fee_cap, 18))
                } else {
                    "Not enough ETH to cover that amount plus the network fee.".into()
                });
            }
            let quote = Quote {
                amount: fmt(sent_amount, a.decimals),
                fee: fmt(expected_fee, 18),
                fee_symbol: "ETH".into(),
                total: if token.is_none() { fmt(value + expected_fee, 18) } else { String::new() },
                note: format!("The fee can rise to at most {} ETH if the network gets busy.", fmt(fee_cap, 18)),
            };
            let raw = if sign_it {
                let nonce = rpc.nonce(&from).await?;
                let (raw, _) = eth::sign(&key, &eth::TxFields { chain_id: eth::chain_id(test), nonce, max_priority: tip, max_fee, gas, to: target, value, data });
                Some(raw)
            } else {
                None
            };
            Ok(Prepared { log_amount: quote.amount.clone(), quote, raw, hex: None })
        }
        Coin::Sol => {
            let to32 = addr::sol_parse(to)?;
            let rpc = sol::Rpc::new(&rpc_url("sol", test, sol::default_rpc(test)))?;
            let key = keys::sol_key(&s)?;
            let from = addr::sol_address(&key.verifying_key().to_bytes());
            if to32 == key.verifying_key().to_bytes() {
                return Err("That's your own address.".into());
            }
            let bal = rpc.balance(&from).await?;
            let lamports = if max {
                if bal <= sol::FEE {
                    return Err("The balance is too small to cover the network fee.".into());
                }
                bal - sol::FEE
            } else {
                eth::parse_amount(amount, 9)? as u64
            };
            if lamports == 0 {
                return Err("Enter an amount.".into());
            }
            if lamports + sol::FEE > bal {
                return Err("Not enough SOL to cover that amount plus the network fee.".into());
            }
            let left = bal - lamports - sol::FEE;
            if left > 0 && left < sol::MIN_NEW_ACCOUNT {
                return Err(format!("Solana needs at least {} SOL left in the account, or send everything with Max.", fmt(sol::MIN_NEW_ACCOUNT as u128, 9)));
            }
            if lamports < sol::MIN_NEW_ACCOUNT && !rpc.exists(&addr::sol_address(&to32)).await? {
                return Err(format!("That address is new on Solana, so it needs at least {} SOL to start.", fmt(sol::MIN_NEW_ACCOUNT as u128, 9)));
            }
            let quote = Quote {
                amount: fmt(lamports as u128, 9),
                fee: fmt(sol::FEE as u128, 9),
                fee_symbol: "SOL".into(),
                total: fmt((lamports + sol::FEE) as u128, 9),
                note: String::new(),
            };
            let raw = if sign_it { Some(sol::transfer(&key, &to32, lamports, &rpc.blockhash().await?)) } else { None };
            Ok(Prepared { log_amount: quote.amount.clone(), quote, raw, hex: None })
        }
    }
}

/// The amount, fee and total for a payment, before sending it.
#[tauri::command]
pub async fn vault_quote(app: AppHandle, asset_id: String, to: String, amount: String, speed: String, max: bool) -> Result<Quote, String> {
    Ok(prepare(&app, &asset_id, &to, &amount, &speed, max, false).await?.quote)
}

/// Sends a payment (needs the Vault password). Returns the transaction id and a link.
#[tauri::command]
pub async fn vault_send(app: AppHandle, password: String, asset_id: String, to: String, amount: String, speed: String, max: bool) -> Result<Value, String> {
    if !store::verify(&app, &password)? {
        return Err("That Vault password isn't right.".into());
    }
    let a = asset(&asset_id)?;
    let test = test_mode();
    let p = prepare(&app, &asset_id, &to, &amount, &speed, max, true).await?;
    let txid = match a.coin {
        Coin::Btc | Coin::Ltc | Coin::Doge => {
            let src = utxo_source(a.coin, a.id, test).ok_or("No server set for this coin.")?;
            utxo::Net::new(src)?.broadcast(p.hex.as_deref().unwrap_or_default()).await?
        }
        Coin::Eth => eth::Rpc::new(&rpc_url("eth", test, eth::default_rpc(test)))?.send_raw(p.raw.as_deref().unwrap_or_default()).await?,
        Coin::Sol => sol::Rpc::new(&rpc_url("sol", test, sol::default_rpc(test)))?.send(p.raw.as_deref().unwrap_or_default()).await?,
    };
    if a.coin == Coin::Eth {
        let entry = json!({ "chain": "eth", "asset": a.id, "test": test, "txid": txid, "amount": p.log_amount, "to": to.trim(), "time": crate::now_ms(), "status": "pending" });
        store::update(&app, |d| d.sent.push(entry))?;
    }
    Ok(json!({ "txid": txid, "link": explorer_tx(a, test, &txid) }))
}

/// Reads a QR code picture for sending: fills in the address, and the amount if the code has one.
#[tauri::command]
pub fn vault_scan_qr(asset_id: String, path: String) -> Result<scan::Scanned, String> {
    let a = asset(&asset_id)?;
    let text = scan::read_qr(&path)?;
    let token = eth::tokens(test_mode())
        .into_iter()
        .find(|t| t.id == a.id)
        .map(|t| (t.contract.iter().map(|b| format!("{b:02x}")).collect::<String>(), t.decimals));
    let out = scan::parse_payment(a.id, &text, token)?;
    // The address must suit this coin.
    vault_check_address(asset_id, out.address.clone())?;
    Ok(out)
}

// ---------------------------------------------------------------- settings

#[tauri::command]
pub fn vault_settings() -> Result<Value, String> {
    let test = test_mode();
    let servers = store::with(|d| d.servers.clone())?;
    let mut list = Vec::new();
    for id in ["btc", "ltc", "doge", "eth", "sol"] {
        let a = asset(id)?;
        let own = servers.get(&state_key(id, test)).cloned();
        let default = match a.coin {
            Coin::Eth => json!({ "kind": "rpc", "url": eth::default_rpc(test) }),
            Coin::Sol => json!({ "kind": "rpc", "url": sol::default_rpc(test) }),
            _ => utxo::default_source(a.coin, test)
                .map(|s| json!({ "kind": match s.kind { utxo::Kind::BlockCypher => "blockcypher", utxo::Kind::Blockbook => "blockbook", _ => "esplora" }, "url": s.url }))
                .unwrap_or(json!({ "kind": "blockbook", "url": "" })),
        };
        list.push(json!({ "id": id, "name": a.name, "own": own, "default": default }));
    }
    Ok(json!({ "test": test, "servers": list }))
}

/// Your own server for a coin (empty url goes back to the public default).
#[tauri::command]
pub fn vault_set_server(app: AppHandle, asset_id: String, kind: String, url: String) -> Result<(), String> {
    let test = test_mode();
    let url = url.trim().trim_end_matches('/').to_string();
    if !url.is_empty() && !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("The server address should start with https://".into());
    }
    store::update(&app, |d| {
        let k = state_key(&asset_id, test);
        if url.is_empty() {
            d.servers.remove(&k);
        } else {
            d.servers.insert(k, json!({ "kind": kind, "url": url }));
        }
    })
}

#[tauri::command]
pub fn vault_set_test(app: AppHandle, on: bool) -> Result<(), String> {
    store::update(&app, |d| d.test = on)
}

/// Debug check: signs BTC, LTC and DOGE payments from made-up coins and prints them with
/// the coins they spend, so an outside verifier can check every signature.
#[cfg(debug_assertions)]
pub fn sign_test() {
    let m = keys::parse_phrase("abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about").unwrap();
    let seed = keys::seed_of(&m);
    let mut out = Vec::new();
    for (coin, to, amount) in [
        (Coin::Btc, "bc1qxy2kgdygjrsqtzq2n0yrf2493p83kkfjhx0wlh", 150_000u64),
        (Coin::Btc, "bc1p5d7rjq7g6rdk2yhzks9smlaqtedr4dekq08ge8ztwac72sfr9rusxg3297", 20_000), // taproot recipient
        (Coin::Ltc, "ltc1qjmxnz78nmc8nq77wuxh25n2es7rzm5c2rkk4wh", 120_000),
        (Coin::Doge, "DBus3bamQjgJULBJtYXpEzDWQRwF5iwxgC", 500_000_000),
    ] {
        let st = utxo::State {
            recv: 2,
            change: 0,
            utxos: vec![
                utxo::Utxo { txid: "a".repeat(64), vout: 0, value: 100_000 * if coin == Coin::Doge { 10_000 } else { 1 }, confirmed: true, chain: 0, index: 0 },
                utxo::Utxo { txid: "b".repeat(64), vout: 3, value: 90_000 * if coin == Coin::Doge { 10_000 } else { 1 }, confirmed: true, chain: 0, index: 1 },
            ],
            history: vec![],
            checked: 0,
        };
        let script = addr::utxo_script(coin, false, to).unwrap();
        let rate = if coin == Coin::Doge { 1000.0 } else { 5.0 };
        let plan = utxo::plan(coin, &st, &script, amount, rate, false).unwrap();
        let hex = utxo::sign(&seed, coin, false, &plan, &script, 0).unwrap();
        let prevouts: Vec<Value> = plan
            .inputs
            .iter()
            .map(|u| {
                let (_, spk) = utxo::address_of(&seed, coin, false, u.chain, u.index).unwrap();
                json!({ "spk": spk.to_hex_string(), "value": u.value })
            })
            .collect();
        out.push(json!({ "coin": format!("{coin:?}"), "segwit": coin != Coin::Doge, "hex": hex, "prevouts": prevouts, "fee": plan.fee, "change": plan.change }));
    }
    // Max (send everything).
    let st = utxo::State { utxos: vec![utxo::Utxo { txid: "c".repeat(64), vout: 1, value: 50_000, confirmed: true, chain: 1, index: 4 }], ..Default::default() };
    let script = addr::utxo_script(Coin::Btc, false, "bc1qxy2kgdygjrsqtzq2n0yrf2493p83kkfjhx0wlh").unwrap();
    let plan = utxo::plan(Coin::Btc, &st, &script, 0, 3.0, true).unwrap();
    let hex = utxo::sign(&seed, Coin::Btc, false, &plan, &script, 0).unwrap();
    let (_, spk) = utxo::address_of(&seed, Coin::Btc, false, 1, 4).unwrap();
    out.push(json!({ "coin": "Btc (max)", "segwit": true, "hex": hex, "prevouts": [{ "spk": spk.to_hex_string(), "value": 50_000 }], "fee": plan.fee, "change": plan.change }));
    println!("{}", serde_json::to_string_pretty(&out).unwrap());
}

/// Debug check: signs fixed ETH, USDT and SOL transactions for comparison with the official libraries.
#[cfg(debug_assertions)]
pub fn chain_sign_test() {
    let m = keys::parse_phrase("abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about").unwrap();
    let seed = keys::seed_of(&m);
    let k = keys::eth_key(&seed).unwrap();
    let to = addr::eth_parse("0x742d35Cc6634C0532925a3b844Bc454e4438f44e").unwrap();
    let hexs = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    let (raw1, h1) = eth::sign(&k, &eth::TxFields { chain_id: 1, nonce: 7, max_priority: 1_500_000_000, max_fee: 40_000_000_000, gas: 21_000, to, value: 1_234_500_000_000_000_000, data: vec![] });
    let usdt = &eth::tokens(false)[0];
    let data = eth::transfer_data(&to, 25_500_000);
    let (raw2, h2) = eth::sign(&k, &eth::TxFields { chain_id: 1, nonce: 8, max_priority: 2_000_000_000, max_fee: 50_000_000_000, gas: 65_000, to: usdt.contract, value: 0, data });
    let s = keys::sol_key(&seed).unwrap();
    let to_sol = addr::sol_parse("9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM").unwrap();
    let mut bh = [0u8; 32];
    for (i, b) in bh.iter_mut().enumerate() {
        *b = i as u8 * 7 + 1;
    }
    let raw3 = sol::transfer(&s, &to_sol, 123_456_789, &bh);
    println!("{}", json!({ "eth": hexs(&raw1), "ethHash": h1, "usdt": hexs(&raw2), "usdtHash": h2, "sol": hexs(&raw3), "solBlockhash": bs58::encode(bh).into_string() }));
}

/// Debug check: derives the first address of every coin for the standard test phrase.
#[cfg(debug_assertions)]
pub fn self_test() {
    use bitcoin::secp256k1::Secp256k1;
    let m = keys::parse_phrase("abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about").unwrap();
    let seed = keys::seed_of(&m);
    for (coin, name) in [(Coin::Btc, "BTC"), (Coin::Ltc, "LTC"), (Coin::Doge, "DOGE")] {
        let k = keys::utxo_key(&seed, coin, false, 0, 0).unwrap();
        println!("{name}  {}", addr::own_address(coin, false, &keys::pubkey_hash(&k)));
    }
    let k = keys::eth_key(&seed).unwrap();
    let pk = k.public_key(&Secp256k1::new()).serialize_uncompressed();
    println!("ETH  {}", addr::eth_address(&pk));
    let s = keys::sol_key(&seed).unwrap();
    println!("SOL  {}", addr::sol_address(&s.verifying_key().to_bytes()));
}

#[cfg(debug_assertions)]
pub fn scan_test(asset_id: &str, path: &str) {
    let r = (|| -> Result<scan::Scanned, String> {
        let a = asset(asset_id)?;
        let text = scan::read_qr(path)?;
        let token = eth::tokens(false)
            .into_iter()
            .find(|t| t.id == a.id)
            .map(|t| (t.contract.iter().map(|b| format!("{b:02x}")).collect::<String>(), t.decimals));
        let out = scan::parse_payment(a.id, &text, token)?;
        vault_check_address(asset_id.to_string(), out.address.clone())?;
        Ok(out)
    })();
    println!("{asset_id} {path}: {r:?}");
}
