//! Reading a QR code from a picture (desktops have no camera to scan with), and
//! understanding payment codes: bitcoin:, litecoin:, dogecoin:, ethereum:, solana: or a bare address.

use serde::Serialize;

#[derive(Serialize, Default, Debug)]
pub struct Scanned {
    pub address: String,
    /// Amount in the coin's usual units, if the code asks for one.
    pub amount: Option<String>,
    pub label: Option<String>,
}

/// Finds and decodes the QR code in an image file.
pub fn read_qr(path: &str) -> Result<String, String> {
    let img = image::open(path).map_err(|_| "That file isn't a picture Vault can read (use PNG, JPG, WebP, GIF or BMP).".to_string())?;
    let mut tries = vec![img.to_luma8()];
    // Big photos: also try a smaller copy, which often decodes better.
    if img.width().max(img.height()) > 1400 {
        tries.push(img.resize(1200, 1200, image::imageops::FilterType::Triangle).to_luma8());
    }
    for gray in tries {
        for invert in [false, true] {
            let mut g = gray.clone();
            if invert {
                image::imageops::invert(&mut g);
            }
            let mut prep = rqrr::PreparedImage::prepare(g);
            for grid in prep.detect_grids() {
                if let Ok((_, text)) = grid.decode() {
                    return Ok(text.trim().to_string());
                }
            }
        }
    }
    Err("Couldn't find a QR code in that picture. Try a clearer or closer image of just the code.".into())
}

fn pct_decode(s: &str) -> String {
    fn hex(c: u8) -> Option<u8> {
        (c as char).to_digit(16).map(|d| d as u8)
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn params(q: &str) -> Vec<(String, String)> {
    q.split('&')
        .filter_map(|kv| {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            (!k.is_empty()).then(|| (k.to_lowercase(), pct_decode(v)))
        })
        .collect()
}

/// "2.5e18" or "2500000000000000000" -> integer.
fn big_number(s: &str) -> Option<u128> {
    let s = s.trim();
    if let Some((m, e)) = s.to_lowercase().split_once('e') {
        let exp: u32 = e.parse().ok()?;
        let (w, f) = m.split_once('.').unwrap_or((m, ""));
        if f.len() as u32 > exp {
            return None;
        }
        let digits = format!("{w}{f}");
        let n: u128 = digits.parse().ok()?;
        return n.checked_mul(10u128.checked_pow(exp - f.len() as u32)?);
    }
    s.parse().ok()
}

/// Which coin a payment code's scheme names, if any.
fn scheme_coin(scheme: &str) -> Option<&'static str> {
    Some(match scheme {
        "bitcoin" => "btc",
        "litecoin" => "ltc",
        "dogecoin" => "doge",
        "ethereum" => "eth",
        "solana" => "sol",
        _ => return None,
    })
}

fn coin_family(asset: &str) -> &str {
    match asset {
        "usdt" | "usdc" => "eth",
        a => a,
    }
}

fn nice_name(id: &str) -> &'static str {
    match id {
        "btc" => "Bitcoin",
        "ltc" => "Litecoin",
        "doge" => "Dogecoin",
        "eth" => "Ethereum",
        "sol" => "Solana",
        _ => "another coin",
    }
}

/// Understands what the QR code says for the coin being sent.
/// `token` is (contract in lowercase hex without 0x, decimals) for USDT and USDC.
pub fn parse_payment(asset: &str, text: &str, token: Option<(String, u32)>) -> Result<Scanned, String> {
    let t = text.trim();
    let (scheme, rest) = match t.split_once(':') {
        Some((s, r)) if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphabetic()) => (s.to_lowercase(), r.trim_start_matches("//")),
        _ => (String::new(), t),
    };
    if !scheme.is_empty() {
        match scheme_coin(&scheme) {
            Some(c) if c != coin_family(asset) => {
                return Err(format!("That QR code is a {} payment, not {}.", nice_name(c), nice_name(coin_family(asset))));
            }
            None => return Err("That QR code isn't a payment address.".into()),
            _ => {}
        }
    }
    let (target, query) = rest.split_once('?').unwrap_or((rest, ""));
    let ps = params(query);
    let get = |k: &str| ps.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
    let mut out = Scanned { label: get("label").or_else(|| get("message")), ..Default::default() };

    if coin_family(asset) == "eth" {
        // EIP-681: ethereum:<address>[@chain][/function]?params
        let (addr_part, func) = target.split_once('/').unwrap_or((target, ""));
        let addr = addr_part.split('@').next().unwrap_or("").trim();
        if func.eq_ignore_ascii_case("transfer") {
            // A token payment: the address in the path is the token contract.
            let contract = addr.trim_start_matches("0x").to_lowercase();
            let to = get("address").ok_or("That token payment code has no recipient.")?;
            match &token {
                Some((c, dec)) if *c == contract => {
                    out.address = to;
                    out.amount = get("uint256").and_then(|v| big_number(&v)).map(|n| super::eth::fmt_amount(n, *dec));
                }
                _ if asset == "eth" => return Err("That QR code asks for a token (like USDT or USDC), not ETH. Open that token in Vault and send from there.".into()),
                _ => return Err("That QR code is a payment in a different token.".into()),
            }
        } else {
            out.address = addr.to_string();
            if asset == "eth" {
                out.amount = get("value").and_then(|v| big_number(&v)).map(|n| super::eth::fmt_amount(n, 18));
            }
        }
    } else {
        out.address = target.trim().to_string();
        // QR codes often carry bech32 addresses in capitals (it makes a smaller code).
        let lower = out.address.to_lowercase();
        if out.address == out.address.to_uppercase()
            && ["bc1", "tb1", "ltc1", "tltc1"].iter().any(|p| lower.starts_with(p))
        {
            out.address = lower;
        }
        out.amount = get("amount");
    }
    if out.address.is_empty() {
        return Err("Couldn't find an address in that QR code.".into());
    }
    Ok(out)
}
