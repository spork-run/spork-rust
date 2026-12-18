//! Official async Rust SDK for [Spork API](https://spork.run).
//!
//! Features:
//! - Drop-in custom [`reqwest::Client`] via [`SporkClientBuilder::http_client`]
//! - Refuses automatic 3xx redirects by default so Bearer keys never leak cross-origin
//! - Safe `429` (`Retry-After`) and `502`/`503` retries on `GET` or idempotent tool `POST`s
//! - Bounded-concurrency [`batch`] helper preserving input order
//! - Constant-time [`verify_webhook_signature`] for `X-Spork-Signature`

use bytes::Bytes;
use hmac::{Hmac, Mac};
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, AUTHORIZATION, CONTENT_TYPE, USER_AGENT};
use reqwest::{Method, StatusCode};
use serde_json::{json, Value};
use sha2::Sha256;
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use subtle::ConstantTimeEq;
use thiserror::Error;
use tokio::sync::Semaphore;
use url::Url;
use uuid::Uuid;

pub const SDK_VERSION: &str = "0.1.0";
pub const DEFAULT_BASE_URL: &str = "https://api.spork.run";
const SDK_HEADER: &str = "spork-rust/0.1.0";

const IDEMPOTENT_TOOL_PATHS: &[&str] = &[
    "/v1/bg-remove",
    "/v1/image",
    "/v1/pdf",
    "/v1/screenshot",
    "/v1/markdown",
    "/v1/extract",
    "/v1/transcribe",
    "/v1/image-generate",
];

#[derive(Debug, Error)]
pub enum SporkError {
    #[error("invalid configuration: {0}")]
    InvalidConfig(String),

