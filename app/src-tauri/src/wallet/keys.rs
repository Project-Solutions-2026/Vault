//! Vault keys: one BIP39 recovery phrase for every coin, on the standard paths, so the same
//! phrase opens the same accounts in Electrum, Exodus, Trezor, MetaMask and Phantom.
//!
//!   BTC  m/84'/0'/0'   native segwit (bc1...)         test: m/84'/1'/0' (tb1...)
//!   LTC  m/84'/2'/0'   native segwit (ltc1...)        test: m/84'/1'/0' (tltc1...)
//!   DOGE m/44'/3'/0'   legacy (D...)                  test: m/44'/1'/0' (n.../m...)
//!   ETH  m/44'/60'/0'/0/0 (0x...), also USDT and USDC
//!   SOL  m/44'/501'/0'/0' (SLIP-10 ed25519, as Phantom)

use bitcoin::{
    bip32::{ChildNumber, DerivationPath, Xpriv},
    hashes::{hash160, Hash},
    secp256k1::{Secp256k1, SecretKey},
    CompressedPublicKey, NetworkKind,
};
use bip39::{Language, Mnemonic};
use hmac::{Hmac, Mac};
use sha2::Sha512;
use std::str::FromStr;
use zeroize::Zeroizing;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Coin {
    Btc,
    Ltc,
    Doge,
    Eth,
    Sol,
}

pub fn new_phrase(words: usize) -> Result<Mnemonic, String> {
    Mnemonic::generate(words).map_err(|e| e.to_string())
}

/// Accepts a phrase typed any way: extra spaces, capitals, one word per line.
pub fn parse_phrase(text: &str) -> Result<Mnemonic, String> {
    let clean: String = text.split_whitespace().map(|w| w.to_lowercase()).collect::<Vec<_>>().join(" ");
    let count = clean.split(' ').filter(|w| !w.is_empty()).count();
    if ![12, 15, 18, 21, 24].contains(&count) {
        return Err(format!("A recovery phrase has 12 or 24 words. This has {count}."));
    }
    for w in clean.split(' ') {
        if Language::English.find_word(w).is_none() {
            return Err(format!("\"{w}\" isn't a recovery phrase word. Check the spelling."));
        }
    }
    Mnemonic::parse_normalized(&clean).map_err(|_| "Those words don't make a valid phrase. Check the order and spelling.".to_string())
}

/// The phrase as BIP39 numbers: each word's position in the English list, counting from 1.
pub fn phrase_numbers(m: &Mnemonic) -> Vec<usize> {
    m.word_indices().map(|i| i + 1).collect()
}

/// A phrase entered as BIP39 numbers (1 to 2048).
pub fn phrase_from_numbers(text: &str) -> Result<Mnemonic, String> {
    let list = Language::English.word_list();
    let mut words = Vec::new();
    for t in text.split(|c: char| !c.is_ascii_digit()).filter(|t| !t.is_empty()) {
        let n: usize = t.parse().map_err(|_| "Numbers only, please.".to_string())?;
        if !(1..=2048).contains(&n) {
            return Err(format!("{n} isn't a BIP39 number. They go from 1 to 2048."));
        }
        words.push(list[n - 1]);
    }
    parse_phrase(&words.join(" "))
}

pub struct Seed(pub Zeroizing<[u8; 64]>);

pub fn seed_of(m: &Mnemonic) -> Seed {
    Seed(Zeroizing::new(m.to_seed_normalized("")))
}

fn xpriv(seed: &Seed, path: &str) -> Result<Xpriv, String> {
    let secp = Secp256k1::new();
    let master = Xpriv::new_master(NetworkKind::Main, &seed.0[..]).map_err(|e| e.to_string())?;
    let path = DerivationPath::from_str(path).map_err(|e| e.to_string())?;
    master.derive_priv(&secp, &path).map_err(|e| e.to_string())
}

/// Account path for a UTXO coin.
pub fn account_path(coin: Coin, test: bool) -> &'static str {
    match (coin, test) {
        (_, true) if coin == Coin::Doge => "m/44'/1'/0'",
        (_, true) => "m/84'/1'/0'",
        (Coin::Btc, false) => "m/84'/0'/0'",
        (Coin::Ltc, false) => "m/84'/2'/0'",
        (Coin::Doge, false) => "m/44'/3'/0'",
        _ => "",
    }
}

/// The key for address `index` on chain 0 (receive) or 1 (change) of a UTXO coin.
pub fn utxo_key(seed: &Seed, coin: Coin, test: bool, chain: u32, index: u32) -> Result<SecretKey, String> {
    let acct = xpriv(seed, account_path(coin, test))?;
    let secp = Secp256k1::new();
    let k = acct
        .derive_priv(&secp, &[ChildNumber::from_normal_idx(chain).map_err(|e| e.to_string())?, ChildNumber::from_normal_idx(index).map_err(|e| e.to_string())?])
        .map_err(|e| e.to_string())?;
    Ok(k.private_key)
}

pub fn pubkey_hash(key: &SecretKey) -> [u8; 20] {
    let secp = Secp256k1::new();
    let pk = CompressedPublicKey(key.public_key(&secp));
    hash160::Hash::hash(&pk.to_bytes()).to_byte_array()
}

pub fn eth_key(seed: &Seed) -> Result<SecretKey, String> {
    Ok(xpriv(seed, "m/44'/60'/0'/0/0")?.private_key)
}

/// SLIP-10 ed25519 derivation (all steps hardened), as Phantom and Solflare use.
pub fn sol_key(seed: &Seed) -> Result<ed25519_dalek::SigningKey, String> {
    type H = Hmac<Sha512>;
    let mut mac = H::new_from_slice(b"ed25519 seed").map_err(|e| e.to_string())?;
    mac.update(&seed.0[..]);
    let i = mac.finalize().into_bytes();
    let (mut k, mut c) = (Zeroizing::new(i[..32].to_vec()), i[32..].to_vec());
    for idx in [44u32, 501, 0, 0] {
        let mut mac = H::new_from_slice(&c).map_err(|e| e.to_string())?;
        mac.update(&[0u8]);
        mac.update(&k);
        mac.update(&(idx | 0x8000_0000).to_be_bytes());
        let i = mac.finalize().into_bytes();
        k = Zeroizing::new(i[..32].to_vec());
        c = i[32..].to_vec();
    }
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&k);
    Ok(ed25519_dalek::SigningKey::from_bytes(&bytes))
}
