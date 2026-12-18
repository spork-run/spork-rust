# spork-run (Rust)

Async Rust SDK for the [Spork API](https://spork.run).

- Typed request/response structs and enums generated from `https://api.spork.run/openapi.json`.
- Custom `reqwest::Client` via `SporkClient::builder(key).http_client(client)`.
- Refuses automatic 3xx redirects by default.
- Safe `429` (`Retry-After`) and `502`/`503` retries on `GET` or idempotent tool calls.
- Bounded-concurrency `spork_run::batch` helper and constant-time `verify_webhook_signature`.

## Install

```bash
cargo add spork-run
```

## Quickstart

```rust
use spork_run::{ScreenshotWebsiteRequest, SporkClient, ViewportPreset};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let spork = SporkClient::builder(std::env::var("SPORK_API_KEY")?)
        .auto_idempotency_key(true)
        .build()?;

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

## File Uploads, Raw Captions & Error Helpers

- `SporkClient::from_env()` (or `SporkClient::builder("")`) reads `SPORK_API_KEY` from the environment.
- Multipart uploads: `remove_background_file`, `remove_background_file_binary`, `image_transform_file`, `image_transform_file_binary`, `transcribe_file`, `transcribe_file_raw`.
- Raw SRT/VTT/text captions: `transcribe_raw` and `transcribe_file_raw` return `RawTextResult`.
- Queue-worker helpers on `SporkError`: `is_retryable()`, `is_rate_limited()`, `is_insufficient_credits()`.

## Live Smoke Test

```bash
SPORK_API_KEY=spork_live_... cargo run --example smoke
```

## Links

- Docs: https://spork.run/docs/quickstart
- OpenAPI 3.1: https://api.spork.run/openapi.json
- License: MIT
