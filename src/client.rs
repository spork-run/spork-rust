use crate::constants::{endpoints, JobStatus, Tool, DEFAULT_BASE_URL};
use crate::error::{BinaryResult, RawTextResult, SporkError};
use crate::types::{
    BillingPacksResponse, EstimateCostRequest, EstimateCostResponse, GenerateImageRequest,
    GenerateImageResponse, GetBalanceResponse, GetJobResponse, HtmlToPdfRequest, HtmlToPdfResponse,
    ListJobsResponse, ListWebhookDeliveriesResponse, PurgeJobResponse, RemoveBackgroundRequest,
    RemoveBackgroundResponse, RotateWebhookSecretResponse, ScreenshotWebsiteRequest,
    ScreenshotWebsiteResponse, TestWebhookResponse, TranscribeAudioRequest,
    TranscribeAudioResponse, TransformImageRequest, TransformImageResponse, UrlToJsonRequest,
    UrlToJsonResponse, UrlToMarkdownRequest, UrlToMarkdownResponse, UsageResponse,
    WebhookSecretResponse,
};
use bytes::Bytes;
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, AUTHORIZATION, CONTENT_TYPE, USER_AGENT};
use reqwest::{Method, StatusCode};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};
use std::fmt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

pub const SDK_VERSION: &str = "0.2.0";
const SDK_HEADER: &str = "spork-rust/0.2.0";

const IDEMPOTENT_TOOL_PATHS: &[&str] = &[
    endpoints::BG_REMOVE,
    endpoints::IMAGE,
    endpoints::PDF,
    endpoints::SCREENSHOT,
    endpoints::MARKDOWN,
    endpoints::EXTRACT,
    endpoints::TRANSCRIBE,
    endpoints::IMAGE_GENERATE,
];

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
    pub tool: Option<Tool>,
    pub status: Option<JobStatus>,
    pub cursor: Option<String>,
}

#[derive(Clone)]
pub struct SporkClient {
    api_key: String,
    base_url: String,
    http: reqwest::Client,
    max_retries: usize,
    auto_idempotency_key: bool,
}

