#!/usr/bin/env bash
# The run entry point's usage. Cargo covers the relay (rust/crates/term, cmd/run.rs).
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
unset TMUX TMUX_PANE TMUX_AGENTS_NAME TMUX_AGENTS_SOCK TMUX_AGENTS_MCP_PEERS
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
export XDG_STATE_HOME="$tmp" PYTHONPATH="$here/bin"
"$here/bin/tmux-agents" run --help | grep -F 'AGENT [ARGS...]'
