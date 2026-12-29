#!/usr/bin/env bash
# Cargo runner (rust/.cargo/config.toml). Test binaries (target/*/deps/ and
# rustdoc's doctests) run without TMUX or TMUX_PANE and with their own
# TMUX_TMPDIR, so a plain `tmux` call reaches a private, empty server, never
# the user's. A private server a test started is killed afterwards. Only a
# `cargo run` binary, target/<profile>/<name>, runs unchanged.
set -euo pipefail
case "$1" in
*/target/*/deps/*) ;;
*/target/debug/* | */target/release/*) exec "$@" ;;
esac
unset TMUX TMUX_PANE
dir=$(mktemp -d /tmp/ta-test-tmux.XXXXXX)
cleanup() {
  # Every server under $dir: the default one and any -L <name> a test started.
  local sock
  for sock in "$dir"/tmux-*/*; do
    [ -S "$sock" ] || continue
    tmux -S "$sock" kill-server >/dev/null 2>&1 || true
  done
  rm -rf "$dir"
}
trap cleanup EXIT
TMUX_TMPDIR=$dir TMUX_AGENTS_TEST_TMUX=$dir "$@"
