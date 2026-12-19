//! Addresses: making your own, and checking the ones you paste to send to.
//! A wrong coin or a typo is caught here, before anything is signed.

use super::keys::Coin;
use bitcoin::{
    base58,
    bech32::{self, segwit, Hrp},
    hashes::{hash160, Hash},
    ScriptBuf,
};
use tiny_keccak::{Hasher, Keccak};

fn hrp(coin: Coin, test: bool) -> &'static str {
    match (coin, test) {
        (Coin::Btc, false) => "bc",
        (Coin::Btc, true) => "tb",
        (Coin::Ltc, false) => "ltc",
        (Coin::Ltc, true) => "tltc",
        _ => "",
    }
}

/// Base58 version bytes: (pay to key hash, pay to script hash).
fn versions(coin: Coin, test: bool) -> (u8, u8) {
    match (coin, test) {
        (Coin::Btc, false) => (0x00, 0x05),
        (Coin::Btc, true) => (0x6f, 0xc4),
        (Coin::Ltc, false) => (0x30, 0x32),
        (Coin::Ltc, true) => (0x6f, 0x3a),
        (Coin::Doge, false) => (0x1e, 0x16),
        (Coin::Doge, true) => (0x71, 0xc4),
        _ => (0xff, 0xff),
    }
}

/// Your own receiving address from a public key hash.
pub fn own_address(coin: Coin, test: bool, pkh: &[u8; 20]) -> String {
    match coin {
        Coin::Doge => {
            let mut v = vec![versions(coin, test).0];
            v.extend_from_slice(pkh);
            base58::encode_check(&v)
        }
        _ => {
            let h = Hrp::parse(hrp(coin, test)).expect("hrp");
            segwit::encode(h, segwit::VERSION_0, pkh).expect("segwit")
        }
    }
}

/// The locking script for your own address.
pub fn own_script(coin: Coin, pkh: &[u8; 20]) -> ScriptBuf {
    match coin {
        Coin::Doge => p2pkh(pkh),
        _ => {
            let mut s = vec![0x00, 0x14];
            s.extend_from_slice(pkh);
            ScriptBuf::from_bytes(s)
        }
    }
}

fn p2pkh(h: &[u8]) -> ScriptBuf {
    let mut s = vec![0x76, 0xa9, 0x14];
    s.extend_from_slice(h);
    s.extend_from_slice(&[0x88, 0xac]);
    ScriptBuf::from_bytes(s)
}

fn p2sh(h: &[u8]) -> ScriptBuf {
    let mut s = vec![0xa9, 0x14];
    s.extend_from_slice(h);
    s.push(0x87);
    ScriptBuf::from_bytes(s)
}

fn coin_name(coin: Coin) -> &'static str {
    match coin {
        Coin::Btc => "Bitcoin",
        Coin::Ltc => "Litecoin",
        Coin::Doge => "Dogecoin",
        Coin::Eth => "Ethereum",
        Coin::Sol => "Solana",
    }
}

/// Checks an address for a UTXO coin and returns the script to pay it.
/// Gives a plain reason when it's the wrong coin or network.
pub fn utxo_script(coin: Coin, test: bool, text: &str) -> Result<ScriptBuf, String> {
    let a = text.trim();
    if a.is_empty() {
        return Err("Paste the address to send to.".into());
    }
    let name = coin_name(coin);
    // Segwit (bech32) addresses.
    if coin != Coin::Doge {
        let lower = a.to_lowercase();
        if lower.contains('1') && (lower.starts_with("bc1") || lower.starts_with("tb1") || lower.starts_with("ltc1") || lower.starts_with("tltc1")) {
            let (h, ver, prog) = segwit::decode(a).map_err(|_| format!("That {name} address has a typo in it."))?;
            if h.as_str() != hrp(coin, test) {
                return Err(wrong(coin, test, h.as_str()));
            }
            let v = ver.to_u8();
            let mut s = vec![if v == 0 { 0x00 } else { 0x50 + v }, prog.len() as u8];
            s.extend_from_slice(&prog);
            return Ok(ScriptBuf::from_bytes(s));
        }
    }
    // Base58 addresses.
    let raw = base58::decode_check(a).map_err(|_| {
        if a.starts_with("0x") { "That's an Ethereum address, not a ".to_string() + name + " one." } else { format!("That isn't a {name} address, or it has a typo in it.") }
    })?;
    if raw.len() != 21 {
        return Err(format!("That isn't a {name} address."));
    }
    let (pkh, sh) = versions(coin, test);
    // Litecoin also still accepts old-style 3... script addresses.
    let legacy_sh = coin == Coin::Ltc && !test && raw[0] == 0x05;
    if raw[0] == pkh {
        Ok(p2pkh(&raw[1..]))
    } else if raw[0] == sh || legacy_sh {
        Ok(p2sh(&raw[1..]))
    } else {
        Err(format!("That address is for a different coin or network, not {}{name}.", if test { "test " } else { "" }))
    }
}

