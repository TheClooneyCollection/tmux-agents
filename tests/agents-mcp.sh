#!/usr/bin/env bash
# Exercise the MCP tools over stdio on a private server with cat as both agents.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
unset TMUX_AGENTS_ID TMUX_AGENTS_MCP_DISPATCH TMUX TMUX_PANE TMUX_AGENTS_NAME TMUX_AGENTS_MCP_PEERS
tmp="$(mktemp -d)"
sock="agents-mcp-$$"
export XDG_STATE_HOME="$tmp" TMUX_SPAWN_BIN="$tmp/bin"
mkdir "$TMUX_SPAWN_BIN"
for agent in claude codex; do
  printf '#!/bin/sh\necho STUB\nexec cat\n' >"$TMUX_SPAWN_BIN/$agent"
  chmod +x "$TMUX_SPAWN_BIN/$agent"
done
# A desktop MCP client may see a different installation on PATH.
printf '#!/bin/sh\nexit 91\n' >"$tmp/tmux-ask"
chmod +x "$tmp/tmux-ask"
export PATH="$tmp:$PATH"
. "$here/tests/helpers/cleanup.sh"
cleanup() { cleanup_test_server || return; rm -rf "$tmp"; }
trap cleanup EXIT
tmux -L "$sock" -f /dev/null new-session -d cat
tmux -L "$sock" has-session
socket="$(tmux -L "$sock" display-message -p '#{socket_path}')"
case "$socket" in ''|*/default) exit 1 ;; esac
export TMUX="$socket,1,0" TMUX_PANE=%0
tmux set -g default-shell /bin/sh
tmux new-window -d cat
tmux set -p -t %0 @agent_id a000000000001
tmux set -p -t %1 @agent_id a000000000002
. "$here/tests/helpers/fixtures.sh"
agent_set %0 @agent main @peers %1
agent_set %1 @agent child @peers %0
export TMUX_ASK_ENTER_DELAY=0 TMUX_ASK_IDLE_SECS=0
python3 "$here/tests/agents_mcp_tools.py" "$tmp/tmux-agents/$sock"