    #[error("http transport error: {0}")]
    Transport(#[from] reqwest::Error),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("spork api error [{status} {code}]: {message}")]
    Api {
        status: u16,
        code: String,
        message: String,
        request_id: Option<String>,
        retry_after_seconds: Option<u64>,
        details: Value,
    },
}

#[derive(Debug, Clone)]
pub struct BinaryResult {
    pub data: Bytes,
    pub content_type: String,
    pub job_id: Option<String>,
    pub credits_charged: u64,
    pub result_url: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct CallOptions {
    pub idempotency_key: Option<String>,
}

impl CallOptions {
    pub fn with_idempotency_key(key: impl Into<String>) -> Self {
        Self {
            idempotency_key: Some(key.into()),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ListJobsParams {
    pub limit: Option<u32>,
    pub tool: Option<String>,
    pub status: Option<String>,
    pub cursor: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SporkClient {
    api_key: String,
    base_url: String,
    http: reqwest::Client,
    max_retries: usize,
    auto_idempotency_key: bool,
}

pub struct SporkClientBuilder {
    api_key: String,
    base_url: String,
    timeout: Duration,
    max_retries: usize,
    auto_idempotency_key: bool,
    http: Option<reqwest::Client>,
}

impl SporkClientBuilder {
    pub fn base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = url.into();
        self
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn max_retries(mut self, max_retries: usize) -> Self {
        self.max_retries = max_retries.min(5);
        self
    }

    pub fn auto_idempotency_key(mut self, enabled: bool) -> Self {
        self.auto_idempotency_key = enabled;
        self
    }

    /// Plug in a custom `reqwest::Client` (proxies, custom TLS, middleware, mocks).
    pub fn http_client(mut self, client: reqwest::Client) -> Self {
        self.http = Some(client);
        self
    }

    pub fn build(self) -> Result<SporkClient, SporkError> {
        let key = self.api_key.trim().to_string();
        if key.is_empty() {
            return Err(SporkError::InvalidConfig(
                "api_key must be non-empty".to_string(),
            ));
        }
        let base = self.base_url.trim().trim_end_matches('/').to_string();
        let parsed = Url::parse(&base)
            .map_err(|e| SporkError::InvalidConfig(format!("invalid base_url: {e}")))?;
        if (parsed.scheme() != "https" && parsed.scheme() != "http") || parsed.host_str().is_none()
        {
            return Err(SporkError::InvalidConfig(
                "base_url must use https:// or http://".to_string(),
            ));
        }
        let http = match self.http {
            Some(c) => c,
            None => reqwest::Client::builder()
                .timeout(self.timeout.max(Duration::from_secs(1)))
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
        };
        Ok(SporkClient {
            api_key: key,
            base_url: base,
            http,
            max_retries: self.max_retries.min(5),
            auto_idempotency_key: self.auto_idempotency_key,
        })
    }
}

impl SporkClient {
    pub fn new(api_key: impl Into<String>) -> Result<Self, SporkError> {
        Self::builder(api_key).build()
    }

    pub fn builder(api_key: impl Into<String>) -> SporkClientBuilder {
        SporkClientBuilder {
            api_key: api_key.into(),
            base_url: DEFAULT_BASE_URL.to_string(),
            timeout: Duration::from_secs(60),
            max_retries: 2,
            auto_idempotency_key: false,
            http: None,
        }
    }

    pub fn new_idempotency_key() -> String {
        Uuid::new_v4().to_string()
    }

    async fn execute(
        &self,
        method: Method,
        path: &str,
        payload: Option<Value>,
        accept: &str,
        opts: Option<&CallOptions>,
    ) -> Result<(StatusCode, HeaderMap, Bytes), SporkError> {
        let clean_path = path.split('?').next().unwrap_or(path);
        let is_tool = IDEMPOTENT_TOOL_PATHS.contains(&clean_path);
        let idem_key = opts
            .and_then(|o| o.idempotency_key.clone())
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                if self.auto_idempotency_key && method == Method::POST && is_tool {
                    Some(Self::new_idempotency_key())
                } else {
                    None
                }
            });

        let can_retry = method == Method::GET || (idem_key.is_some() && is_tool);
        let attempts = if can_retry { 1 + self.max_retries } else { 1 };
        let url = format!("{}{}", self.base_url, path);
        let body_bytes = match payload {
            Some(v) => Some(serde_json::to_vec(&v)?),
            None => None,
        };

        let mut last: Option<(StatusCode, HeaderMap, Bytes)> = None;
        for i in 0..attempts {
            let mut req = self
                .http
                .request(method.clone(), &url)
                .header(AUTHORIZATION, format!("Bearer {}", self.api_key))
                .header(ACCEPT, accept)
                .header(USER_AGENT, SDK_HEADER)
                .header("X-Spork-SDK", SDK_HEADER);
            if let Some(ref key) = idem_key {
                if let Ok(val) = HeaderValue::from_str(key) {
                    req = req.header("Idempotency-Key", val);
                }
            }
            if let Some(ref b) = body_bytes {
                req = req.header(CONTENT_TYPE, "application/json").body(b.clone());
            }

            let resp = match req.send().await {
                Ok(r) => r,
                Err(err) => {
                    if !can_retry || i == attempts - 1 {
                        return Err(SporkError::Transport(err));
                    }
                    tokio::time::sleep(backoff_delay(i, None)).await;
                    continue;
                }
            };
            let status = resp.status();
            let headers = resp.headers().clone();
            let bytes = resp.bytes().await?;
            let retry_after = parse_retry_after(&headers);

            if !can_retry
                || i == attempts - 1
                || (status != StatusCode::TOO_MANY_REQUESTS
                    && status != StatusCode::BAD_GATEWAY
                    && status != StatusCode::SERVICE_UNAVAILABLE)
            {
                return Ok((status, headers, bytes));
            }
            if status == StatusCode::TOO_MANY_REQUESTS && retry_after.unwrap_or(0) > 30 {
                return Ok((status, headers, bytes));
            }
            last = Some((status, headers, bytes));
            tokio::time::sleep(backoff_delay(i, retry_after)).await;
        }

        Ok(last.expect("at least one attempt runs"))
    }

    async fn request_json(
        &self,
        method: Method,
        path: &str,
        payload: Option<Value>,
        opts: Option<&CallOptions>,
    ) -> Result<Value, SporkError> {
        let (status, headers, bytes) = self
            .execute(method, path, payload, "application/json", opts)
            .await?;
        let req_id = header_str(&headers, "x-request-id");
        let retry_after = parse_retry_after(&headers);

        if !status.is_success() {
            let details: Value = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}));
            let code = details
                .get("error")
                .and_then(Value::as_str)
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("http_{}", status.as_u16()));
            let message = details
                .get("message")
                .and_then(Value::as_str)
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("Spork API error (HTTP {})", status.as_u16()));
            return Err(SporkError::Api {
                status: status.as_u16(),
                code,
                message,
                request_id: req_id,
                retry_after_seconds: retry_after,
                details,
            });
        }
        if bytes.is_empty() {
            return Ok(json!({}));
        }
        let parsed: Value = serde_json::from_slice(&bytes)?;
        Ok(parsed)
    }

    async fn request_binary(
        &self,
        method: Method,
        path: &str,
        payload: Option<Value>,
        opts: Option<&CallOptions>,
    ) -> Result<BinaryResult, SporkError> {
        let (status, headers, bytes) = self
            .execute(
                method,
                path,
                payload,
                "application/octet-stream, image/*, application/pdf",
                opts,
            )
            .await?;
        if !status.is_success() {
            let details: Value = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}));
            let code = details
                .get("error")
                .and_then(Value::as_str)
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("http_{}", status.as_u16()));
            let message = details
                .get("message")
                .and_then(Value::as_str)
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("Spork API error (HTTP {})", status.as_u16()));
            return Err(SporkError::Api {
                status: status.as_u16(),
                code,
                message,
                request_id: header_str(&headers, "x-request-id"),
                retry_after_seconds: parse_retry_after(&headers),
                details,
            });
        }
        let credits = header_str(&headers, "x-credits-charged")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        Ok(BinaryResult {
            data: bytes,
            content_type: header_str(&headers, "content-type")
                .unwrap_or_else(|| "application/octet-stream".to_string()),
            job_id: header_str(&headers, "x-job-id"),
            credits_charged: credits,
            result_url: header_str(&headers, "x-result-url").filter(|s| !s.is_empty()),
        })
    }

    // --- 0-Credit Inspection & Job Lifecycle ---

    pub async fn get_balance(&self) -> Result<Value, SporkError> {
        self.request_json(Method::GET, "/v1/balance", None, None)
            .await
    }

    pub async fn estimate_cost(&self, params: Value) -> Result<Value, SporkError> {
        self.request_json(Method::POST, "/v1/estimate", Some(params), None)
            .await
    }

    pub async fn list_jobs(&self, params: Option<&ListJobsParams>) -> Result<Value, SporkError> {
        let mut qs = url::form_urlencoded::Serializer::new(String::new());
        let limit = params.and_then(|p| p.limit).unwrap_or(25).clamp(1, 50);
        qs.append_pair("limit", &limit.to_string());
        if let Some(p) = params {
            if let Some(ref tool) = p.tool {
                qs.append_pair("tool", tool);
            }
            if let Some(ref status) = p.status {
                qs.append_pair("status", status);
            }
            if let Some(ref cursor) = p.cursor {
                qs.append_pair("cursor", cursor);
            }
        }
        let path = format!("/v1/jobs?{}", qs.finish());
        self.request_json(Method::GET, &path, None, None).await
    }

    pub async fn get_job(&self, job_id: &str) -> Result<Value, SporkError> {
        let path = format!("/v1/jobs/{}", encode_segment(job_id));
        self.request_json(Method::GET, &path, None, None).await
    }

    pub async fn delete_job(&self, job_id: &str) -> Result<Value, SporkError> {
        let path = format!("/v1/jobs/{}", encode_segment(job_id));
        self.request_json(Method::DELETE, &path, None, None).await
    }

    pub async fn download_job(&self, job_id: &str) -> Result<BinaryResult, SporkError> {
        let path = format!("/v1/jobs/{}/download", encode_segment(job_id));
        self.request_binary(Method::GET, &path, None, None).await
    }

    pub async fn get_usage(&self, days: u32) -> Result<Value, SporkError> {
        let path = format!("/v1/usage?days={}", days.clamp(1, 30));
        self.request_json(Method::GET, &path, None, None).await
    }

    pub async fn get_billing_packs(&self) -> Result<Value, SporkError> {
        self.request_json(Method::GET, "/v1/billing/packs", None, None)
            .await
    }

    // --- Paid Media & Web Tools ---

    pub async fn remove_background(
        &self,
        params: Value,
        opts: Option<&CallOptions>,
    ) -> Result<Value, SporkError> {
        self.request_json(
            Method::POST,
            "/v1/bg-remove",
            Some(with_response(params, "json")),
            opts,
        )
        .await
    }

    pub async fn remove_background_binary(
        &self,
        params: Value,
        opts: Option<&CallOptions>,
    ) -> Result<BinaryResult, SporkError> {
        self.request_binary(
            Method::POST,
            "/v1/bg-remove",
            Some(with_response(params, "binary")),
            opts,
        )
        .await
    }

    pub async fn image_transform(
        &self,
        params: Value,
        opts: Option<&CallOptions>,
    ) -> Result<Value, SporkError> {
        self.request_json(
            Method::POST,
            "/v1/image",
            Some(with_response(params, "json")),
            opts,
        )
        .await
    }

    pub async fn image_transform_binary(
        &self,
        params: Value,
        opts: Option<&CallOptions>,
    ) -> Result<BinaryResult, SporkError> {
        self.request_binary(
            Method::POST,
            "/v1/image",
            Some(with_response(params, "binary")),
            opts,
        )
        .await
    }

    pub async fn html_to_pdf(
        &self,
        params: Value,
        opts: Option<&CallOptions>,
    ) -> Result<Value, SporkError> {
        self.request_json(
            Method::POST,
            "/v1/pdf",
            Some(with_response(params, "json")),
            opts,
        )
        .await
    }

    pub async fn html_to_pdf_binary(
        &self,
        params: Value,
        opts: Option<&CallOptions>,
    ) -> Result<BinaryResult, SporkError> {
        self.request_binary(
            Method::POST,
            "/v1/pdf",
            Some(with_response(params, "binary")),
            opts,
        )
        .await
    }

    pub async fn screenshot(
        &self,
        params: Value,
        opts: Option<&CallOptions>,
    ) -> Result<Value, SporkError> {
        self.request_json(
            Method::POST,
            "/v1/screenshot",
            Some(with_response(params, "json")),
            opts,
        )
        .await
    }

    pub async fn screenshot_binary(
        &self,
        params: Value,
        opts: Option<&CallOptions>,
    ) -> Result<BinaryResult, SporkError> {
        self.request_binary(
            Method::POST,
            "/v1/screenshot",
            Some(with_response(params, "binary")),
            opts,
        )
        .await
    }

    pub async fn url_to_markdown(
        &self,
        params: Value,
        opts: Option<&CallOptions>,
    ) -> Result<Value, SporkError> {
        self.request_json(Method::POST, "/v1/markdown", Some(params), opts)
            .await
    }

    pub async fn url_to_json(
        &self,
        params: Value,
        opts: Option<&CallOptions>,
    ) -> Result<Value, SporkError> {
        self.request_json(Method::POST, "/v1/extract", Some(params), opts)
            .await
    }

    pub async fn transcribe(
        &self,
        params: Value,
        opts: Option<&CallOptions>,
    ) -> Result<Value, SporkError> {
        self.request_json(Method::POST, "/v1/transcribe", Some(params), opts)
            .await
    }

    pub async fn generate_image(
        &self,
        params: Value,
        opts: Option<&CallOptions>,
    ) -> Result<Value, SporkError> {
        self.request_json(
            Method::POST,
            "/v1/image-generate",
            Some(with_response(params, "json")),
            opts,
        )
        .await
    }

    pub async fn generate_image_binary(
        &self,
        params: Value,
        opts: Option<&CallOptions>,
    ) -> Result<BinaryResult, SporkError> {
        self.request_binary(
            Method::POST,
            "/v1/image-generate",
            Some(with_response(params, "binary")),
            opts,
        )
        .await
    }

    // --- Webhooks ---

    pub async fn get_webhook_secret(&self) -> Result<Value, SporkError> {
        self.request_json(Method::GET, "/v1/webhooks/secret", None, None)
            .await
    }

    pub async fn rotate_webhook_secret(&self) -> Result<Value, SporkError> {
        self.request_json(Method::POST, "/v1/webhooks/secret/rotate", Some(json!({})), None)
            .await
    }

    pub async fn test_webhook(&self, webhook_url: &str) -> Result<Value, SporkError> {
        self.request_json(
            Method::POST,
            "/v1/webhooks/test",
            Some(json!({ "webhook_url": webhook_url })),
            None,
        )
        .await
    }

    pub async fn list_webhook_deliveries(&self, limit: u32) -> Result<Value, SporkError> {
        let path = format!("/v1/webhooks/deliveries?limit={}", limit.clamp(1, 100));
        self.request_json(Method::GET, &path, None, None).await
    }
}

