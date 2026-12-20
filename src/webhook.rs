use crate::error::SporkError;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::time::{SystemTime, UNIX_EPOCH};

type HmacSha256 = Hmac<Sha256>;

/// Standard Webhooks HTTP header carrying the unique delivery ID.
pub const WEBHOOK_ID_HEADER: &str = "webhook-id";

/// Standard Webhooks HTTP header carrying the Unix timestamp in seconds.
pub const WEBHOOK_TIMESTAMP_HEADER: &str = "webhook-timestamp";

/// Standard Webhooks HTTP header carrying the space-delimited `v1,<base64>` HMAC-SHA256 signature(s).
pub const WEBHOOK_SIGNATURE_HEADER: &str = "webhook-signature";

const MAX_WEBHOOK_ID_LENGTH: usize = 256;
const MAX_SIGNATURE_HEADER_LENGTH: usize = 4096;

/// Signed Spork webhook (`spork` format): `{"id", "event", "timestamp", "data"}`.
///
/// `parse_webhook_event` also copies `data.job_id`, `tool`, `status`, `url`, `expires_at`
/// and `credits_used` onto the top-level fields for convenience.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WebhookEvent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default)]
    pub event: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<WebhookEventData>,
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

/// Event payload: the tool's JSON response for `job.succeeded`. Unknown fields are kept in `extra`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WebhookEventData {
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credits_charged: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<i64>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl WebhookEvent {
    fn hoist_data(&mut self) {
        let Some(d) = self.data.as_ref() else { return };
        if self.job_id.is_none() {
            self.job_id = d.job_id.clone();
        }
        if self.tool.is_none() {
            self.tool = d.tool.clone();
        }
        if self.status.is_none() {
            self.status = d.status.clone();
        }
        if self.url.is_none() {
            self.url = d.url.clone();
        }
        if self.expires_at.is_none() {
            self.expires_at = d.expires_at.clone();
        }
        if self.credits_used.is_none() {
            self.credits_used = d.credits_used.or(d.credits_charged);
        }
    }
}

fn b64_val(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

fn decode_base64_strict(s: &str) -> Option<Vec<u8>> {
    let bytes = s.as_bytes();
    if bytes.is_empty() || bytes.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    let chunks = bytes.len() / 4;
    for (ci, chunk) in bytes.chunks_exact(4).enumerate() {
        let is_last = ci + 1 == chunks;
        let a = b64_val(chunk[0])?;
        let b = b64_val(chunk[1])?;
        let c_pad = chunk[2] == b'=';
        let d_pad = chunk[3] == b'=';
        if (c_pad || d_pad) && !is_last {
            return None;
        }
        if c_pad && !d_pad {
            return None;
        }
        if c_pad && d_pad {
            if (b & 0x0f) != 0 {
                return None;
            }
            out.push((a << 2) | (b >> 4));
        } else if d_pad {
            let c = b64_val(chunk[2])?;
            if (c & 0x03) != 0 {
                return None;
            }
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
        } else {
            let c = b64_val(chunk[2])?;
            let d = b64_val(chunk[3])?;
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
            out.push((c << 6) | d);
        }
    }
    Some(out)
}

fn decode_webhook_secret(webhook_secret: &str) -> Vec<u8> {
    if let Some(raw) = webhook_secret.strip_prefix("whsec_") {
        if let Some(decoded) = decode_base64_strict(raw) {
            if !decoded.is_empty() {
                return decoded;
            }
        }
    }
    webhook_secret.as_bytes().to_vec()
}

/// Verify Standard Webhooks headers (`webhook-id`, `webhook-timestamp`, `webhook-signature`)
/// in constant time using HMAC-SHA256 over `${webhook_id}.${webhook_timestamp}.${raw_body}`.
pub fn verify_webhook_signature(
    raw_body: &[u8],
    webhook_id: &str,
    webhook_timestamp: &str,
    webhook_signature: &str,
    webhook_secret: &str,
    tolerance_seconds: i64,
    now_unix: Option<i64>,
) -> bool {
    let id = webhook_id.trim();
    let ts_str = webhook_timestamp.trim();
    let sig_hdr = webhook_signature.trim();
    if id.is_empty()
        || id.len() > MAX_WEBHOOK_ID_LENGTH
        || id.bytes().any(|b| b <= 0x20 || b == 0x7f)
        || ts_str.is_empty()
        || sig_hdr.is_empty()
        || sig_hdr.len() > MAX_SIGNATURE_HEADER_LENGTH
        || webhook_secret.is_empty()
        || tolerance_seconds < 0
    {
        return false;
    }

    if !ts_str.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let Ok(ts) = ts_str.parse::<i64>() else {
        return false;
    };
    if ts <= 0 {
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

    let mut sigs: Vec<[u8; 32]> = Vec::new();
    for part in sig_hdr.split_whitespace() {
        let Some((ver, b64)) = part.split_once(',') else {
            continue;
        };
        if ver != "v1" {
            continue;
        }
        if let Some(decoded) = decode_base64_strict(b64) {
            if let Ok(arr) = <[u8; 32]>::try_from(decoded.as_slice()) {
                sigs.push(arr);
                if sigs.len() >= 5 {
                    break;
                }
            }
        }
    }
    if sigs.is_empty() {
        return false;
    }

    let key_bytes = decode_webhook_secret(webhook_secret);
    let Ok(mut mac) = HmacSha256::new_from_slice(&key_bytes) else {
        return false;
    };
    mac.update(id.as_bytes());
    mac.update(b".");
    mac.update(ts_str.as_bytes());
    mac.update(b".");
    mac.update(raw_body);
    sigs.iter()
        .any(|candidate| mac.clone().verify_slice(candidate).is_ok())
}

/// Verify Standard Webhooks headers and deserialize the JSON `WebhookEvent`.
pub fn parse_webhook_event(
    raw_body: &[u8],
    webhook_id: &str,
    webhook_timestamp: &str,
    webhook_signature: &str,
    webhook_secret: &str,
    tolerance_seconds: i64,
    now_unix: Option<i64>,
) -> Result<WebhookEvent, SporkError> {
    if !verify_webhook_signature(
        raw_body,
        webhook_id,
        webhook_timestamp,
        webhook_signature,
        webhook_secret,
        tolerance_seconds,
        now_unix,
    ) {
        return Err(SporkError::InvalidConfig(
            "invalid or expired Standard Webhooks signature".to_string(),
        ));
    }
    let mut evt: WebhookEvent = serde_json::from_slice(raw_body)?;
    evt.hoist_data();
    Ok(evt)
}
