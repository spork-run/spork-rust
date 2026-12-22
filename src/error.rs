use serde_json::Value;
use std::fmt;
use std::time::Duration;

#[non_exhaustive]
#[derive(Debug)]
pub enum SporkError {
    InvalidConfig(String),
    Transport(reqwest::Error),
    Json(serde_json::Error),
    Api {
        status: u16,
        code: String,
        message: String,
        request_id: Option<String>,
        retry_after_seconds: Option<u64>,
        details: Value,
        raw_body: Option<String>,
    },
}

impl SporkError {
    /// HTTP status code if this is an API error.
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Api { status, .. } => Some(*status),
            _ => None,
        }
    }

    /// Machine-readable Spork error code if this is an API error.
    pub fn code(&self) -> Option<&str> {
        match self {
            Self::Api { code, .. } => Some(code.as_str()),
            _ => None,
        }
    }

    /// `X-Request-Id` header value for support/log correlation if available.
    pub fn request_id(&self) -> Option<&str> {
        match self {
            Self::Api { request_id, .. } => request_id.as_deref(),
            _ => None,
        }
    }

    /// Server-requested retry delay from the `Retry-After` header, if present.
    pub fn retry_after(&self) -> Option<Duration> {
        match self {
            Self::Api {
                retry_after_seconds: Some(secs),
                ..
            } => Some(Duration::from_secs(*secs)),
            _ => None,
        }
    }

    /// Job identifier the API attached to the error, if a job was created
    /// (for example on refunded failures or 409 `job_in_progress`). Poll it with
    /// [`SporkClient::get_job`](crate::SporkClient::get_job).
    pub fn job_id(&self) -> Option<&str> {
        match self {
            Self::Api { details, .. } => details.get("job_id").and_then(Value::as_str),
            _ => None,
        }
    }

    /// True when the error is transient (429, 5xx, 409 `job_in_progress`, or a
    /// timeout/connection transport error).
    pub fn is_retryable(&self) -> bool {
        match self {
            Self::Api { status: 409, code, .. } => code == "job_in_progress",
            Self::Api { status, .. } => matches!(*status, 429 | 500 | 502 | 503 | 504),
            Self::Transport(err) => err.is_timeout() || err.is_connect(),
            _ => false,
        }
    }

    /// True when rate or concurrency limits were hit (HTTP 429).
    pub fn is_rate_limited(&self) -> bool {
        self.status() == Some(429)
    }

    /// True when the workspace needs more credits (HTTP 402).
    pub fn is_insufficient_credits(&self) -> bool {
        self.status() == Some(402)
    }
}

impl fmt::Display for SporkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(msg) => write!(f, "invalid configuration: {msg}"),
            Self::Transport(err) => write!(f, "http transport error: {err}"),
            Self::Json(err) => write!(f, "json error: {err}"),
            Self::Api {
                status,
                code,
                message,
                ..
            } => write!(f, "spork api error [{status} {code}]: {message}"),
        }
    }
}

impl std::error::Error for SporkError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Transport(err) => Some(err),
            Self::Json(err) => Some(err),
            _ => None,
        }
    }
}

impl From<reqwest::Error> for SporkError {
    fn from(err: reqwest::Error) -> Self {
        Self::Transport(err)
    }
}

impl From<serde_json::Error> for SporkError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err)
    }
}

#[derive(Debug, Clone)]
pub struct BinaryResult {
    pub data: Vec<u8>,
    pub content_type: String,
    pub job_id: Option<String>,
    pub credits_charged: u64,
    pub result_url: Option<String>,
    /// True when the page was still loading at the wait limit (`X-Partial-Load`).
    pub partial_load: bool,
}

#[derive(Debug, Clone)]
pub struct RawTextResult {
    pub text: String,
    pub content_type: String,
    pub job_id: Option<String>,
    pub credits_charged: u64,
}
