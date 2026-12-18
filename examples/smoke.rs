use std::sync::Arc;

use spork_run::{
    batch_settled, AspectRatio, CallOptions, EstimateCostRequest, FluxModel, GenerateImageRequest,
    HtmlToPdfRequest, RemoveBackgroundRequest, ScreenshotWebsiteRequest, SporkClient, SporkError,
    Tool, TranscribeAudioRequest, UrlToJsonRequest, UrlToMarkdownRequest, ViewportPreset,
};

const TINY_PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 8, 0, 0, 0, 8, 8, 2, 0,
    0, 0, 75, 109, 41, 220, 0, 0, 0, 17, 73, 68, 65, 84, 120, 156, 99, 248, 255, 200, 11, 43, 98,
    24, 90, 18, 0, 100, 50, 138, 193, 178, 224, 42, 36, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96,
    130,
];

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
    println!("2. estimate_cost: credits={} usd={}", quote.credits, quote.usd);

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
    println!("6. html_to_pdf_binary: bytes={} job_id={:?}", pdf.data.len(), pdf.job_id);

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

    let shot = client
        .screenshot(
            &ScreenshotWebsiteRequest {
                url: Some("https://example.com".into()),
                viewport_preset: Some(ViewportPreset::Desktop.as_str().into()),
                ..Default::default()
            },
            None,
        )
        .await?;
    assert!(shot.url.is_some());
    println!("8. screenshot: job_id={} bytes={}", shot.job_id, shot.output_bytes);

    let purged = client.delete_job(&shot.job_id).await?;
    assert!(purged.purged);
    println!("9. delete_job: purged={} r2_deleted={}", purged.purged, purged.r2_deleted);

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
    println!("10. remove_background_binary: bytes={} job_id={:?}", cutout.data.len(), cutout.job_id);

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
    println!("11. transcribe_raw (SRT): chars={} job_id={:?}", srt.text.len(), srt.job_id);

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
    println!("12. url_to_json: job_id={} data={}", extracted.job_id, extracted.data);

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
        println!("13. generate_image_binary (FLUX.2): bytes={} job_id={:?}", gen.data.len(), gen.job_id);
    } else {
        println!("13. generate_image_binary (FLUX.2): skipped on tier=free");
    }

    println!("ALL LIVE SMOKE CHECKS PASSED");
    Ok(())
}
