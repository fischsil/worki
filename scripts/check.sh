#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

cargo fmt --all --check
pnpm typecheck
pnpm lint
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
