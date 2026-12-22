#![forbid(unsafe_code)]

//! Official async Rust SDK for the [Spork API](https://spork.run): website screenshots, HTML to PDF,
//! URL to Markdown, structured JSON extraction, background removal, WebP/AVIF image transforms,
//! Whisper audio transcription (SRT/VTT), and FLUX.2 image generation.
//!
//! Uses `reqwest 0.12` with pure-Rust `rustls-ring` TLS by default (no OpenSSL or CMake required,
//! compatible with `musl` and Alpine Docker images) and enforces `#![forbid(unsafe_code)]`.
//!
//! ```no_run
//! use spork_run::{ScreenshotWebsiteRequest, SporkClient, ViewportPreset};
//!
//! # async fn run() -> Result<(), spork_run::SporkError> {
//! let client = SporkClient::from_env()?;
//! let shot = client
//!     .screenshot(
//!         &ScreenshotWebsiteRequest {
//!             url: Some("https://example.com".into()),
//!             viewport_preset: Some(ViewportPreset::Desktop.as_str().into()),
//!             ..Default::default()
//!         },
//!         None,
//!     )
//!     .await?;
//! println!("{}", shot.job_id);
//! # Ok(())
//! # }
//! ```

pub mod batch;
pub mod client;
pub mod constants;
pub mod error;
pub mod types;
pub mod webhook;

pub use batch::{batch, batch_settled};
pub use client::{CallOptions, ListJobsParams, SporkClient, SporkClientBuilder, SDK_VERSION};
pub use constants::*;
pub use error::{BinaryResult, RawTextResult, SporkError};
pub use types::*;
pub use webhook::{
    parse_webhook_event, verify_webhook_signature, WebhookEvent, WebhookEventData,
    WEBHOOK_ID_HEADER, WEBHOOK_SIGNATURE_HEADER, WEBHOOK_TIMESTAMP_HEADER,
};

