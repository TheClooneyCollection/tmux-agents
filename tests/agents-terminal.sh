#!/usr/bin/env bash
# Compare synthetic VT streams against a private tmux server.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
socket="agents-terminal-$$"
trap 'tmux -L "$socket" kill-server 2>/dev/null || true' EXIT
tmux -L "$socket" -f /dev/null new-session -d -s control 'exec cat' \; set -g default-shell /bin/sh
PYTHONPATH="$here/bin" python3 "$here/tests/agents_terminal.py" "$socket"
