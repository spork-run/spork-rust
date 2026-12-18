use spork_run::{
    AspectRatio, EstimateCostRequest, FluxModel, HtmlToPdfRequest, ScreenshotWebsiteRequest,
    SporkClient, Tool, UrlToMarkdownRequest, ViewportPreset,
};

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
    let client = builder.build()?;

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

    let md = client
        .url_to_markdown(
            &UrlToMarkdownRequest {
                url: "https://example.com".into(),
                only_main_content: Some(true),
                ..Default::default()
            },
            None,
        )
        .await?;
    assert!(md.markdown.to_lowercase().contains("example domain"));
    println!("3. url_to_markdown: job_id={} chars={}", md.job_id, md.markdown.len());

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
    println!("4. html_to_pdf_binary: bytes={} job_id={:?}", pdf.data.len(), pdf.job_id);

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
    println!("5. screenshot: job_id={} bytes={}", shot.job_id, shot.output_bytes);

    let purged = client.delete_job(&shot.job_id).await?;
    assert!(purged.purged);
    println!("6. delete_job: purged={} r2_deleted={}", purged.purged, purged.r2_deleted);

    println!("ALL LIVE SMOKE CHECKS PASSED");
    Ok(())
}
