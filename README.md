# spork-run (Rust)

[![CI](https://github.com/spork-run/spork-rust/actions/workflows/ci.yml/badge.svg)](https://github.com/spork-run/spork-rust/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/spork-run?color=2557d6)](https://crates.io/crates/spork-run)
[![docs.rs](https://img.shields.io/docsrs/spork-run)](https://docs.rs/spork-run)
[![unsafe](https://img.shields.io/badge/unsafe-forbid-2557d6.svg)](https://spork.run/sdk/rust)
[![Rust 1.89+](https://img.shields.io/badge/rust-1.89%2B%20%C2%B7%20rustls-141413.svg)](https://spork.run/sdk/rust)
[![License: MIT](https://img.shields.io/badge/license-MIT-16a34a.svg)](./LICENSE)

<p>
  <a href="https://spork.run/sdk/rust">
    <img src="https://spork.run/og/sdk-rust.png" alt="Spork Rust SDK (spork-run)" width="720" />
  </a>
</p>

Async Tokio Rust SDK for the [Spork API](https://spork.run): **HTML to PDF**, **website screenshots**, **URL to Markdown**, **structured JSON extraction**, **background removal**, **WebP/AVIF image transforms and upscaling**, **Whisper audio transcription (SRT/VTT)**, and **FLUX.2 image generation** on one prepaid credit balance.

Compiles with `#![forbid(unsafe_code)]` and pure-Rust `rustls-ring` TLS by default (zero OpenSSL or CMake required, clean `musl` / Alpine / `FROM scratch` Docker builds for Axum and Tokio services).

- **Pure-Rust TLS by default**: Uses `reqwest 0.12` with `rustls-ring` (no CMake or system OpenSSL required; optional `native-tls` feature available). Verified MSRV **1.89**.
- **Memory-safe & auditable**: `#![forbid(unsafe_code)]`, typed request/response structs generated from `https://api.spork.run/openapi.json`, zero-copy `bytes::Bytes` retries, redacted `fmt::Debug`.
- **Drop-in HTTP client**: Bring your own `reqwest::Client` via `SporkClient::builder(key).http_client(client)`.
- **Safe retries**: Retries `429` (`Retry-After` up to 30s), `502`/`503`/`504`, and transport/timeout errors with jitter, only on `GET` or calls with an `Idempotency-Key`.
- **Bounded concurrency**: `spork_run::batch` (`tokio::task::JoinSet` abort-on-drop fail-fast) and `spork_run::batch_settled` (partial results preserved).

## Install

```bash
cargo add spork-run
```

Published on [crates.io](https://crates.io/crates/spork-run) · API docs on [docs.rs](https://docs.rs/spork-run) · Full docs at [spork.run/sdk/rust](https://spork.run/sdk/rust)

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
- **Webhooks**: `parse_webhook_event(raw_body, webhook_id, webhook_timestamp, webhook_signature, secret, tolerance, None)` verifies Standard Webhooks (`webhook-id`, `webhook-timestamp`, `webhook-signature`) via `hmac::Mac::verify_slice` and returns a typed `WebhookEvent`.
- **Queue-worker helpers** on `SporkError`: `is_retryable()`, `is_rate_limited()`, `is_insufficient_credits()`, `code()`, `request_id()`, `retry_after()`, and `raw_body()`.

## Live Smoke Test

```bash
SPORK_API_KEY=spork_live_... cargo run --example smoke
```

## All 8 Tools & Helpers

| Capability | Methods | Endpoint | Cost |
| :--- | :--- | :--- | :--- |
| Website screenshots | `screenshot`, `screenshot_binary` | `POST /v1/screenshot` | 1 credit ($0.005) |
| URL & document to Markdown (RAG) | `url_to_markdown` | `POST /v1/markdown` | 1 credit ($0.005) |
| Structured JSON extraction | `url_to_json` | `POST /v1/extract` | 5 credits ($0.025) |
| HTML / URL to PDF invoices | `html_to_pdf`, `html_to_pdf_binary` | `POST /v1/pdf` | 1 credit ($0.005) |
| Background removal (BiRefNet) | `remove_background`, `remove_background_binary`, `remove_background_file`, `remove_background_file_binary` | `POST /v1/bg-remove` | 1 credit ($0.005) |
| Image transform, WebP/AVIF & 2x upscale | `image_transform`, `image_transform_binary`, `image_transform_file`, `image_transform_file_binary` | `POST /v1/image` | 1 credit ($0.005) |
| Audio transcription (Whisper, SRT/VTT) | `transcribe`, `transcribe_raw`, `transcribe_file`, `transcribe_file_raw` | `POST /v1/transcribe` | 1 credit/min ($0.30/hr) |
| FLUX.2 image generation & editing | `generate_image`, `generate_image_binary` | `POST /v1/image-generate` | from 2 credits ($0.01) |

Account, jobs & webhooks (0 credits): `get_balance`, `estimate_cost`, `list_jobs`, `get_job`, `delete_job`, `download_job`, `get_usage`, `get_billing_packs`, `get_webhook_secret`, `rotate_webhook_secret`, `test_webhook`, `list_webhook_deliveries`.

## Security & Supply Chain

- **`#![forbid(unsafe_code)]`**: Standard Rust ecosystem crates only (`reqwest`, `serde`, `serde_json`, `tokio`, `hmac`, `sha2`, `uuid`, `bytes`), no build scripts, and no telemetry.
- **Safe defaults**: Refuses automatic `3xx` redirects so `Authorization` headers never leak cross-origin; `SporkClient` `Debug` output redacts API keys.
- **Verified releases**: Published from public GitHub Actions via crates.io OIDC Trusted Publishing. See [SECURITY.md](https://github.com/spork-run/.github/blob/main/SECURITY.md).

## Links

- Rust SDK Guide: https://spork.run/sdk/rust
- Docs & Quickstart: https://spork.run/docs/quickstart
- Pricing: https://spork.run/pricing
- OpenAPI 3.1 Spec: https://api.spork.run/openapi.json
- MCP Server for AI Agents: https://spork.run/mcp
- License: MIT
