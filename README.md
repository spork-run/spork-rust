# spork-run (Rust)

Official async Rust SDK for the [Spork API](https://spork.run): 8 pay-as-you-go web, document, image, audio, and FLUX.2 generation tools on one prepaid credit balance.

- **Pure-Rust TLS by default**: Uses `reqwest 0.12` with `rustls-ring` (no CMake or system OpenSSL required; optional `native-tls` feature available). Verified MSRV **1.89**.
- **Memory-safe & auditable**: `#![forbid(unsafe_code)]`, typed request/response structs generated from `https://api.spork.run/openapi.json`, zero-copy `bytes::Bytes` retries, redacted `fmt::Debug`.
- **Drop-in HTTP client**: Bring your own `reqwest::Client` via `SporkClient::builder(key).http_client(client)`.
- **Safe retries**: Retries `429` (`Retry-After` up to 30s), `502`/`503`/`504`, and transport/timeout errors with jitter, only on `GET` or calls with an `Idempotency-Key`.
- **Bounded concurrency**: `spork_run::batch` (`tokio::task::JoinSet` abort-on-drop fail-fast) and `spork_run::batch_settled` (partial results preserved).

## Install

```bash
cargo add spork-run
```

## Quickstart

```rust
use spork_run::{ScreenshotWebsiteRequest, SporkClient, ViewportPreset};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Reads SPORK_API_KEY from the environment
    let spork = SporkClient::from_env()?;

    let shot = spork
        .screenshot(
            &ScreenshotWebsiteRequest {
                url: Some("https://stripe.com".into()),
                viewport_preset: Some(ViewportPreset::Desktop.as_str().into()),
                block_banners: Some(true),
                ..Default::default()
            },
            None,
        )
        .await?;

    println!("{:?} ({} credits)", shot.url, shot.credits_used);
    Ok(())
}
```

## File Uploads, Webhooks & Error Helpers

- **Multipart uploads**: `remove_background_file`, `remove_background_file_binary`, `image_transform_file`, `image_transform_file_binary`, `transcribe_file`, `transcribe_file_raw`.
- **Raw captions**: `transcribe_raw` and `transcribe_file_raw` return `RawTextResult`.
- **Webhooks**: `parse_webhook_event(raw_body, header, secret, tolerance)` verifies HMAC-SHA256 using `hmac::Mac::verify_slice` and returns a typed `WebhookEvent`.
- **Queue-worker helpers** on `SporkError`: `is_retryable()`, `is_rate_limited()`, `is_insufficient_credits()`, `code()`, `request_id()`, `retry_after()`, and `raw_body()`.

## Live Smoke Test

```bash
SPORK_API_KEY=spork_live_... cargo run --example smoke
```

## Security & Supply Chain

- **`#![forbid(unsafe_code)]`**: Standard Rust ecosystem crates only (`reqwest`, `serde`, `serde_json`, `tokio`, `hmac`, `sha2`, `uuid`, `bytes`), no build scripts, and no telemetry.
- **Safe defaults**: Refuses automatic `3xx` redirects so `Authorization` headers never leak cross-origin; `SporkClient` `Debug` output redacts API keys.
- **Verified releases**: Published from public GitHub Actions via crates.io OIDC Trusted Publishing. See [SECURITY.md](https://github.com/spork-run/.github/blob/main/SECURITY.md).

## Links

- Docs & Quickstart: https://spork.run/docs/quickstart
- Pricing: https://spork.run/pricing
- OpenAPI 3.1 Spec: https://api.spork.run/openapi.json
- MCP Server for AI Agents: https://spork.run/mcp
- License: MIT
