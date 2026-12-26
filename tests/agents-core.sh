#!/usr/bin/env bash
# Exercise the importable Python core and the Bash API on a private server.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
tmp="$(mktemp -d)"
sock="agents-core-$$"
export XDG_STATE_HOME="$tmp"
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
. "$here/bin/lib.sh"
# With no session candidates, even an existing registry needs no sweep.
mkdir -p "$(sessions_dir)" "$tmp/tmux-agents/$sock/registry"
(
  mkdir "$tmp/bin"
  printf '#!/bin/sh\ntouch "%s/unexpected"\nexit 1\n' "$tmp" > "$tmp/bin/tmux"
  chmod +x "$tmp/bin/tmux"
  PATH="$tmp/bin:$PATH" agent_sweep_closed
  [ ! -e "$tmp/unexpected" ]
)
agent_set %0 @agent main @peers %1
agent_set %1 @agent child @peers %0 @parent %0 @state working @tracked 1 @member 1
agent_set %0 @agent renamed
agent_unset %1 @member
[ "$(agent_get %1 @parent @peers @member @state)" = $'%0\t%0\t\tworking' ]
[ "$(tmux display -p -t %0 '#{@agent}')" = renamed ]
PYTHONPATH="$here/bin" python3 "$here/tests/agents_core.py" "$tmp/tmux-agents/$sock"
# A legacy source stem can differ from the pane whose lock we hold.
new="$(mailbox_root)/a000000000002/new"
printf 'recover me\n' > "$new/old-1.sending"
with_lock "$(message_queue_dir)/.pane-1.lock" "$here/bin/tmux-ask" --attempt %1 "$new/migrated-9.msg"
grep -qx 'recover me' "$new/old-1.msg"
tmux kill-pane -t %1
agent_list >/dev/null
[ ! -e "$tmp/tmux-agents/$sock/registry/a000000000002.json" ]
echo 'PASS: registry, lifecycle, mailbox and migration'
