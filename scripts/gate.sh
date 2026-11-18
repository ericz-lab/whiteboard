#!/usr/bin/env bash
# The gate: a change is done when this passes. Adapted from rust-anything's `gate` (formatting,
# clippy with warnings as errors, tests including the recorded golden files, no unsafe, no
# unwrap/expect/panic outside tests) for an app written in Rust from the start.
#
#   scripts/gate.sh          everything; run before every push
#   scripts/gate.sh deploy   what the server runs on deploy: the tests, in the release profile
#                            the build reuses, so the host keeps one set of build artifacts
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"

if [[ "${1:-}" == "deploy" ]]; then
  cargo test --release --locked --workspace --exclude board-web
  exit 0
fi

cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo clippy --locked -p board-web --target wasm32-unknown-unknown -- -D warnings
cargo test --locked --workspace
# The recorded files must be the ones the tests just compared against, not stale copies.
git diff --exit-code -- crates/core/tests/golden
echo "gate: passed"
