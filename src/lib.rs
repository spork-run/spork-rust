pub mod batch;
pub mod client;
pub mod constants;
pub mod error;
pub mod types;
pub mod webhook;

pub use batch::batch;
pub use client::{CallOptions, ListJobsParams, SporkClient, SporkClientBuilder, SDK_VERSION};
pub use constants::*;
pub use error::{BinaryResult, SporkError};
pub use types::*;
pub use webhook::verify_webhook_signature;

#[cfg(test)]
mod tests {
    use super::*;
    use hmac::{Hmac, KeyInit, Mac};
    use sha2::Sha256;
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
    }

    #[tokio::test]
    async fn test_binary_and_delete_job() {
        let base = spawn_mock(vec![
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
        let sig: String = mac
            .finalize()
            .into_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();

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
