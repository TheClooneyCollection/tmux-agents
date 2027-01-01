#!/usr/bin/env bash
# A reader that closed early (`CMD | head`, here `CMD | sleep 0`): commands
# end as SIGPIPE would, status 141 and nothing on stderr, never a panic or
# `Broken pipe` with status 1; the long-running mcp server ends with 0.
# Runs on an isolated tmux server with stub agents only.
#
#   tests/broken-pipe.sh
set -u
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
B="$here/bin"
sock="tmux-broken-pipe-$$"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-broken-pipe.XXXXXX")"
export HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/config" XDG_STATE_HOME="$tmp/state" TMUX_ASK_ENTER_DELAY=0
mkdir -p "$HOME" "$XDG_CONFIG_HOME"
. "$here/tests/helpers/cleanup.sh"
# Invoked by the EXIT trap.
# shellcheck disable=SC2329
cleanup() { cleanup_test_server || return; rm -rf "$tmp"; }
trap cleanup EXIT
tmux -L "$sock" -f /dev/null new-session -d -s work -x 160 -y 40 cat
tmux -L "$sock" has-session 2>/dev/null || { echo 'ABORT: no test server'; exit 1; }
S="$(tmux -L "$sock" display -p '#{socket_path}')"
case "$S" in ''|*/default) echo 'ABORT: unsafe socket'; exit 1 ;; esac
export TMUX="$S,1,0"
tmux set-option -g default-shell /bin/sh
tmux new-window -d cat
tmux set -p -t %0 @agent sender
tmux set -p -t %1 @agent receiver
tmux set -p -t %0 @peers %1
tmux set -p -t %1 @peers %0
export TMUX_PANE=%0
tmux send-keys -t %1 "pane text" Enter

fails=0
fail() { echo "FAIL: $*" >&2; fails=$((fails + 1)); }

# `CMD | sleep 0`, with the command held back until the reader has gone so
# the first write always meets a closed pipe.
closed() {
  local code
  # A reader that never reads is the point.
  # shellcheck disable=SC2216
  { sleep 0.2; "$@"; } 2>"$tmp/err" | sleep 0
  code=${PIPESTATUS[0]}
  printf '%s\n' "$code"
}

# The command prints something to an open reader, then ends as SIGPIPE
# would when the reader has closed.
pipe_ok() {
  local name="$1" code
  shift
  "$@" >"$tmp/out" 2>/dev/null
  [ -s "$tmp/out" ] || { fail "$name: prints nothing"; return; }
  code="$(closed "$@")"
  [ "$code" = 141 ] || fail "$name: status $code, want 141"
  [ ! -s "$tmp/err" ] || fail "$name: stderr: $(head -c 300 "$tmp/err")"
}

mission() { "$B/tmux-agents" mission "$@" --from sender; }
mission add 'Pipe mission' >/dev/null || fail 'mission add'
mission task add M1 "First task" >/dev/null || fail 'task add'
"$B/tmux-ask" --from sender --note receiver 'pipe note' >/dev/null 2>&1 || fail 'note send'

pipe_ok 'board' "$B/tmux-agents" board
pipe_ok 'board --json' "$B/tmux-agents" board --json
pipe_ok 'mission list' "$B/tmux-agents" mission list --from sender
pipe_ok 'mission list --tsv' "$B/tmux-agents" mission list --tsv --from sender
pipe_ok 'mission show' "$B/tmux-agents" mission show M1 --from sender
pipe_ok 'mission task list' "$B/tmux-agents" mission task list M1 --from sender
pipe_ok 'status' "$B/tmux-agents" status --from sender
pipe_ok 'connect --list' "$B/tmux-connect" --list --from sender
pipe_ok 'ask --help' "$B/tmux-ask" --help
pipe_ok 'peers' "$B/tmux-peers" --from sender
pipe_ok 'peek' "$B/tmux-peek" --from sender receiver
pipe_ok 'chain-config' "$B/tmux-agents" chain-config main
pipe_ok 'notes' "$B/tmux-notes" --from receiver --keep-unread
pipe_ok 'version' "$B/tmux-agents-rs" --version
pipe_ok 'units' "$B/tmux-agents-rs" --units

# The mcp server answers a client that went away by ending its session.
request='{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}'
printf '%s\n' "$request" | "$B/tmux-agents" mcp >"$tmp/out" 2>/dev/null
[ -s "$tmp/out" ] || fail 'mcp: no reply'
# shellcheck disable=SC2216
{ sleep 0.2; printf '%s\n' "$request"; } | "$B/tmux-agents" mcp 2>"$tmp/err" | sleep 0
code=${PIPESTATUS[1]}
[ "$code" = 0 ] || fail "mcp: status $code, want 0"
[ ! -s "$tmp/err" ] || fail "mcp: stderr: $(head -c 300 "$tmp/err")"

[ "$fails" = 0 ] || exit 1
echo 'broken-pipe: ok'
