#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../rust"
# Tests never reach the user's tmux server; see ci/rust-test-runner.sh.
unset TMUX TMUX_PANE
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