impl fmt::Debug for SporkClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SporkClient")
            .field("base_url", &self.base_url)
            .field("api_key", &"[REDACTED]")
            .field("max_retries", &self.max_retries)
            .field("auto_idempotency_key", &self.auto_idempotency_key)
            .finish()
    }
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

    pub fn http_client(mut self, client: reqwest::Client) -> Self {
        self.http = Some(client);
        self
    }

    pub fn build(self) -> Result<SporkClient, SporkError> {
        let mut key = self.api_key.trim().to_string();
        if key.is_empty() {
            key = std::env::var("SPORK_API_KEY")
                .unwrap_or_default()
                .trim()
                .to_string();
        }
        if key.is_empty() {
            return Err(SporkError::InvalidConfig(
                "api_key must be non-empty (or set SPORK_API_KEY)".to_string(),
            ));
        }
        if HeaderValue::from_str(&format!("Bearer {key}")).is_err() {
            return Err(SporkError::InvalidConfig(
                "api_key contains invalid HTTP header characters".to_string(),
            ));
        }
        let base = self.base_url.trim().trim_end_matches('/').to_string();
        if base
            .bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
        {
            return Err(SporkError::InvalidConfig(
                "base_url contains control or whitespace characters".to_string(),
            ));
        }
        let parsed_base = reqwest::Url::parse(&base).map_err(|_| {
            SporkError::InvalidConfig(
                "base_url must be a valid https:// or http:// URL".to_string(),
            )
        })?;
        if !matches!(parsed_base.scheme(), "https" | "http") || parsed_base.host_str().is_none() {
            return Err(SporkError::InvalidConfig(
                "base_url must use https:// or http:// with a valid host".to_string(),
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

    pub fn from_env() -> Result<Self, SporkError> {
        Self::builder("").build()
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
        body_bytes: Option<Vec<u8>>,
        content_type: Option<&str>,
        accept: &str,
        opts: Option<&CallOptions>,
    ) -> Result<(StatusCode, HeaderMap, Vec<u8>), SporkError> {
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

        let body_bytes = body_bytes.map(Bytes::from);
        let idem_header = match idem_key {
            Some(ref key) => Some(HeaderValue::from_str(key).map_err(|_| {
                SporkError::InvalidConfig(
                    "idempotency_key contains invalid HTTP header bytes".into(),
                )
            })?),
            None => None,
        };

        let can_retry = method == Method::GET || (idem_header.is_some() && is_tool);
        let attempts = if can_retry { 1 + self.max_retries } else { 1 };
        let url = format!("{}{}", self.base_url, path);

        let mut last: Option<(StatusCode, HeaderMap, Vec<u8>)> = None;
        for i in 0..attempts {
            let mut req = self
                .http
                .request(method.clone(), &url)
                .header(AUTHORIZATION, format!("Bearer {}", self.api_key))
                .header(ACCEPT, accept)
                .header(USER_AGENT, SDK_HEADER)
                .header("X-Spork-SDK", SDK_HEADER);
            if let Some(ref val) = idem_header {
                req = req.header("Idempotency-Key", val.clone());
            }
            if let Some(ref b) = body_bytes {
                let ct = content_type.unwrap_or("application/json");
                req = req.header(CONTENT_TYPE, ct).body(b.clone());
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
            let bytes = match resp.bytes().await {
                Ok(b) => b.to_vec(),
                Err(err) => {
                    if !can_retry || i == attempts - 1 {
                        return Err(SporkError::Transport(err));
                    }
                    tokio::time::sleep(backoff_delay(i, None)).await;
                    continue;
                }
            };
            let retry_after = parse_retry_after(&headers);

            if !can_retry
                || i == attempts - 1
                || (status != StatusCode::TOO_MANY_REQUESTS
                    && status != StatusCode::BAD_GATEWAY
                    && status != StatusCode::SERVICE_UNAVAILABLE
                    && status != StatusCode::GATEWAY_TIMEOUT)
            {
                return Ok((status, headers, bytes));
            }
            if retry_after.unwrap_or(0) > 30 {
                return Ok((status, headers, bytes));
            }
            last = Some((status, headers, bytes));
            tokio::time::sleep(backoff_delay(i, retry_after)).await;
        }

        Ok(last.expect("at least one attempt runs"))
    }

    async fn request_json<Req: Serialize, Res: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        payload: Option<&Req>,
        mode: Option<&str>,
        opts: Option<&CallOptions>,
    ) -> Result<Res, SporkError> {
        let body = encode_payload(payload, mode)?;
        let (status, headers, bytes) = self
            .execute(
                method,
                path,
                body,
                Some("application/json"),
                "application/json",
                opts,
            )
            .await?;
        decode_json_response(status, &headers, &bytes)
    }

    async fn request_binary<Req: Serialize>(
        &self,
        method: Method,
        path: &str,
        payload: Option<&Req>,
        mode: Option<&str>,
        opts: Option<&CallOptions>,
    ) -> Result<BinaryResult, SporkError> {
        let body = encode_payload(payload, mode)?;
        let (status, headers, bytes) = self
            .execute(
                method,
                path,
                body,
                Some("application/json"),
                "application/octet-stream, image/*, application/pdf",
                opts,
            )
            .await?;
        decode_binary_response(status, &headers, bytes)
    }

    pub async fn get_balance(&self) -> Result<GetBalanceResponse, SporkError> {
        self.request_json::<(), _>(Method::GET, endpoints::BALANCE, None, None, None)
            .await
    }

    pub async fn estimate_cost(
        &self,
        req: &EstimateCostRequest,
    ) -> Result<EstimateCostResponse, SporkError> {
        self.request_json(Method::POST, endpoints::ESTIMATE, Some(req), None, None)
            .await
    }

    pub async fn list_jobs(
        &self,
        params: Option<&ListJobsParams>,
    ) -> Result<ListJobsResponse, SporkError> {
        let limit = params.and_then(|p| p.limit).unwrap_or(25).clamp(1, 50);
        let mut qs = format!("limit={limit}");
        if let Some(p) = params {
            if let Some(tool) = p.tool {
                qs.push_str("&tool=");
                qs.push_str(tool.as_str());
            }
            if let Some(status) = p.status {
                qs.push_str("&status=");
                qs.push_str(status.as_str());
            }
            if let Some(ref cursor) = p.cursor {
                qs.push_str("&cursor=");
                qs.push_str(&percent_encode(cursor));
            }
        }
        let path = format!("{}?{qs}", endpoints::JOBS);
        self.request_json::<(), _>(Method::GET, &path, None, None, None)
            .await
    }

    pub async fn get_job(&self, job_id: &str) -> Result<GetJobResponse, SporkError> {
        let path = format!("{}/{}", endpoints::JOBS, percent_encode(job_id));
        self.request_json::<(), _>(Method::GET, &path, None, None, None)
            .await
    }

    pub async fn delete_job(&self, job_id: &str) -> Result<PurgeJobResponse, SporkError> {
        let path = format!("{}/{}", endpoints::JOBS, percent_encode(job_id));
        self.request_json::<(), _>(Method::DELETE, &path, None, None, None)
            .await
    }

    pub async fn download_job(&self, job_id: &str) -> Result<BinaryResult, SporkError> {
        let path = format!("{}/{}/download", endpoints::JOBS, percent_encode(job_id));
        self.request_binary::<()>(Method::GET, &path, None, None, None)
            .await
    }

    pub async fn get_usage(&self, days: u32) -> Result<UsageResponse, SporkError> {
        let path = format!("{}?days={}", endpoints::USAGE, days.clamp(1, 30));
        self.request_json::<(), _>(Method::GET, &path, None, None, None)
            .await
    }

    pub async fn get_billing_packs(&self) -> Result<BillingPacksResponse, SporkError> {
        self.request_json::<(), _>(Method::GET, endpoints::BILLING_PACKS, None, None, None)
            .await
    }

    pub async fn remove_background(
        &self,
        req: &RemoveBackgroundRequest,
        opts: Option<&CallOptions>,
    ) -> Result<RemoveBackgroundResponse, SporkError> {
        self.request_json(
            Method::POST,
            endpoints::BG_REMOVE,
            Some(req),
            Some("json"),
            opts,
        )
        .await
    }

    pub async fn remove_background_binary(
        &self,
        req: &RemoveBackgroundRequest,
        opts: Option<&CallOptions>,
    ) -> Result<BinaryResult, SporkError> {
        self.request_binary(
            Method::POST,
            endpoints::BG_REMOVE,
            Some(req),
            Some("binary"),
            opts,
        )
        .await
    }

    pub async fn remove_background_file(
        &self,
        file_bytes: &[u8],
        filename: &str,
        content_type: &str,
        fields: Option<&Value>,
        opts: Option<&CallOptions>,
    ) -> Result<RemoveBackgroundResponse, SporkError> {
        let (ct, body) = encode_multipart(
            "image_file",
            file_bytes,
            filename,
            content_type,
            fields,
            "json",
        );
        let (status, headers, raw) = self
            .execute(
                Method::POST,
                endpoints::BG_REMOVE,
                Some(body),
                Some(&ct),
                "application/json",
                opts,
            )
            .await?;
        decode_json_response(status, &headers, &raw)
    }

    pub async fn remove_background_file_binary(
        &self,
        file_bytes: &[u8],
        filename: &str,
        content_type: &str,
        fields: Option<&Value>,
        opts: Option<&CallOptions>,
    ) -> Result<BinaryResult, SporkError> {
        let (ct, body) = encode_multipart(
            "image_file",
            file_bytes,
            filename,
            content_type,
            fields,
            "binary",
        );
        let (status, headers, raw) = self
            .execute(
                Method::POST,
                endpoints::BG_REMOVE,
                Some(body),
                Some(&ct),
                "application/octet-stream, image/*",
                opts,
            )
            .await?;
        decode_binary_response(status, &headers, raw)
    }

    pub async fn image_transform(
        &self,
        req: &TransformImageRequest,
        opts: Option<&CallOptions>,
    ) -> Result<TransformImageResponse, SporkError> {
        self.request_json(
            Method::POST,
            endpoints::IMAGE,
            Some(req),
            Some("json"),
            opts,
        )
        .await
    }

    pub async fn image_transform_binary(
        &self,
        req: &TransformImageRequest,
        opts: Option<&CallOptions>,
    ) -> Result<BinaryResult, SporkError> {
        self.request_binary(
            Method::POST,
            endpoints::IMAGE,
            Some(req),
            Some("binary"),
            opts,
        )
        .await
    }

    pub async fn image_transform_file(
        &self,
        file_bytes: &[u8],
        filename: &str,
        content_type: &str,
        fields: Option<&Value>,
        opts: Option<&CallOptions>,
    ) -> Result<TransformImageResponse, SporkError> {
        let (ct, body) = encode_multipart(
            "image_file",
            file_bytes,
            filename,
            content_type,
            fields,
            "json",
        );
        let (status, headers, raw) = self
            .execute(
                Method::POST,
                endpoints::IMAGE,
                Some(body),
                Some(&ct),
                "application/json",
                opts,
            )
            .await?;
        decode_json_response(status, &headers, &raw)
    }

    pub async fn image_transform_file_binary(
        &self,
        file_bytes: &[u8],
        filename: &str,
        content_type: &str,
        fields: Option<&Value>,
        opts: Option<&CallOptions>,
    ) -> Result<BinaryResult, SporkError> {
        let (ct, body) = encode_multipart(
            "image_file",
            file_bytes,
            filename,
            content_type,
            fields,
            "binary",
        );
        let (status, headers, raw) = self
            .execute(
                Method::POST,
                endpoints::IMAGE,
                Some(body),
                Some(&ct),
                "application/octet-stream, image/*",
                opts,
            )
            .await?;
        decode_binary_response(status, &headers, raw)
    }

    pub async fn html_to_pdf(
        &self,
        req: &HtmlToPdfRequest,
        opts: Option<&CallOptions>,
    ) -> Result<HtmlToPdfResponse, SporkError> {
        self.request_json(Method::POST, endpoints::PDF, Some(req), Some("json"), opts)
            .await
    }

    pub async fn html_to_pdf_binary(
        &self,
        req: &HtmlToPdfRequest,
        opts: Option<&CallOptions>,
    ) -> Result<BinaryResult, SporkError> {
        self.request_binary(
            Method::POST,
            endpoints::PDF,
            Some(req),
            Some("binary"),
            opts,
        )
        .await
    }

    pub async fn screenshot(
        &self,
        req: &ScreenshotWebsiteRequest,
        opts: Option<&CallOptions>,
    ) -> Result<ScreenshotWebsiteResponse, SporkError> {
        self.request_json(
            Method::POST,
            endpoints::SCREENSHOT,
            Some(req),
            Some("json"),
            opts,
        )
        .await
    }

    pub async fn screenshot_binary(
        &self,
        req: &ScreenshotWebsiteRequest,
        opts: Option<&CallOptions>,
    ) -> Result<BinaryResult, SporkError> {
        self.request_binary(
            Method::POST,
            endpoints::SCREENSHOT,
            Some(req),
            Some("binary"),
            opts,
        )
        .await
    }

    pub async fn url_to_markdown(
        &self,
        req: &UrlToMarkdownRequest,
        opts: Option<&CallOptions>,
    ) -> Result<UrlToMarkdownResponse, SporkError> {
        self.request_json(Method::POST, endpoints::MARKDOWN, Some(req), None, opts)
            .await
    }

    pub async fn url_to_json(
        &self,
        req: &UrlToJsonRequest,
        opts: Option<&CallOptions>,
    ) -> Result<UrlToJsonResponse, SporkError> {
        self.request_json(Method::POST, endpoints::EXTRACT, Some(req), None, opts)
            .await
    }

    pub async fn transcribe(
        &self,
        req: &TranscribeAudioRequest,
        opts: Option<&CallOptions>,
    ) -> Result<TranscribeAudioResponse, SporkError> {
        self.request_json(
            Method::POST,
            endpoints::TRANSCRIBE,
            Some(req),
            Some("json"),
            opts,
        )
        .await
    }

    pub async fn transcribe_raw(
        &self,
        req: &TranscribeAudioRequest,
        opts: Option<&CallOptions>,
    ) -> Result<RawTextResult, SporkError> {
        let body = encode_payload(Some(req), Some("raw"))?;
        let (status, headers, raw) = self
            .execute(
                Method::POST,
                endpoints::TRANSCRIBE,
                body,
                Some("application/json"),
                "text/plain, text/vtt, application/x-subrip",
                opts,
            )
            .await?;
        decode_raw_text_response(status, &headers, raw)
    }

    pub async fn transcribe_file(
        &self,
        file_bytes: &[u8],
        filename: &str,
        content_type: &str,
        fields: Option<&Value>,
        opts: Option<&CallOptions>,
    ) -> Result<TranscribeAudioResponse, SporkError> {
        let (ct, body) =
            encode_multipart("file", file_bytes, filename, content_type, fields, "json");
        let (status, headers, raw) = self
            .execute(
                Method::POST,
                endpoints::TRANSCRIBE,
                Some(body),
                Some(&ct),
                "application/json",
                opts,
            )
            .await?;
        decode_json_response(status, &headers, &raw)
    }

    pub async fn transcribe_file_raw(
        &self,
        file_bytes: &[u8],
        filename: &str,
        content_type: &str,
        fields: Option<&Value>,
        opts: Option<&CallOptions>,
    ) -> Result<RawTextResult, SporkError> {
        let (ct, body) =
            encode_multipart("file", file_bytes, filename, content_type, fields, "raw");
        let (status, headers, raw) = self
            .execute(
                Method::POST,
                endpoints::TRANSCRIBE,
                Some(body),
                Some(&ct),
                "text/plain, text/vtt, application/x-subrip",
                opts,
            )
            .await?;
        decode_raw_text_response(status, &headers, raw)
    }

    pub async fn generate_image(
        &self,
        req: &GenerateImageRequest,
        opts: Option<&CallOptions>,
    ) -> Result<GenerateImageResponse, SporkError> {
        self.request_json(
            Method::POST,
            endpoints::IMAGE_GENERATE,
            Some(req),
            Some("json"),
            opts,
        )
        .await
    }

    pub async fn generate_image_binary(
        &self,
        req: &GenerateImageRequest,
        opts: Option<&CallOptions>,
    ) -> Result<BinaryResult, SporkError> {
        self.request_binary(
            Method::POST,
            endpoints::IMAGE_GENERATE,
            Some(req),
            Some("binary"),
            opts,
        )
        .await
    }

    pub async fn get_webhook_secret(&self) -> Result<WebhookSecretResponse, SporkError> {
        self.request_json::<(), _>(Method::GET, endpoints::WEBHOOK_SECRET, None, None, None)
            .await
    }

    pub async fn rotate_webhook_secret(&self) -> Result<RotateWebhookSecretResponse, SporkError> {
        self.request_json(
            Method::POST,
            endpoints::WEBHOOK_SECRET_ROTATE,
            Some(&json!({})),
            None,
            None,
        )
        .await
    }

    pub async fn test_webhook(&self, webhook_url: &str) -> Result<TestWebhookResponse, SporkError> {
        self.test_webhook_with_format(webhook_url, None).await
    }

    pub async fn test_webhook_with_format(
        &self,
        webhook_url: &str,
        webhook_format: Option<&str>,
    ) -> Result<TestWebhookResponse, SporkError> {
        let body = match webhook_format {
            Some(fmt) if !fmt.is_empty() => {
                json!({ "webhook_url": webhook_url, "webhook_format": fmt })
            }
            _ => json!({ "webhook_url": webhook_url }),
        };
        self.request_json(
            Method::POST,
            endpoints::WEBHOOK_TEST,
            Some(&body),
            None,
            None,
        )
        .await
    }

    pub async fn list_webhook_deliveries(
        &self,
        limit: u32,
    ) -> Result<ListWebhookDeliveriesResponse, SporkError> {
        let path = format!(
            "{}?limit={}",
            endpoints::WEBHOOK_DELIVERIES,
            limit.clamp(1, 100)
        );
        self.request_json::<(), _>(Method::GET, &path, None, None, None)
            .await
    }
}

fn encode_payload<Req: Serialize>(
    payload: Option<&Req>,
    mode: Option<&str>,
) -> Result<Option<Vec<u8>>, SporkError> {
    let Some(req) = payload else {
        return Ok(None);
    };
    let mut val = serde_json::to_value(req)?;
    if let Some(m) = mode {
        if let Value::Object(ref mut map) = val {
            map.insert("response".to_string(), Value::String(m.to_string()));
        }
    }
    Ok(Some(serde_json::to_vec(&val)?))
}

fn encode_multipart(
    file_field: &str,
    file_bytes: &[u8],
    filename: &str,
    file_content_type: &str,
    fields: Option<&Value>,
    mode: &str,
) -> (String, Vec<u8>) {
    let boundary = format!("spork-{}", Uuid::new_v4().simple());
    let safe_name: String = filename
        .chars()
        .filter(|&c| c != '"' && c != '\r' && c != '\n')
        .collect();
    let safe_name = if safe_name.is_empty() {
        "upload".to_string()
    } else {
        safe_name
    };
    let safe_ct: String = file_content_type
        .chars()
        .filter(|&c| c != '\r' && c != '\n')
        .collect();
    let ct_part = if safe_ct.is_empty() {
        "application/octet-stream"
    } else {
        safe_ct.as_str()
    };

    let mut body = Vec::with_capacity(file_bytes.len() + 256);
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{file_field}\"; filename=\"{safe_name}\"\r\nContent-Type: {ct_part}\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(file_bytes);
    body.extend_from_slice(b"\r\n");

    if let Some(Value::Object(map)) = fields {
        for (k, v) in map {
            if v.is_null() || k == "response" {
                continue;
            }
            let safe_k: String = k
                .chars()
                .filter(|&c| c != '"' && c != '\r' && c != '\n')
                .collect();
            let val_str = match v {
                Value::String(s) => s.clone(),
                Value::Bool(b) => b.to_string(),
                Value::Number(n) => n.to_string(),
                other => other.to_string(),
            };
            body.extend_from_slice(
                format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{safe_k}\"\r\n\r\n{val_str}\r\n")
                    .as_bytes(),
            );
        }
    }
    body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"response\"\r\n\r\n{mode}\r\n--{boundary}--\r\n")
            .as_bytes(),
    );

    (format!("multipart/form-data; boundary={boundary}"), body)
}

