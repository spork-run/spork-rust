use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use std::time::{SystemTime, UNIX_EPOCH};

type HmacSha256 = Hmac<Sha256>;

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn encode_hex_lower(bytes: &[u8]) -> String {
    const LUT: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(LUT[(b >> 4) as usize] as char);
        out.push(LUT[(b & 0x0f) as usize] as char);
    }
    out
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Verify an X-Spork-Signature header (`t=<unix>,v1=<hex>`) in constant time.
pub fn verify_webhook_signature(
    raw_body: &[u8],
    signature_header: &str,
    webhook_secret: &str,
    tolerance_seconds: i64,
    now_unix: Option<i64>,
) -> bool {
    if signature_header.is_empty() || webhook_secret.is_empty() {
        return false;
    }
    let mut ts: Option<i64> = None;
    let mut sigs: Vec<String> = Vec::new();

    for part in signature_header.split(',') {
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        let k = k.trim();
        let v = v.trim();
        if k == "t" {
            if let Ok(parsed) = v.parse::<i64>() {
                if parsed > 0 {
                    ts = Some(parsed);
                }
            }
        } else if k == "v1" && is_hex64(v) && sigs.len() < 5 {
            sigs.push(v.to_ascii_lowercase());
        }
    }

    let Some(ts) = ts else {
        return false;
    };
    if sigs.is_empty() {
        return false;
    }

    let now = now_unix.unwrap_or_else(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    });
    if (now - ts).abs() > tolerance_seconds.max(1) {
        return false;
    }

    let Ok(mut mac) = HmacSha256::new_from_slice(webhook_secret.as_bytes()) else {
        return false;
    };
    mac.update(format!("{ts}.").as_bytes());
    mac.update(raw_body);
    let expected = encode_hex_lower(&mac.finalize().into_bytes());

    sigs.iter()
        .any(|s| ct_eq(s.as_bytes(), expected.as_bytes()))
}
