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
# Registry packages (those with a source) stay within the approved set.
extra=$(awk '/^name = /{n=$3} /^source = /{gsub(/"/,"",n); print n}' Cargo.lock | grep -vxE 'libc|lexopt' || :)
if [ -n "$extra" ]; then
  echo "ci/rust.sh: unapproved dependencies in Cargo.lock: $extra" >&2
  exit 1
fi
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release