#[cfg(test)]
mod tests {
    use super::*;
    use hmac::{Hmac, Mac};
    use serde_json::json;
    use sha2::Sha256;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn spawn_mock(
        responses: Vec<(u16, &'static str, &'static str)>,
    ) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let captured = Arc::new(Mutex::new(Vec::new()));
        let captured_clone = Arc::clone(&captured);
        tokio::spawn(async move {
            for (status, extra_headers, body) in responses {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = vec![0u8; 16384];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                captured_clone
                    .lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&buf[..n]).into_owned());
                let resp = format!(
                    "HTTP/1.1 {status} OK\r\n{extra_headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            }
        });
        (format!("http://{addr}"), captured)
    }

    fn encode_b64(bytes: &[u8]) -> String {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::with_capacity(((bytes.len() + 2) / 3) * 4);
        for chunk in bytes.chunks(3) {
            let b0 = chunk[0] as u32;
            let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
            let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
            let triple = (b0 << 16) | (b1 << 8) | b2;
            out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
            out.push(if chunk.len() > 1 {
                TABLE[((triple >> 6) & 0x3f) as usize] as char
            } else {
                '='
            });
            out.push(if chunk.len() > 2 {
                TABLE[(triple & 0x3f) as usize] as char
            } else {
                '='
            });
        }
        out
    }

    fn sign_webhook_key(key: &[u8], id: &str, ts: i64, body: &[u8]) -> String {
        type HmacSha256 = Hmac<Sha256>;
        let mut mac = HmacSha256::new_from_slice(key).unwrap();
        mac.update(id.as_bytes());
        mac.update(b".");
        mac.update(ts.to_string().as_bytes());
        mac.update(b".");
        mac.update(body);
        encode_b64(&mac.finalize().into_bytes())
    }

    #[tokio::test]
    async fn test_screenshot_retry_429_with_identical_idempotency_key() {
        let (base, captured) = spawn_mock(vec![
            (
                429,
                "Retry-After: 0\r\nContent-Type: application/json\r\n",
                "{\"error\":\"concurrency_limit_exceeded\",\"message\":\"Busy\"}",
            ),
            (
                200,
                "Content-Type: application/json\r\n",
                "{\"job_id\":\"job_1\",\"status\":\"succeeded\",\"credits_used\":1,\"url\":\"https://cdn.spork.run/1.png\"}",
            ),
        ])
        .await;

        let client = SporkClient::builder("spork_live_abc")
            .base_url(base)
            .auto_idempotency_key(true)
            .build()
            .unwrap();
        let out = client
            .screenshot(
                &ScreenshotWebsiteRequest {
                    url: Some("https://example.com".into()),
                    viewport_preset: Some(ViewportPreset::Desktop.as_str().into()),
                    ..Default::default()
                },
                None,
            )
            .await
            .unwrap();
        assert_eq!(out.job_id, "job_1");
        assert_eq!(out.credits_used, 1);

        let reqs = captured.lock().unwrap();
        assert_eq!(reqs.len(), 2);
        let extract_key = |raw: &str| -> Option<String> {
            raw.lines()
                .find(|l| l.to_ascii_lowercase().starts_with("idempotency-key:"))
                .map(|l| l.split_once(':').unwrap().1.trim().to_string())
        };
        let k1 = extract_key(&reqs[0]).expect("first request has idempotency key");
        let k2 = extract_key(&reqs[1]).expect("retry has idempotency key");
        assert_eq!(k1, k2);
    }

    #[tokio::test]
    async fn test_bails_out_on_long_retry_after_no_retry_non_idempotent_and_errors() {
        // 1. Retry-After: 60 MUST bail out immediately even with max_retries(3) + auto_idempotency_key(true)
        let (base_ra, cap_ra) = spawn_mock(vec![(
            429,
            "Retry-After: 60\r\nContent-Type: application/json\r\n",
            "{\"error\":\"rate_limited\",\"message\":\"Too many\"}",
        )])
        .await;
        let client_ra = SporkClient::builder("spork_live_abc")
            .base_url(base_ra)
            .auto_idempotency_key(true)
            .max_retries(3)
            .build()
            .unwrap();
        let err1 = client_ra
            .screenshot(
                &ScreenshotWebsiteRequest {
                    url: Some("https://example.com".into()),
                    ..Default::default()
                },
                None,
            )
            .await
            .unwrap_err();
        assert!(err1.is_rate_limited());
        assert!(err1.is_retryable());
        assert!(!err1.is_insufficient_credits());
        assert_eq!(cap_ra.lock().unwrap().len(), 1);

        // 2. Non-idempotent POST MUST NOT retry on 503 even with max_retries(2)
        let (base_503, cap_503) = spawn_mock(vec![(
            503,
            "Content-Type: application/json\r\n",
            "{\"error\":\"service_unavailable\",\"message\":\"Busy\"}",
        )])
        .await;
        let client_no_idem = SporkClient::builder("spork_live_abc")
            .base_url(base_503)
            .max_retries(2)
            .build()
            .unwrap();
        let err_503 = client_no_idem
            .screenshot(
                &ScreenshotWebsiteRequest {
                    url: Some("https://example.com".into()),
                    ..Default::default()
                },
                None,
            )
            .await
            .unwrap_err();
        assert_eq!(err_503.status(), Some(503));
        assert!(err_503.is_retryable());
        assert_eq!(cap_503.lock().unwrap().len(), 1);

        // 3. HTML 502, 402 insufficient credits, and non-JSON 200
        let (base_errs, cap_errs) = spawn_mock(vec![
            (
                502,
                "Content-Type: text/html\r\n",
                "<html><body>502 Bad Gateway</body></html>",
            ),
            (
                402,
                "Content-Type: application/json\r\n",
                "{\"error\":\"insufficient_credits\",\"message\":\"Top up\"}",
            ),
            (200, "Content-Type: text/html\r\n", "<html>not json</html>"),
        ])
        .await;
        let client_errs = SporkClient::builder("spork_live_abc")
            .base_url(base_errs)
            .max_retries(0)
            .build()
            .unwrap();

        let err2 = client_errs.get_balance().await.unwrap_err();
        assert!(err2.is_retryable());
        assert_eq!(err2.status(), Some(502));

        let err3 = client_errs.get_balance().await.unwrap_err();
        assert!(err3.is_insufficient_credits());
        assert!(!err3.is_retryable());

        let err4 = client_errs.get_balance().await.unwrap_err();
        assert!(matches!(err4, SporkError::Json(_)));
        assert_eq!(cap_errs.lock().unwrap().len(), 3);
    }

    #[tokio::test]
    async fn test_env_fallback_and_job_id_escaping() {
        let prev = std::env::var("SPORK_API_KEY").ok();
        std::env::set_var("SPORK_API_KEY", "spork_live_env_rust");
        let (base, captured) = spawn_mock(vec![(
            200,
            "Content-Type: application/json\r\n",
            "{\"job_id\":\"job_1\",\"tool\":\"screenshot\",\"status\":\"succeeded\",\"credits_used\":1}",
        )])
        .await;
        let client = SporkClient::builder("").base_url(base).build().unwrap();
        let job = client.get_job("job/../../admin").await.unwrap();
        match prev {
            Some(v) => std::env::set_var("SPORK_API_KEY", v),
            None => std::env::remove_var("SPORK_API_KEY"),
        }
        assert_eq!(job.job_id, "job_1");
        let reqs = captured.lock().unwrap();
        assert!(reqs[0].contains("GET /v1/jobs/job%2F..%2F..%2Fadmin "));
        assert!(reqs[0]
            .to_ascii_lowercase()
            .contains("authorization: bearer spork_live_env_rust"));
    }

    #[tokio::test]
    async fn test_multipart_uploads_and_transcribe_raw() {
        let (base, captured) = spawn_mock(vec![
            (
                200,
                "Content-Type: application/json\r\n",
                "{\"job_id\":\"job_bg\",\"status\":\"succeeded\",\"credits_used\":1,\"url\":\"https://cdn.spork.run/cut.png\"}",
            ),
            (
                200,
                "Content-Type: image/webp\r\nX-Job-Id: job_img\r\nX-Credits-Charged: 1\r\nX-Partial-Load: true\r\n",
                "WEBP",
            ),
            (
                200,
                "Content-Type: text/vtt\r\nX-Job-Id: job_vtt\r\nX-Credits-Charged: 1\r\n",
                "WEBVTT\n\n00:00.000 --> 00:01.000\nHi\n",
            ),
            (
                200,
                "Content-Type: application/x-subrip\r\nX-Job-Id: job_srt\r\nX-Credits-Charged: 2\r\n",
                "1\n00:00:00,000 --> 00:00:02,000\nHello\n",
            ),
        ])
        .await;

        let client = SporkClient::builder("spork_live_abc")
            .base_url(base)
            .build()
            .unwrap();

        let bg = client
            .remove_background_file(
                b"PNGDATA",
                "photo.png",
                "image/png",
                Some(&json!({"crop": true})),
                None,
            )
            .await
            .unwrap();
        assert_eq!(bg.job_id, "job_bg");

        let img = client
            .image_transform_file_binary(
                b"JPGDATA",
                "hero.jpg",
                "image/jpeg",
                Some(&json!({"width": 600})),
                None,
            )
            .await
            .unwrap();
        assert_eq!(&img.data[..], b"WEBP");
        assert!(img.partial_load);

        let vtt = client
            .transcribe_file_raw(
                b"MP3DATA",
                "clip.mp3",
                "audio/mpeg",
                Some(&json!({"response_format": "vtt"})),
                None,
            )
            .await
            .unwrap();
        assert!(vtt.text.starts_with("WEBVTT"));
        assert_eq!(vtt.job_id.as_deref(), Some("job_vtt"));

        let srt = client
            .transcribe_raw(
                &TranscribeAudioRequest {
                    audio_url: Some("https://example.com/a.mp3".into()),
                    response_format: Some("srt".into()),
                    ..Default::default()
                },
                None,
            )
            .await
            .unwrap();
        assert!(srt.text.contains("00:00:00,000"));
        assert_eq!(srt.credits_charged, 2);

        let reqs = captured.lock().unwrap();
        assert!(reqs[0].contains("name=\"image_file\"; filename=\"photo.png\""));
        assert!(reqs[0].contains("PNGDATA"));
        assert!(reqs[2].contains("name=\"file\"; filename=\"clip.mp3\""));
    }

    #[tokio::test]
    async fn test_binary_and_delete_job() {
        let (base, _) = spawn_mock(vec![
            (
                200,
                "Content-Type: application/pdf\r\nX-Job-Id: job_pdf\r\nX-Credits-Charged: 1\r\n",
                "%PDF-1.4",
            ),
            (
                200,
                "Content-Type: application/json\r\n",
                "{\"purged\":true,\"job_id\":\"job_pdf\",\"r2_deleted\":true}",
            ),
        ])
        .await;

        let client = SporkClient::builder("spork_live_abc")
            .base_url(base)
            .build()
            .unwrap();
        let bin = client
            .html_to_pdf_binary(
                &HtmlToPdfRequest {
                    html: Some("<h1>Hi</h1>".into()),
                    store: Some(false),
                    ..Default::default()
                },
                None,
            )
            .await
            .unwrap();
        assert_eq!(&bin.data[..], b"%PDF-1.4");
        assert_eq!(bin.job_id.as_deref(), Some("job_pdf"));

        let purged = client.delete_job("job_pdf").await.unwrap();
        assert!(purged.purged);
        assert!(purged.r2_deleted);
    }

    #[tokio::test]
    async fn test_batch_preserves_order_and_propagates_error() {
        let in_flight = Arc::new(AtomicUsize::new(0));
        let max_seen = Arc::new(AtomicUsize::new(0));
        let in_flight_cb = Arc::clone(&in_flight);
        let max_seen_cb = Arc::clone(&max_seen);
        let out = batch(vec![1usize, 2, 3, 4, 5, 6], 2, move |n| {
            let in_flight = Arc::clone(&in_flight_cb);
            let max_seen = Arc::clone(&max_seen_cb);
            async move {
                let cur = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                max_seen.fetch_max(cur, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis((7 - n as u64) * 5)).await;
                in_flight.fetch_sub(1, Ordering::SeqCst);
                Ok::<_, &'static str>(n * 10)
            }
        })
        .await
        .unwrap();
        assert_eq!(out, vec![10, 20, 30, 40, 50, 60]);
        assert!(max_seen.load(Ordering::SeqCst) <= 2);

        let err = batch(vec![1, 2, 3], 2, |n| async move {
            if n == 2 {
                Err("boom")
            } else {
                Ok(n)
            }
        })
        .await
        .unwrap_err();
        assert_eq!(err, "boom");
    }

    #[test]
    fn test_verify_webhook_signature_rotated_utf8_and_fuzz() {
        let raw_key = [0x42u8; 32];
        let secret = format!("whsec_{}", encode_b64(&raw_key));
        let id = "dlv_0123456789abcdef01234567";
        let body =
            r#"{"event":"job.succeeded","job_id":"job_1","title":"Café 日本語 🚀"}"#.as_bytes();
        let ts = 1_760_000_000i64;
        let ts_str = ts.to_string();
        let sig = sign_webhook_key(&raw_key, id, ts, body);
        let old_sig = encode_b64(&[0x11u8; 32]);

        assert!(verify_webhook_signature(
            body,
            id,
            &ts_str,
            &format!("v1,{sig}"),
            &secret,
            300,
            Some(ts + 300)
        ));
        assert!(verify_webhook_signature(
            body,
            id,
            &ts_str,
            &format!("v1,{sig}"),
            &secret,
            300,
            Some(ts - 300)
        ));
        assert!(verify_webhook_signature(
            body,
            id,
            &ts_str,
            &format!("v1,{old_sig} v1,{sig}"),
            &secret,
            300,
            Some(ts + 5)
        ));

        // Legacy whsec_spork_* UTF-8 fallback
        let legacy_secret = "whsec_spork_legacy_secret";
        let legacy_sig = sign_webhook_key(legacy_secret.as_bytes(), id, ts, body);
        assert!(verify_webhook_signature(
            body,
            id,
            &ts_str,
            &format!("v1,{legacy_sig}"),
            legacy_secret,
            300,
            Some(ts)
        ));

        let too_many = format!("{}v1,{sig}", format!("v1,{old_sig} ").repeat(5));
        assert!(!verify_webhook_signature(
            body,
            id,
            &ts_str,
            &too_many,
            &secret,
            300,
            Some(ts + 5)
        ));
        assert!(!verify_webhook_signature(
            b"tampered",
            id,
            &ts_str,
            &format!("v1,{sig}"),
            &secret,
            300,
            Some(ts + 5)
        ));
        assert!(!verify_webhook_signature(
            body,
            id,
            &ts_str,
            &format!("v1,{sig}"),
            &secret,
            300,
            Some(ts + 301)
        ));
        assert!(!verify_webhook_signature(
            body,
            id,
            &ts_str,
            &format!("v1,{sig}"),
            &secret,
            300,
            Some(ts - 301)
        ));

        let mut fuzz = vec![
            "".to_string(),
            "v1,".to_string(),
            "v1,zz".to_string(),
            format!("v2,{sig}"),
        ];
        for i in 0..200 {
            fuzz.push(format!("v1,{}", "A".repeat((i % 60) as usize)));
        }
        for h in fuzz {
            assert!(!verify_webhook_signature(
                body,
                id,
                &ts_str,
                &h,
                &secret,
                300,
                Some(ts + 5)
            ));
        }
    }

    #[tokio::test]
    async fn test_refuses_302_redirect_without_leaking_auth() {
        let (trap_base, trap_captured) = spawn_mock(vec![(200, "", "leaked")]).await;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let loc = format!("{trap_base}/steal");
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf).await;
            let resp = format!(
                "HTTP/1.1 302 Found\r\nLocation: {loc}\r\nContent-Length: 5\r\nConnection: close\r\n\r\nFound"
            );
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.shutdown().await;
        });

        let client = SporkClient::builder("spork_live_secret")
            .base_url(format!("http://{addr}"))
            .build()
            .unwrap();
        let err = client.get_balance().await.unwrap_err();
        assert_eq!(err.status(), Some(302));
        assert_eq!(trap_captured.lock().unwrap().len(), 0);
    }

    #[tokio::test]
    async fn test_redacted_debug_invalid_idem_batch_settled_and_parse_webhook() {
        let client = SporkClient::new("spork_live_never_log_this").unwrap();
        let dbg = format!("{client:?}");
        assert!(!dbg.contains("spork_live_never_log_this"));
        assert!(dbg.contains("[REDACTED]"));

        // Invalid header chars in Idempotency-Key must return InvalidConfig, never silently drop
        let bad_opts = CallOptions::with_idempotency_key("bad\r\nkey");
        let err = client
            .screenshot(
                &ScreenshotWebsiteRequest {
                    url: Some("https://example.com".into()),
                    ..Default::default()
                },
                Some(&bad_opts),
            )
            .await
            .unwrap_err();
        assert!(matches!(err, SporkError::InvalidConfig(_)));

        let settled = batch_settled(vec![1, 2, 3], 2, |n| async move {
            if n == 2 {
                Err("item2")
            } else {
                Ok(n * 10)
            }
        })
        .await;
        assert_eq!(settled, vec![Ok(10), Err("item2"), Ok(30)]);

        let raw_key = [0x33u8; 32];
        let secret = format!("whsec_{}", encode_b64(&raw_key));
        let id = "dlv_evt_rust";
        let ts = 1_760_000_000i64;
        let payload = br#"{"id":"dlv_evt_rust","event":"job.succeeded","timestamp":"2025-10-09T08:53:20.000Z","data":{"job_id":"job_rust_9","status":"succeeded","url":"https://cdn.sporkrun.com/r/job_rust_9.png","credits_used":2,"latency_ms":812,"balance_remaining":998}}"#;
        let sig = sign_webhook_key(&raw_key, id, ts, payload);
        let evt = parse_webhook_event(
            payload,
            id,
            &ts.to_string(),
            &format!("v1,{sig}"),
            &secret,
            300,
            Some(ts),
        )
        .unwrap();
        assert_eq!(evt.event, "job.succeeded");
        assert_eq!(evt.job_id.as_deref(), Some("job_rust_9"));
        assert_eq!(evt.id.as_deref(), Some("dlv_evt_rust"));
        assert_eq!(evt.credits_used, Some(2));
        let data = evt.data.as_ref().expect("nested data");
        assert_eq!(data.latency_ms, Some(812));
        assert_eq!(
            data.extra.get("balance_remaining").and_then(|v| v.as_i64()),
            Some(998)
        );
    }

    #[tokio::test]
    async fn test_ephyra_regressions_webhook_overflow_strict_t_builder_and_503_retry_after() {
        let raw_key = [0x55u8; 32];
        let secret = format!("whsec_{}", encode_b64(&raw_key));
        let id = "dlv_ephyra_reg";
        let payload = br#"{"event":"job.succeeded"}"#;

        // 1. Extreme i64 timestamps must never overflow/panic on subtraction (Ephyra shrunk counterexample)
        let extreme_ts = 4_689_595_591_293_707_452i64;
        let extreme_sig = sign_webhook_key(&raw_key, id, extreme_ts, payload);
        assert!(!verify_webhook_signature(
            payload,
            id,
            &extreme_ts.to_string(),
            &format!("v1,{extreme_sig}"),
            &secret,
            0,
            Some(-4_533_776_445_561_068_357i64),
        ));

        // 2. Reject `+` prefixed timestamps and empty IDs
        let ts = 1_760_000_000i64;
        let sig = sign_webhook_key(&raw_key, id, ts, payload);
        assert!(!verify_webhook_signature(
            payload,
            id,
            &format!("+{ts}"),
            &format!("v1,{sig}"),
            &secret,
            300,
            Some(ts),
        ));
        assert!(!verify_webhook_signature(
            payload,
            "",
            &ts.to_string(),
            &format!("v1,{sig}"),
            &secret,
            300,
            Some(ts),
        ));

        // 3. Reject control chars / CRLF in api_key and base_url at build time
        assert!(matches!(
            SporkClient::new("spork_live_abc\r\nX-Evil: 1"),
            Err(SporkError::InvalidConfig(_))
        ));
        assert!(matches!(
            SporkClient::builder("spork_live_ok")
                .base_url("https://api.spork.run\r\nHost: evil")
                .build(),
            Err(SporkError::InvalidConfig(_))
        ));

        // 4. 503 with huge Retry-After (>30s) must bail fast instead of sleeping 3600s or overflowing Duration
        let (base, captured) = spawn_mock(vec![(
            503,
            "Retry-After: 3600\r\nContent-Type: application/json\r\n",
            r#"{"error":"overloaded","message":"busy"}"#,
        )])
        .await;
        let client = SporkClient::builder("spork_live_test")
            .base_url(base)
            .max_retries(2)
            .build()
            .unwrap();
        let res = tokio::time::timeout(Duration::from_secs(2), client.get_balance()).await;
        assert!(
            res.is_ok(),
            "503 with Retry-After: 3600 must bail immediately"
        );
        assert_eq!(res.unwrap().unwrap_err().status(), Some(503));
        assert_eq!(captured.lock().unwrap().len(), 1);

        // 5. v0.2.0 hardening: reject unsafe webhook-id and oversized signature headers
        let ok_ts = 1_760_000_000i64;
        let ok_sig = sign_webhook_key(&raw_key, id, ok_ts, payload);
        assert!(!verify_webhook_signature(
            payload,
            "dlv_bad id",
            &ok_ts.to_string(),
            &format!("v1,{ok_sig}"),
            &secret,
            300,
            Some(ok_ts),
        ));
        let huge_hdr = format!("v1,{ok_sig} {}", "x".repeat(4100));
        assert!(!verify_webhook_signature(
            payload,
            id,
            &ok_ts.to_string(),
            &huge_hdr,
            &secret,
            300,
            Some(ok_ts),
        ));
    }

    #[tokio::test]
    async fn test_job_in_progress_409_is_replayed_with_same_key() {
        let (base, captured) = spawn_mock(vec![
            (
                409,
                "Content-Type: application/json\r\n",
                "{\"error\":\"job_in_progress\",\"message\":\"running\",\"job_id\":\"job_9\"}",
            ),
            (
                200,
                "Content-Type: application/json\r\n",
                "{\"job_id\":\"job_9\",\"status\":\"succeeded\",\"credits_used\":1}",
            ),
        ])
        .await;
        let client = SporkClient::builder("spork_live_abc")
            .base_url(base)
            .build()
            .unwrap();
        let out = client
            .html_to_pdf(
                &HtmlToPdfRequest {
                    html: Some("<p>hi</p>".into()),
                    ..Default::default()
                },
                Some(&CallOptions::with_idempotency_key("pdf-key-0001")),
            )
            .await
            .unwrap();
        assert_eq!(out.job_id, "job_9");
        let reqs = captured.lock().unwrap();
        assert_eq!(reqs.len(), 2);
        assert!(reqs
            .iter()
            .all(|r| r.to_ascii_lowercase().contains("idempotency-key: pdf-key-0001")));
    }

    #[tokio::test]
    async fn test_other_409_and_unkeyed_job_in_progress_are_not_retried() {
        let (base, captured) = spawn_mock(vec![
            (
                409,
                "Content-Type: application/json\r\n",
                "{\"error\":\"job_settlement_lost\",\"message\":\"lost\",\"job_id\":\"job_7\"}",
            ),
            (
                409,
                "Content-Type: application/json\r\n",
                "{\"error\":\"job_in_progress\",\"message\":\"running\",\"job_id\":\"job_8\"}",
            ),
        ])
        .await;
        let client = SporkClient::builder("spork_live_abc")
            .base_url(base)
            .build()
            .unwrap();
        let req = HtmlToPdfRequest {
            html: Some("<p>hi</p>".into()),
            ..Default::default()
        };
        let err = client
            .html_to_pdf(&req, Some(&CallOptions::with_idempotency_key("pdf-key-0002")))
            .await
            .unwrap_err();
        assert_eq!(err.code(), Some("job_settlement_lost"));
        assert_eq!(err.job_id(), Some("job_7"));
        assert!(!err.is_retryable());

        let err = client.html_to_pdf(&req, None).await.unwrap_err();
        assert_eq!(err.status(), Some(409));
        assert_eq!(err.job_id(), Some("job_8"));
        assert!(err.is_retryable());
        assert_eq!(captured.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn test_sdk_version_header_tracks_crate_version() {
        assert_eq!(SDK_VERSION, env!("CARGO_PKG_VERSION"));
        let (base, captured) = spawn_mock(vec![(
            200,
            "Content-Type: application/json\r\n",
            "{\"webhook_signing_secret\":\"whsec_x\"}",
        )])
        .await;
        let client = SporkClient::builder("spork_live_abc")
            .base_url(base)
            .build()
            .unwrap();
        client.get_webhook_secret().await.unwrap();
        let raw = captured.lock().unwrap()[0].to_ascii_lowercase();
        assert!(raw.contains(&format!("x-spork-sdk: spork-rust/{SDK_VERSION}")));
        assert!(raw.contains(&format!("user-agent: spork-rust/{SDK_VERSION}")));
    }

    #[test]
    fn test_client_and_futures_are_send_sync() {
        fn assert_send<T: Send>(_: &T) {}
        fn assert_send_sync<T: Send + Sync + 'static>() {}
        assert_send_sync::<SporkClient>();
        assert_send_sync::<SporkError>();
        let client = SporkClient::new("spork_live_abc").unwrap();
        let shot = ScreenshotWebsiteRequest::default();
        assert_send(&client.screenshot(&shot, None));
        assert_send(&client.list_jobs(None));
        assert_send(&client.transcribe_file(b"x", "a.mp3", "audio/mpeg", None, None));
    }
}
