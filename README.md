# spork-run (Rust)

Official async Rust SDK for [Spork API](https://spork.run) — 8 pay-as-you-go web, document, image, audio, and FLUX.2 generation tools on one prepaid credit balance.

- **Async-first (`tokio` + `reqwest` with `rustls-tls`)** — zero OpenSSL system dependency.
- **Drop-in `reqwest::Client`** — pass `.http_client(client)` for proxies, middleware, or custom TLS.
- **Safe retries** — retries `429` (respecting `Retry-After`) and `502`/`503` only on `GET` or calls with an `Idempotency-Key`.
- **Concurrency helper** — `spork_run::batch(items, 8, worker)` preserves order under a semaphore cap.
- **Zero-storage binary mode** — stream PDF, PNG, WebP, and AVIF bytes directly with `"store": false`.

## Install

```bash
cargo add spork-run serde_json
```

## Quickstart

```rust
use serde_json::json;
use spork_run::SporkClient;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let spork = SporkClient::builder(std::env::var("SPORK_API_KEY")?)
        .auto_idempotency_key(true)
        .build()?;

    let shot = spork
        .screenshot(
            json!({
                "url": "https://stripe.com",
                "viewport_preset": "desktop",
                "block_banners": true
            }),
            None,
        )
        .await?;

    println!("{} ({} credits)", shot["url"], shot["credits_used"]);
    Ok(())
}
```

## Links

- Docs & API Reference: https://spork.run/docs/quickstart
- OpenAPI 3.1 Spec: https://api.spork.run/openapi.json
- MCP Server: https://spork.run/mcp
- License: MIT
