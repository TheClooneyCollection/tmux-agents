#!/usr/bin/env bash
# Project hooks are global, so a user's own global hooks still fire in project sessions.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
sock="tmux-project-hooks-$$"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-project-hooks.XXXXXX")"
tmp="$(cd "$tmp" && pwd -P)"
unset TMUX TMUX_PANE
. "$root/tests/helpers/cleanup.sh"
# shellcheck disable=SC2329
cleanup() { cleanup_test_server || return; rm -rf "$tmp"; }
trap cleanup EXIT
mkdir -p "$tmp/bin" "$tmp/state"
export XDG_STATE_HOME="$tmp/state"
# The real sync script runs; only the config helper it calls is stubbed.
cp -R "$root/bin/." "$tmp/bin/"
cat > "$tmp/bin/tmux-agents-project-config" <<'STUB'
#!/bin/sh
printf '%s\n' "$4" >> "$SYNC_LOG"
STUB
chmod +x "$tmp/bin/tmux-agents-project-config"
export SYNC_LOG="$tmp/sync.log" USER_LOG="$tmp/user.log"
: > "$SYNC_LOG"; : > "$USER_LOG"
tmux -L "$sock" -f /dev/null new-session -d -s main cat
tmux -L "$sock" new-session -d -s other cat
socket="$(tmux -L "$sock" display -p '#{socket_path}')"
case "$socket" in ''|*/default) echo 'unsafe test socket' >&2; exit 1 ;; esac
export TMUX="$socket,1,0"
tmux set -g default-shell /bin/sh
owner="$(tmux display -p -t main '#{session_id}')"
other="$(tmux display -p -t other '#{session_id}')"
# A user's own global hook, plus a legacy session-level project hook to recover from.
tmux set-hook -g 'session-window-changed[719]' "run-shell -b 'echo user >> $USER_LOG'"
tmux set-hook -t main 'session-window-changed[46]' 'run-shell true'
here="$tmp/bin"
. "$root/bin/lib.sh"
. "$root/bin/tmux-agents-projects.sh"
projects_session=main projects_read="$tmp/read" projects_write="$tmp/write"
projects_enable "$owner"
wait_for() { local i; for i in $(seq 100); do [ "$(wc -l < "$1")" -ge "$2" ] && return 0; sleep 0.1; done; return 1; }
# Legacy session array is gone, so the global user hook is consulted again.
if tmux show-hooks -t main | grep -q 'session-window-changed'; then exit 1; fi
tmux show-hooks -g | grep -q 'session-window-changed\[719\]'
tmux show-hooks -g | grep -q 'session-window-changed\[46\]'
tmux new-window -d -t main
tmux select-window -t main:0; tmux select-window -t main:1
wait_for "$USER_LOG" 1 || { tmux show-hooks -g | grep -v "^after\|^alert\|^client-[a-z]*-\(in\|out\)" >&2; tmux list-windows -t main >&2; exit 1; }
echo 'PASS user global hook still fires in a project session'
wait_for "$SYNC_LOG" 1
grep -qx "$owner" "$SYNC_LOG"
echo 'PASS sync runs for the owner session'
: > "$SYNC_LOG"; : > "$USER_LOG"
tmux new-window -d -t other
tmux select-window -t other:0; tmux select-window -t other:1
wait_for "$USER_LOG" 1 || { tmux show-hooks -g | grep -v "^after\|^alert\|^client-[a-z]*-\(in\|out\)" >&2; tmux list-windows -t main >&2; exit 1; }
sleep 0.5
[ ! -s "$SYNC_LOG" ]
echo 'PASS sync does not run for an unrelated session'
