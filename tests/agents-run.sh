#!/usr/bin/env bash
# The run entry point's usage. Cargo covers the relay (rust/crates/term, cmd/run.rs).
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
export XDG_STATE_HOME="$tmp"
"$here/bin/tmux-agents" run --help | grep -F 'AGENT [ARGS...]'
