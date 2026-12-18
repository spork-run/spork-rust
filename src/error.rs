use serde_json::Value;
use std::fmt;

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
    },
}

impl SporkError {
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Api { status, .. } => Some(*status),
            _ => None,
        }
    }

    pub fn is_retryable(&self) -> bool {
        matches!(self.status(), Some(429 | 502 | 503 | 504))
    }

    pub fn is_rate_limited(&self) -> bool {
        self.status() == Some(429)
    }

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
}

#[derive(Debug, Clone)]
pub struct RawTextResult {
    pub text: String,
    pub content_type: String,
    pub job_id: Option<String>,
    pub credits_charged: u64,
}
