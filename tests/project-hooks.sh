#!/usr/bin/env bash
# Project hooks are global, so a user's own global hooks still fire in project sessions.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
. "$root/tests/helpers/environment.sh"
sock="tmux-project-hooks-$$"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-project-hooks.XXXXXX")"
tmp="$(cd "$tmp" && pwd -P)"
. "$root/tests/helpers/cleanup.sh"
# shellcheck disable=SC2329
cleanup() { cleanup_test_server || return; rm -rf "$tmp"; }
trap cleanup EXIT
mkdir -p "$tmp/bin" "$tmp/state"
export HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/config"
mkdir -p "$HOME" "$XDG_CONFIG_HOME"
export XDG_STATE_HOME="$tmp/state"
# Record completion even when the real sync filters out a non-owner.
cp -R "$root/bin/." "$tmp/bin/"
ln -sf "$TMUX_AGENTS_RS" "$tmp/bin/tmux-agents-rs"
mv "$tmp/bin/tmux-agents-project-sync" "$tmp/bin/project-sync-real"
cat > "$tmp/bin/tmux-agents-project-sync" <<'WRAPPER'
#!/bin/sh
"${0%/*}/project-sync-real" "$@" || exit 1
printf '%s\n' "$2" >> "$SYNC_LOG.done"
WRAPPER
chmod +x "$tmp/bin/tmux-agents-project-sync"
cat > "$tmp/bin/tmux-agents-project-config" <<'STUB'
#!/bin/sh
printf '%s\n' "$4" >> "$SYNC_LOG"
STUB
chmod +x "$tmp/bin/tmux-agents-project-config"
# The Rust binary runs these stubs through its test hook.
export TMUX_AGENTS_STUB_DIR="$tmp/bin"
export SYNC_LOG="$tmp/sync.log" USER_LOG="$tmp/user.log"
: > "$SYNC_LOG.done"; : > "$SYNC_LOG"; : > "$USER_LOG"
# Explicit names prevent a later automatic window-renamed in the owner session.
tmux -L "$sock" -f /dev/null new-session -d -s main -n first cat
tmux -L "$sock" new-session -d -s other -n first cat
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
. "$root/tests/helpers/fixtures.sh"
TMUX_MAIN_SEQUENCE_SESSION=main "$TMUX_AGENTS_RS" fixture project-hooks "$owner" "$tmp/read" "$tmp/write"
wait_for() { local i; for i in $(seq 100); do [ "$(wc -l < "$1")" -ge "$2" ] && return 0; sleep 0.1; done; return 1; }
sync_failure() {
  {
    echo "owner=$owner other=$other"
    echo "SYNC_LOG:"
    cat "$SYNC_LOG"
    echo "completed hook session ids:"
    cat "$SYNC_LOG.done"
  } >&2
  exit 1
}
# window-linked, after-new-window and session-window-changed each run in
# the background. Wait for all three before checking or resetting the log.
wait_for_hooks() {
  wait_for "$SYNC_LOG.done" 3 || sync_failure
  [ "$(grep -Fxc "$1" "$SYNC_LOG.done")" -eq 3 ] || sync_failure
}
# Legacy session array is gone, so the global user hook is consulted again.
if tmux show-hooks -t main | grep -q 'session-window-changed'; then exit 1; fi
tmux show-hooks -g | grep -q 'session-window-changed\[719\]'
tmux show-hooks -g | grep -q 'session-window-changed\[46\]'
tmux new-window -d -n second -t main
tmux select-window -t main:0; tmux select-window -t main:1
wait_for "$USER_LOG" 1 || { tmux show-hooks -g | grep -v "^after\|^alert\|^client-[a-z]*-\(in\|out\)" >&2; tmux list-windows -t main >&2; sync_failure; }
echo 'PASS user global hook still fires in a project session'
wait_for_hooks "$owner"
grep -Fqx "$owner" "$SYNC_LOG" || sync_failure
echo 'PASS sync runs for the owner session'
: > "$SYNC_LOG.done"; : > "$SYNC_LOG"; : > "$USER_LOG"
tmux new-window -d -n second -t other
tmux select-window -t other:0; tmux select-window -t other:1
wait_for "$USER_LOG" 1 || { tmux show-hooks -g | grep -v "^after\|^alert\|^client-[a-z]*-\(in\|out\)" >&2; tmux list-windows -t other >&2; sync_failure; }
wait_for_hooks "$other"
[ ! -s "$SYNC_LOG" ] || sync_failure
echo 'PASS sync does not run for an unrelated session'
