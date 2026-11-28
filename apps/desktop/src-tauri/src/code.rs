//! Código de contato: "ARCA-" + EndpointId em base32 (52 caracteres, sem ambiguidade de caixa).

use anyhow::{bail, Result};
use iroh::EndpointId;

const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

pub fn encode(id: &EndpointId) -> String {
    let bytes = id.as_bytes();
    let mut out = String::with_capacity(57);
    out.push_str("ARCA-");
    let mut buffer = 0u32;
    let mut bits = 0;
    for &b in bytes {
        buffer = (buffer << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(ALPHABET[((buffer >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(ALPHABET[((buffer << (5 - bits)) & 31) as usize] as char);
    }
    out
}

/// Aceita o código "ARCA-...", um link arcacast://add/..., ou o ID em hexadecimal.
pub fn decode(input: &str) -> Result<EndpointId> {
    let s = input.trim();
    let s = s.strip_prefix("arcacast://add/").or_else(|| s.strip_prefix("arcacast://watch/")).unwrap_or(s);
    let s = s.split(['?', '#', '/']).next().unwrap_or("");
    if s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit()) {
        return Ok(s.parse()?);
    }
    let body = s.strip_prefix("ARCA-").or_else(|| s.strip_prefix("arca-")).unwrap_or(s).to_ascii_lowercase();
    let mut bytes = Vec::with_capacity(32);
    let mut buffer = 0u32;
    let mut bits = 0;
    for c in body.bytes() {
        let Some(v) = ALPHABET.iter().position(|&a| a == c) else { bail!("código inválido") };
        buffer = (buffer << 5) | v as u32;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            bytes.push((buffer >> bits) as u8);
        }
    }
    let Ok(arr): Result<[u8; 32], _> = bytes.try_into() else { bail!("código com tamanho errado") };
    Ok(EndpointId::from_bytes(&arr)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let id = iroh::SecretKey::generate().public();
        let c = encode(&id);
        assert!(c.starts_with("ARCA-") && c.len() == 57, "{c}");
        assert_eq!(decode(&c).unwrap(), id);
        assert_eq!(decode(&format!("arcacast://add/{c}")).unwrap(), id);
        assert_eq!(decode(&id.to_string()).unwrap(), id);
        assert!(decode("ARCA-xyz").is_err());
    }
}
