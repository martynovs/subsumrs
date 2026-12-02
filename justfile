set shell := ["bash", "-euo", "pipefail", "-c"]

crap_threshold := shell("awk -F ' *= *' '$1 == \"threshold\" { print $2 }' .cargo-crap.toml")

# Run the same checks as CI with the tools pinned in mise.toml.
ci: check test msrv gate

check: fmt clippy

fmt: _tmp
    cargo fmt --all --check 2>&1 | tee ./tmp/fmt.log

clippy: _tmp
    cargo clippy --locked --all-targets --all-features -- -D warnings 2>&1 | tee ./tmp/clippy.log

test: _tmp
    cargo test --locked --all-features 2>&1 | tee ./tmp/test.log

msrv: _tmp
    #!/usr/bin/env bash
    set -euo pipefail
    msrv=$(cargo metadata --locked --no-deps --format-version 1 | jq -er '
        .packages[] | select(.name == "subsum") | .rust_version
        | if test("^[0-9]+\\.[0-9]+$") then . + ".0" else . end')
    if ! rustup run "$msrv" rustc --version >/dev/null 2>&1; then
        rustup toolchain install "$msrv" --profile minimal 2>&1 | tee ./tmp/msrv-install.log
    fi
    rustup run "$msrv" cargo check --locked --lib 2>&1 | tee ./tmp/msrv.log

# Collect once for both quality gates.
gate: _collect-coverage _crap-ci _coverage
crap-ci: _collect-coverage _crap-ci
coverage: _collect-coverage _coverage

crap: _collect-coverage
    cargo crap --lcov ./tmp/lcov.info --exclude 'tmp/**' 2>&1 | tee ./tmp/crap.log

# Snapshot over-threshold functions only. Review any baseline diff before committing it.
crap-baseline: _collect-coverage
    #!/usr/bin/env bash
    set -euo pipefail
    cargo crap --lcov ./tmp/lcov.info --exclude 'tmp/**' --format json --output ./tmp/crap-full.json 2>&1 | tee ./tmp/crap-baseline.log
    jq --argjson threshold "{{ crap_threshold }}" --arg prefix "$PWD/" \
        '.entries |= (map(select(.crap > $threshold)) | map(.file |= ltrimstr($prefix)))' \
        ./tmp/crap-full.json > ./tmp/crap-baseline.json
    mv ./tmp/crap-baseline.json .cargo-crap.json

# Flag Rust files over 30 KiB as candidates for splitting.
large-files:
    find src tests -type f -name '*.rs' -size +30k -exec wc -lc {} +

[private]
_crap-ci:
    #!/usr/bin/env bash
    set -euo pipefail
    cargo crap --lcov ./tmp/lcov.info --exclude 'tmp/**' --baseline .cargo-crap.json --format json --output ./tmp/crap-delta.json 2>&1 | tee ./tmp/crap-ci.log
    jq -e --argjson threshold "{{ crap_threshold }}" '
        [.entries[] | select(.status == "regressed" or (.status == "new" and .crap > $threshold))]
        | if length == 0 then "CRAP gate passed" else .[] | halt_error(1) end
    ' ./tmp/crap-delta.json

[private]
_coverage:
    #!/usr/bin/env bash
    set -euo pipefail
    cargo crap --lcov ./tmp/lcov.info --exclude 'tmp/**' --format json --output ./tmp/crap-full.json 2>&1 | tee ./tmp/coverage-report.log
    jq -e '
        if (.entries | length) == 0 then error("No source functions in the coverage report") else
            [.entries[] | select(.coverage < 90) | {function, file, line, coverage}]
            | if length == 0 then "Coverage gate passed (every function ≥90%)" else .[] | halt_error(1) end
        end
    ' ./tmp/crap-full.json

[private]
_collect-coverage: _tmp
    #!/usr/bin/env bash
    set -euo pipefail
    # Only profile this run; keep coverage build artifacts under tmp.
    export CARGO_LLVM_COV_TARGET_DIR="$PWD/tmp/llvm-cov-target"
    cargo llvm-cov --locked --all-features --lcov --output-path ./tmp/lcov.info 2>&1 | tee ./tmp/llvm-cov.log

[private]
_tmp:
    @mkdir -p tmp
