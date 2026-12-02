# subsum

[![CI](https://github.com/martynovs/subsumrs/actions/workflows/ci.yml/badge.svg)](https://github.com/martynovs/subsumrs/actions/workflows/ci.yml)

**An async Rust SDK for Sumsub identity verification, transaction monitoring, and Travel Rule.**

Use a single cloneable [`SumsubClient`] to create verification applicants, issue SDK tokens, and submit transactions. The client handles [Sumsub app-token signing](https://docs.sumsub.com/reference/authentication) and uses distinct types for Sumsub IDs, external IDs, credentials, and transaction timestamps.

## Install

```sh
cargo add subsum --git https://github.com/martynovs/subsumrs
```

The crate is not published to crates.io. You’ll need GitHub access to the repository.
The minimum supported Rust version is 1.91.

## Quick start

Supply a Sumsub app token and its secret key. Use a verification level from your Sumsub dashboard.

```rust
use subsum::{
    AppToken, CreateAccessToken, CreateApplicant, ExternalUserId, LevelName,
    SdkToken, SecretKey, SumsubClient,
};

async fn start_verification() -> Result<SdkToken, Box<dyn std::error::Error>> {
    let client = SumsubClient::builder()
        .credential(
            AppToken::new(std::env::var("SUMSUB_APP_TOKEN")?),
            SecretKey::new(std::env::var("SUMSUB_SECRET_KEY")?),
        )
        .build()?;

    let user = ExternalUserId::new("customer-123");
    let level = LevelName::new("basic-kyc-level");
    let applicant = client
        .applicants()
        .create(&level, &CreateApplicant::new(&user))
        .await?;
    let status = client.applicants().status(&applicant.id).await?;
    println!("Review status: {}", status.review_status.as_str());

    let sdk = client
        .access_tokens()
        .create(&CreateAccessToken::new(&user, &level))
        .await?;
    Ok(sdk.token) // Deliver to the frontend SDK; do not log it.
}
```

[`SumsubClient`]: https://github.com/martynovs/subsumrs/blob/main/src/client.rs

## API coverage

The SDK covers the **App Token Auth** and **Transaction Monitoring and Travel Rule** Postman collections (30 distinct HTTP operations), not the entire Sumsub API.

| Client group | What it does |
| --- | --- |
| `applicants()` | Create individual (KYC) or company (KYB) applicants, fetch records and review status, and update fixed info. |
| `access_tokens()` | Issue access tokens for the Sumsub frontend SDK. |
| `transactions()` | Submit finance, KYC, platform event, or Travel Rule transactions; bulk-import NDJSON; look up, review, and rescore transactions; manage notes, tags, properties, and payment methods. |
| `travel_rule()` | Initialize the Travel Rule SDK, set chain transaction IDs and ownership, import or update wallet addresses, and list VASPs. |

Transaction Monitoring and Travel Rule share the same submission methods; choose the payload with `TransactionKind`. `TransactionDate` validates the timestamp and UTC offset before sending it:

```rust
use subsum::{InvalidTransactionDate, TransactionDate};

fn example_date() -> Result<TransactionDate, InvalidTransactionDate> {
    "2025-04-04 13:50:00+0100".parse()
}
```

Where there is no modeled response schema, methods return JSON values. Mutation methods that accept empty success responses return `None` when there is no body. `transactions().tags()` returns an empty list when no tags are assigned.

Travel Rule SDK sessions return typed credentials; do not log the token or session link. For exact decimal amounts, parse a decimal string as a `serde_json::Number` instead of converting through a float. When importing wallet addresses, register only deposit addresses your VASP controls.

## Authentication and errors

- The library takes credentials from the caller. It signs each request with HMAC-SHA256 over the Unix timestamp, method, encoded path and query, and exact body bytes. Keep your system clock synchronized.
- Requests default to `https://api.sumsub.com` and time out after 30 seconds. Redirects and retries are disabled. Override the origin only with a trusted endpoint.
- `ApiError::Http` exposes the HTTP status and Sumsub correlation ID when available, without retaining the error body.

## Development

Install [mise](https://mise.jdx.dev/) and add its [shims](https://mise.jdx.dev/dev-tools/shims.html) to your shell’s `PATH`. For fish, add this to `~/.config/fish/config.fish` if shims aren’t already enabled:

```fish
mise activate fish --shims | source
```

Open a new shell in the repository and run:

```sh
mise trust
mise install
just ci
```

Mise provisions the development tools. `rust-toolchain.toml` selects stable Rust with Clippy, rustfmt, and LLVM coverage tools. The MSRV check reads `rust-version` from `Cargo.toml` and provisions that toolchain as needed.

| Recipe | Checks |
| --- | --- |
| `just check` | Formatting and pedantic Clippy with warnings denied. |
| `just test` | Unit, local HTTP mock, and documentation tests. No live credentials required. |
| `just msrv` | Library build on the minimum supported Rust version. |
| `just gate` | ≥90% line coverage per measured function and no CRAP regressions or new scores above 30. |

GitHub Actions also runs `just ci` through the mise shims. Local logs and coverage reports go under `tmp/`.

## License

Licensed under either the [MIT License](LICENSE-MIT) or [Apache License 2.0](LICENSE-APACHE), at your option.
