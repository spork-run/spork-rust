use crate::error::SporkError;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::time::{SystemTime, UNIX_EPOCH};

type HmacSha256 = Hmac<Sha256>;

/// HTTP header carrying Spork's HMAC-SHA256 webhook signature.
pub const WEBHOOK_SIGNATURE_HEADER: &str = "x-spork-signature";

/// Signed Spork webhook JSON payload.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WebhookEvent {
    #[serde(default)]
    pub event: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credits_used: Option<i64>,
}

fn decode_hex32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 {
        return None;
    }
    let bytes = s.as_bytes();
    let mut out = [0u8; 32];
    for i in 0..32 {
        let hi = hex_nibble(bytes[i * 2])?;
        let lo = hex_nibble(bytes[i * 2 + 1])?;
        out[i] = (hi << 4) | lo;
    }
    Some(out)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Verify an `X-Spork-Signature` header (`t=<unix>,v1=<hex>`) in constant time.
pub fn verify_webhook_signature(
    raw_body: &[u8],
    signature_header: &str,
    webhook_secret: &str,
    tolerance_seconds: i64,
    now_unix: Option<i64>,
) -> bool {
    if signature_header.is_empty() || webhook_secret.is_empty() || tolerance_seconds < 0 {
        return false;
    }
    let mut ts: Option<i64> = None;
    let mut sigs: Vec<[u8; 32]> = Vec::new();

    for part in signature_header.split(',') {
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        let k = k.trim();
        let v = v.trim();
        if k == "t" {
            if ts.is_some() {
                return false;
            }
            if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) {
                if let Ok(parsed) = v.parse::<i64>() {
                    if parsed > 0 {
                        ts = Some(parsed);
                    }
                }
            }
        } else if k == "v1" && sigs.len() < 5 {
            if let Some(decoded) = decode_hex32(v) {
                sigs.push(decoded);
            }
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
    if now.abs_diff(ts) > (tolerance_seconds as u64) {
        return false;
    }

    sigs.iter().any(|candidate| {
        let Ok(mut mac) = HmacSha256::new_from_slice(webhook_secret.as_bytes()) else {
            return false;
        };
        mac.update(format!("{ts}.").as_bytes());
        mac.update(raw_body);
        mac.verify_slice(candidate).is_ok()
    })
}

/// Verify `X-Spork-Signature` and deserialize the JSON `WebhookEvent`.
pub fn parse_webhook_event(
    raw_body: &[u8],
    signature_header: &str,
    webhook_secret: &str,
    tolerance_seconds: i64,
    now_unix: Option<i64>,
) -> Result<WebhookEvent, SporkError> {
    if !verify_webhook_signature(
        raw_body,
        signature_header,
        webhook_secret,
        tolerance_seconds,
        now_unix,
    ) {
        return Err(SporkError::InvalidConfig(
            "invalid or expired X-Spork-Signature header".to_string(),
        ));
    }
    Ok(serde_json::from_slice(raw_body)?)
}
