#!/usr/bin/env bash
# Direct wrappers use a private state tree and stub children only.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
unset TMUX TMUX_PANE TMUX_AGENTS_NAME TMUX_AGENTS_SOCK TMUX_AGENTS_MCP_PEERS
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
export XDG_STATE_HOME="$tmp" PYTHONPATH="$here/bin"
"$here/bin/tmux-agents" attach --help | grep -F -- '--input'
python3 "$here/tests/agents_attach.py"
