#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../rust"
# Tests never reach the user's tmux server; see ci/rust-test-runner.sh.
unset TMUX TMUX_PANE
# The rest of the script (build scripts included) gets a fresh short
# TMUX_TMPDIR too: the macOS socket path limit is 104 bytes.
TMUX_TMPDIR=$(mktemp -d /tmp/ta.XXXXXX)
export TMUX_TMPDIR
trap 'rm -rf "$TMUX_TMPDIR"' EXIT
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