fn decode_json_response<Res: DeserializeOwned>(
    status: StatusCode,
    headers: &HeaderMap,
    bytes: &[u8],
) -> Result<Res, SporkError> {
    if !status.is_success() {
        return Err(decode_api_error(status, headers, bytes));
    }
    Ok(serde_json::from_slice(bytes)?)
}

fn decode_binary_response(
    status: StatusCode,
    headers: &HeaderMap,
    bytes: Vec<u8>,
) -> Result<BinaryResult, SporkError> {
    if !status.is_success() {
        return Err(decode_api_error(status, headers, &bytes));
    }
    let credits = header_str(headers, "x-credits-charged")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    Ok(BinaryResult {
        data: bytes,
        content_type: header_str(headers, "content-type")
            .unwrap_or_else(|| "application/octet-stream".to_string()),
        job_id: header_str(headers, "x-job-id"),
        credits_charged: credits,
        result_url: header_str(headers, "x-result-url").filter(|s| !s.is_empty()),
    })
}

fn decode_raw_text_response(
    status: StatusCode,
    headers: &HeaderMap,
    bytes: Vec<u8>,
) -> Result<RawTextResult, SporkError> {
    if !status.is_success() {
        return Err(decode_api_error(status, headers, &bytes));
    }
    let credits = header_str(headers, "x-credits-charged")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    Ok(RawTextResult {
        text: String::from_utf8_lossy(&bytes).into_owned(),
        content_type: header_str(headers, "content-type")
            .unwrap_or_else(|| "text/plain; charset=utf-8".to_string()),
        job_id: header_str(headers, "x-job-id"),
        credits_charged: credits,
    })
}

fn decode_api_error(status: StatusCode, headers: &HeaderMap, bytes: &[u8]) -> SporkError {
    let details: Value = serde_json::from_slice(bytes).unwrap_or_else(|_| json!({}));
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
    let raw_body = if bytes.is_empty() {
        None
    } else {
        let s = String::from_utf8_lossy(bytes);
        Some(s.chars().take(2000).collect())
    };
    SporkError::Api {
        status: status.as_u16(),
        code,
        message,
        request_id: header_str(headers, "x-request-id"),
        retry_after_seconds: parse_retry_after(headers),
        details,
        raw_body,
    }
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
    let jitter_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| (d.subsec_nanos() % 400) as u64)
        .unwrap_or(0);
    if let Some(sec) = retry_after {
        if sec > 0 {
            return Duration::from_secs(sec.min(30))
                .saturating_add(Duration::from_millis(jitter_ms));
        }
    }
    let ms = (300u64.saturating_mul(1u64 << attempt.min(4))).min(4_000);
    Duration::from_millis(ms + jitter_ms)
}

fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}