fn wrong(coin: Coin, test: bool, hrp: &str) -> String {
    let what = match hrp {
        "bc" => "a Bitcoin",
        "tb" => "a Bitcoin test",
        "ltc" => "a Litecoin",
        "tltc" => "a Litecoin test",
        _ => "another coin's",
    };
    format!("That's {what} address. This is {}{}.", if test { "test " } else { "" }, coin_name(coin))
}

fn keccak(data: &[u8]) -> [u8; 32] {
    let mut k = Keccak::v256();
    k.update(data);
    let mut out = [0u8; 32];
    k.finalize(&mut out);
    out
}

pub fn keccak256(data: &[u8]) -> [u8; 32] {
    keccak(data)
}

/// Ethereum address with the mixed-case checksum (EIP-55).
pub fn eth_address(pubkey_uncompressed: &[u8; 65]) -> String {
    let h = keccak(&pubkey_uncompressed[1..]);
    checksum(&hex(&h[12..]))
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn checksum(lower: &str) -> String {
    let h = keccak(lower.as_bytes());
    let mut out = String::from("0x");
    for (i, c) in lower.chars().enumerate() {
        let nib = (h[i / 2] >> (if i % 2 == 0 { 4 } else { 0 })) & 0xf;
        out.push(if c.is_ascii_alphabetic() && nib >= 8 { c.to_ascii_uppercase() } else { c });
    }
    out
}

/// Checks an Ethereum address and returns its 20 bytes.
pub fn eth_parse(text: &str) -> Result<[u8; 20], String> {
    let a = text.trim();
    let body = a.strip_prefix("0x").or_else(|| a.strip_prefix("0X")).ok_or_else(|| {
        if a.starts_with("bc1") || a.starts_with("ltc1") || a.starts_with('D') { "That's not an Ethereum address. Ethereum addresses start with 0x.".to_string() } else { "Ethereum addresses start with 0x.".to_string() }
    })?;
    if body.len() != 40 || !body.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("That Ethereum address is the wrong length or has a typo in it.".into());
    }
    // Mixed case means it carries a checksum: it must match.
    let mixed = body.chars().any(|c| c.is_ascii_lowercase()) && body.chars().any(|c| c.is_ascii_uppercase());
    if mixed && checksum(&body.to_lowercase())[2..] != *body {
        return Err("That Ethereum address has a typo in it (its checksum doesn't match).".into());
    }
    let mut out = [0u8; 20];
    for i in 0..20 {
        out[i] = u8::from_str_radix(&body[i * 2..i * 2 + 2], 16).map_err(|_| "Typo in the address.")?;
    }
    if out == [0u8; 20] {
        return Err("That's the zero address. Anything sent there is lost.".into());
    }
    Ok(out)
}

pub fn sol_address(pubkey: &[u8; 32]) -> String {
    bs58::encode(pubkey).into_string()
}

/// Checks a Solana address (32 bytes in base58).
pub fn sol_parse(text: &str) -> Result<[u8; 32], String> {
    let a = text.trim();
    if a.starts_with("0x") {
        return Err("That's an Ethereum address, not a Solana one.".into());
    }
    let raw = bs58::decode(a).into_vec().map_err(|_| "That isn't a Solana address, or it has a typo in it.".to_string())?;
    if raw.len() != 32 {
        return Err("That isn't a Solana address.".into());
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&raw);
    Ok(out)
}

#[allow(dead_code)]
pub fn hash160(b: &[u8]) -> [u8; 20] {
    hash160::Hash::hash(b).to_byte_array()
}

#[allow(dead_code)]
fn _unused(_: bech32::Fe32) {}
