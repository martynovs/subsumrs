# Working on subsum

## Quality gates

Use the tools pinned in `mise.toml`. Run `just` directly with mise shims on `PATH`. After any non-trivial Rust change, run these steps in order and fix failures before proceeding.

1. **Clippy:** `just clippy`. Require zero warnings. `cargo check` is not a substitute for the pedantic lint suite. Fix correctness warnings; use a narrowly scoped `#[expect(clippy::…, reason = "…")]` for an intentional exception.
2. **CRAP and coverage:** `just gate` instruments the tests once and runs both gates. CRAP is `cyclomatic² × (1 − coverage_fraction)³ + cyclomatic`; the threshold is in `.cargo-crap.toml`. Fix regressions or new over-threshold functions by testing missed branches or simplifying the code. Require ≥90% line coverage for each function measured by `cargo-crap`; mock error responses and test rejected inputs before reshaping code to expose unreachable logic. In the JSON report, `coverage` is a percentage: the failing predicate is `.coverage < 90`, not `.coverage < 0.90`. Refresh `.cargo-crap.json` with `just crap-baseline` only to grandfather explicitly accepted debt, and explain the change in the commit message.
3. **Format last:** `cargo fmt --all`. Use default rustfmt. Keep unrelated formatting drift out of the change.

Run `just ci` for final verification, including doctests and the pinned MSRV build. Setup instructions are in `README.md`; logs and scratch output go under `tmp/`. Preserve the Postman collections when cleaning up.

## API boundaries

- Use distinct wrapper types from `src/types.rs` for domain values. Keep `String` and `&str` at wire or input boundaries; never accept an external user ID where an applicant ID is required.
- Build the encoded URL and serialize the body once, then sign what goes on the wire. Extend signed-request coverage with local HTTP mocks; tests must not use live credentials.
- Keep credentials, SDK tokens, and applicant PII out of logs and errors. Surface the status and correlation ID for HTTP failures.

## Time must be injectable in tests

Use the client's injected wall-clock provider for Unix timestamps in signatures. The production default is `SystemTime::now`; tests can substitute a fixed clock. Route new wall-clock reads through a provider rather than calling the system clock inline.

For elapsed-time logic, use `tokio::time::Instant` rather than `std::time::Instant`; prove time-dependent behavior with a paused Tokio clock and `tokio::time::advance` instead of sleeping.
