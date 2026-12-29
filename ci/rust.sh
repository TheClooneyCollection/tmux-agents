#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../rust"
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
