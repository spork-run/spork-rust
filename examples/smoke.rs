use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use spork_run::{
    batch_settled, verify_webhook_signature, AspectRatio, CallOptions, EstimateCostRequest,
    FluxModel, GenerateImageRequest, HtmlToPdfRequest, RemoveBackgroundRequest,
    ScreenshotWebsiteRequest, SporkClient, SporkError, Tool, TranscribeAudioRequest,
    UrlToJsonRequest, UrlToMarkdownRequest, ViewportPreset,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

const TINY_PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 8, 0, 0, 0, 8, 8, 2, 0,
    0, 0, 75, 109, 41, 220, 0, 0, 0, 17, 73, 68, 65, 84, 120, 156, 99, 248, 255, 200, 11, 43, 98,
    24, 90, 18, 0, 100, 50, 138, 193, 178, 224, 42, 36, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96,
    130,
];

struct CapturedWebhook {
    raw_body: Vec<u8>,
    headers: HashMap<String, String>,
}

async fn read_http_request(
    sock: &mut tokio::net::TcpStream,
) -> Option<(String, String, HashMap<String, String>, Vec<u8>)> {
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 2048];
    let header_end = loop {
        let n = sock.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        if buf.len() > 65_536 {
            return None;
        }
    };
    let head = std::str::from_utf8(&buf[..header_end]).ok()?;
    let mut lines = head.split("\r\n");
    let first = lines.next()?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let clen: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut body = buf[(header_end + 4)..].to_vec();
    while body.len() < clen {
        let n = sock.read(&mut tmp).await.ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(clen);
    Some((method, path, headers, body))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let api_key = std::env::var("SPORK_API_KEY")
        .map_err(|_| "Set SPORK_API_KEY to run the live smoke test.")?;
    let mut builder = SporkClient::builder(api_key).auto_idempotency_key(true);
    if let Ok(base_url) = std::env::var("SPORK_BASE_URL") {
        if !base_url.trim().is_empty() {
            builder = builder.base_url(base_url);
        }
    }
    let client = Arc::new(builder.build()?);

    let bal = client.get_balance().await?;
    assert!(!bal.account_id.is_empty());
    println!(
        "1. get_balance: tier={} credits={}",
        bal.tier, bal.total_available_credits
    );

    let quote = client
        .estimate_cost(&EstimateCostRequest {
            tool: Some(Tool::ImageGenerate.as_str().into()),
            model: Some(FluxModel::Klein4b.as_str().into()),
            aspect_ratio: Some(AspectRatio::Ratio16x9.as_str().into()),
            transparent_background: Some(true),
            ..Default::default()
        })
        .await?;
    assert_eq!(quote.credits, 3);
    println!(
        "2. estimate_cost: credits={} usd={}",
        quote.credits, quote.usd
    );

    let tools = vec![Tool::Screenshot, Tool::HtmlToPdf, Tool::UrlToMarkdown];
    let c_batch = Arc::clone(&client);
    let settled = batch_settled(tools, 3, move |t| {
        let c = Arc::clone(&c_batch);
        async move {
            c.estimate_cost(&EstimateCostRequest {
                tool: Some(t.as_str().into()),
                ..Default::default()
            })
            .await
        }
    })
    .await;
    assert_eq!(settled.len(), 3);
    for res in &settled {
        let q = res.as_ref().expect("batch estimate ok");
        assert_eq!(q.credits, 1);
    }
    println!("3. batch_settled (3 concurrent estimates): ok");

    match client.get_job("job_ci_nonexistent_000").await {
        Err(SporkError::Api { status, .. }) if status == 404 => {}
        other => panic!("expected 404 Api error, got {:?}", other),
    }
    println!("4. get_job 404 error decoding: ok");

    let idem = CallOptions {
        idempotency_key: Some(SporkClient::new_idempotency_key()),
    };
    let md_req = UrlToMarkdownRequest {
        url: "https://example.com".into(),
        only_main_content: Some(true),
        ..Default::default()
    };
    let md1 = client.url_to_markdown(&md_req, Some(&idem)).await?;
    assert!(md1.markdown.to_lowercase().contains("example domain"));
    let md2 = client.url_to_markdown(&md_req, Some(&idem)).await?;
    assert_eq!(md2.job_id, md1.job_id);
    println!(
        "5. url_to_markdown + live Idempotency-Key replay: job_id={} chars={}",
        md1.job_id,
        md1.markdown.len()
    );

    let pdf = client
        .html_to_pdf_binary(
            &HtmlToPdfRequest {
                html: Some("<h1>Spork Smoke Test</h1>".into()),
                format: Some("A4".into()),
                store: Some(false),
                ..Default::default()
            },
            None,
        )
        .await?;
    assert!(pdf.data.starts_with(b"%PDF-"));
    println!(
        "6. html_to_pdf_binary: bytes={} job_id={:?}",
        pdf.data.len(),
        pdf.job_id
    );

    let fields = serde_json::json!({
        "width": 16,
        "height": 16,
        "format": "webp",
        "store": false
    });
    let webp = client
        .image_transform_file_binary(TINY_PNG, "tiny.png", "image/png", Some(&fields), None)
        .await?;
    assert!(webp.data.len() >= 12 && &webp.data[0..4] == b"RIFF" && &webp.data[8..12] == b"WEBP");
    println!(
        "7. image_transform_file_binary (live multipart -> WebP): bytes={} job_id={:?}",
        webp.data.len(),
        webp.job_id
    );

    let webhook_public_url = std::env::var("SPORK_WEBHOOK_PUBLIC_URL")
        .unwrap_or_default()
        .trim()
        .to_string();
    let webhook_listen_port: u16 = std::env::var("SPORK_WEBHOOK_LISTEN_PORT")
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    let webhook_secret = std::env::var("SPORK_WEBHOOK_SECRET")
        .unwrap_or_default()
        .trim()
        .to_string();

    let mut captured_rx: Option<oneshot::Receiver<CapturedWebhook>> = None;
    let mut server_task: Option<tokio::task::JoinHandle<()>> = None;

    if !webhook_public_url.is_empty() && webhook_listen_port > 0 {
        let listener = TcpListener::bind(("127.0.0.1", webhook_listen_port)).await?;
        let (tx, rx) = oneshot::channel();
        captured_rx = Some(rx);
        server_task = Some(tokio::spawn(async move {
            let mut tx = Some(tx);
            while let Ok((mut sock, _)) = listener.accept().await {
                if let Some((method, path, headers, body)) = read_http_request(&mut sock).await {
                    if method == "GET" && path == "/health" {
                        let _ = sock
                            .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                            .await;
                    } else if method == "POST" && path == "/webhook" {
                        let _ = sock
                            .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}")
                            .await;
                        if let Some(sender) = tx.take() {
                            let _ = sender.send(CapturedWebhook {
                                raw_body: body,
                                headers,
                            });
                        }
                    } else {
                        let _ = sock
                            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                            .await;
                    }
                    let _ = sock.shutdown().await;
                }
            }
        }));

        let health_url = webhook_public_url.replace("/webhook", "/health");
        let probe_client = reqwest::Client::builder()
            .timeout(Duration::from_secs(3))
            .build()?;
        let mut ready = false;
        for _ in 0..25 {
            if let Ok(resp) = probe_client.get(&health_url).send().await {
                if resp.status().is_success() && resp.text().await.unwrap_or_default() == "ok" {
                    ready = true;
                    break;
                }
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        assert!(
            ready,
            "Quick Tunnel did not become reachable at {health_url}"
        );
    }

    let shot = client
        .screenshot(
            &ScreenshotWebsiteRequest {
                url: Some("https://example.com".into()),
                viewport_preset: Some(ViewportPreset::Desktop.as_str().into()),
                webhook_url: if captured_rx.is_some() {
                    Some(webhook_public_url.clone())
                } else {
                    None
                },
                ..Default::default()
            },
            None,
        )
        .await?;
    assert!(shot.url.is_some());
    println!(
        "8. screenshot: job_id={} bytes={}",
        shot.job_id, shot.output_bytes
    );

    if let Some(rx) = captured_rx {
        let got = tokio::time::timeout(Duration::from_secs(15), rx)
            .await
            .map_err(|_| "timed out waiting for live webhook POST")??;
        assert!(
            !got.headers.contains_key("x-spork-signature"),
            "legacy X-Spork-Signature must not be sent"
        );
        let wh_id = got.headers.get("webhook-id").cloned().unwrap_or_default();
        let wh_ts = got
            .headers
            .get("webhook-timestamp")
            .cloned()
            .unwrap_or_default();
        let wh_sig = got
            .headers
            .get("webhook-signature")
            .cloned()
            .unwrap_or_default();
        assert!(!wh_id.is_empty());
        assert!(!wh_ts.is_empty() && wh_ts.bytes().all(|b| b.is_ascii_digit()));
        assert!(wh_sig.starts_with("v1,") && wh_sig.len() == 47);
        if !webhook_secret.is_empty() {
            assert!(
                verify_webhook_signature(
                    &got.raw_body,
                    &wh_id,
                    &wh_ts,
                    &wh_sig,
                    &webhook_secret,
                    300,
                    None
                ),
                "verify_webhook_signature failed on live webhook"
            );
        }
        if !webhook_secret.is_empty() {
            // Assert through the SDK's typed parser, not just the raw JSON.
            let evt = spork_run::parse_webhook_event(
                &got.raw_body,
                &wh_id,
                &wh_ts,
                &wh_sig,
                &webhook_secret,
                300,
                None,
            )?;
            assert_eq!(evt.id.as_deref(), Some(wh_id.as_str()));
            assert_eq!(evt.job_id.as_deref(), Some(shot.job_id.as_str()));
            assert_eq!(
                evt.data.as_ref().and_then(|d| d.job_id.as_deref()),
                Some(shot.job_id.as_str())
            );
        }
        let val: serde_json::Value = serde_json::from_slice(&got.raw_body)?;
        assert_eq!(val["event"].as_str(), Some("job.succeeded"));
        assert_eq!(val["id"].as_str(), Some(wh_id.as_str()));
        assert_eq!(val["data"]["job_id"].as_str(), Some(shot.job_id.as_str()));
        println!(
            "8b. live Standard Webhooks delivery verified: webhook_id={} job_id={} hmac_checked={}",
            wh_id,
            shot.job_id,
            !webhook_secret.is_empty()
        );
    }
    if let Some(task) = server_task {
        task.abort();
    }

    let purged = client.delete_job(&shot.job_id).await?;
    assert!(purged.purged);
    println!(
        "9. delete_job: purged={} r2_deleted={}",
        purged.purged, purged.r2_deleted
    );

    let cutout = client
        .remove_background_binary(
            &RemoveBackgroundRequest {
                image_url: Some("https://spork.run/samples/lamp.jpg".into()),
                store: Some(false),
                ..Default::default()
            },
            None,
        )
        .await?;
    assert!(cutout.data.starts_with(b"\x89PNG"));
    println!(
        "10. remove_background_binary: bytes={} job_id={:?}",
        cutout.data.len(),
        cutout.job_id
    );

    let srt = client
        .transcribe_raw(
            &TranscribeAudioRequest {
                audio_url: Some("https://spork.run/samples/jfk-moon.mp3".into()),
                response_format: Some("srt".into()),
                ..Default::default()
            },
            None,
        )
        .await?;
    assert!(srt.text.contains("-->"));
    println!(
        "11. transcribe_raw (SRT): chars={} job_id={:?}",
        srt.text.len(),
        srt.job_id
    );

    let extracted = client
        .url_to_json(
            &UrlToJsonRequest {
                url: "https://example.com".into(),
                schema: serde_json::json!({
                    "type": "object",
                    "properties": { "title": { "type": "string" } },
                    "required": ["title"]
                }),
                ..Default::default()
            },
            None,
        )
        .await?;
    assert!(extracted.data.is_object());
    println!(
        "12. url_to_json: job_id={} data={}",
        extracted.job_id, extracted.data
    );

    if bal.tier != "free" {
        let gen = client
            .generate_image_binary(
                &GenerateImageRequest {
                    prompt: "minimalist yellow spork icon on white background".into(),
                    model: Some(FluxModel::Klein4b.as_str().into()),
                    aspect_ratio: Some(AspectRatio::Ratio1x1.as_str().into()),
                    store: Some(false),
                    ..Default::default()
                },
                None,
            )
            .await?;
        assert!(gen.data.len() > 500);
        println!(
            "13. generate_image_binary (FLUX.2): bytes={} job_id={:?}",
            gen.data.len(),
            gen.job_id
        );
    } else {
        println!("13. generate_image_binary (FLUX.2): skipped on tier=free");
    }

    println!("ALL LIVE SMOKE CHECKS PASSED");
    Ok(())
}