/// Run an async worker across items with a semaphore-bounded concurrency cap, preserving input order.
pub async fn batch<T, R, E, F, Fut>(
    items: Vec<T>,
    concurrency: usize,
    worker: F,
) -> Result<Vec<R>, E>
where
    T: Send + 'static,
    R: Send + 'static,
    E: Send + 'static,
    F: Fn(T) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<R, E>> + Send + 'static,
{
    let sem = Arc::new(Semaphore::new(concurrency.max(1)));
    let worker = Arc::new(worker);
    let mut handles = Vec::with_capacity(items.len());
    for item in items {
        let permit = sem.clone().acquire_owned().await.expect("semaphore open");
        let w = worker.clone();
        handles.push(tokio::spawn(async move {
            let _permit = permit;
            w(item).await
        }));
    }
    let mut out = Vec::with_capacity(handles.len());
    for handle in handles {
        let res = handle.await.expect("batch worker panicked")?;
        out.push(res);
    }
    Ok(out)
}

/// Constant-time verification for `X-Spork-Signature: t=<unix>,v1=<hex>`.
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
        } else if k == "v1" && v.len() == 64 && sigs.len() < 5 && hex::decode(v).is_ok() {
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

    type HmacSha256 = Hmac<Sha256>;
    let Ok(mut mac) = HmacSha256::new_from_slice(webhook_secret.as_bytes()) else {
        return false;
    };
    mac.update(format!("{ts}.").as_bytes());
    mac.update(raw_body);
    let expected = hex::encode(mac.finalize().into_bytes());

    sigs.iter()
        .any(|s| s.as_bytes().ct_eq(expected.as_bytes()).into())
}

fn with_response(mut val: Value, mode: &str) -> Value {
    if let Value::Object(ref mut map) = val {
        map.insert("response".to_string(), Value::String(mode.to_string()));
    }
    val
}

fn header_str(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(ToString::to_string)
}

fn parse_retry_after(headers: &HeaderMap) -> Option<u64> {
    header_str(headers, "retry-after").and_then(|s| s.trim().parse::<u64>().ok())
}

fn backoff_delay(attempt: usize, retry_after: Option<u64>) -> Duration {
    if let Some(sec) = retry_after {
        if sec > 0 {
            return Duration::from_secs(sec.min(15));
        }
    }
    let ms = (300u64.saturating_mul(1u64 << attempt.min(4))).min(4_000);
    Duration::from_millis(ms)
}

fn encode_segment(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn spawn_mock(responses: Vec<(u16, &'static str, &'static str)>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for (status, extra_headers, body) in responses {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 4096];
                let _ = sock.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 {status} OK\r\n{extra_headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            }
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn test_screenshot_and_retry_429() {
        let base = spawn_mock(vec![
            (
                429,
                "Retry-After: 0\r\nContent-Type: application/json\r\n",
                "{\"error\":\"concurrency_limit_exceeded\",\"message\":\"x\"}",
            ),
            (
                200,
                "Content-Type: application/json\r\n",
                "{\"job_id\":\"job_1\",\"credits_used\":1}",
            ),
        ])
        .await;

        let client = SporkClient::builder("spork_live_abc")
            .base_url(base)
            .auto_idempotency_key(true)
            .build()
            .unwrap();
        let out = client
            .screenshot(json!({ "url": "https://example.com" }), None)
            .await
            .unwrap();
        assert_eq!(out["job_id"], "job_1");
    }

    #[tokio::test]
    async fn test_binary_response() {
        let base = spawn_mock(vec![(
            200,
            "Content-Type: application/pdf\r\nX-Job-Id: job_pdf\r\nX-Credits-Charged: 1\r\n",
            "%PDF-1.4",
        )])
        .await;

        let client = SporkClient::builder("spork_live_abc")
            .base_url(base)
            .build()
            .unwrap();
        let bin = client
            .html_to_pdf_binary(json!({ "html": "<h1>Hi</h1>", "store": false }), None)
            .await
            .unwrap();
        assert_eq!(&bin.data[..], b"%PDF-1.4");
        assert_eq!(bin.job_id.as_deref(), Some("job_pdf"));
        assert_eq!(bin.credits_charged, 1);
    }

    #[tokio::test]
    async fn test_batch_preserves_order() {
        let out = batch(vec![1, 2, 3, 4, 5], 2, |n| async move {
            Ok::<_, ()>(n * 10)
        })
        .await
        .unwrap();
        assert_eq!(out, vec![10, 20, 30, 40, 50]);
    }

    #[test]
    fn test_verify_webhook_signature() {
        let secret = "whsec_test_123";
        let body = br#"{"event":"job.succeeded","job_id":"job_1"}"#;
        let ts = 1_760_000_000i64;
        type HmacSha256 = Hmac<Sha256>;
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(format!("{ts}.").as_bytes());
        mac.update(body);
        let sig = hex::encode(mac.finalize().into_bytes());

        assert!(verify_webhook_signature(
            body,
            &format!("t={ts},v1={sig}"),
            secret,
            300,
            Some(ts + 5)
        ));
        assert!(!verify_webhook_signature(
            b"tampered",
            &format!("t={ts},v1={sig}"),
            secret,
            300,
            Some(ts + 5)
        ));
        assert!(!verify_webhook_signature(
            body,
            &format!("t={ts},v1={sig}"),
            secret,
            300,
            Some(ts + 500)
        ));
    }
}
