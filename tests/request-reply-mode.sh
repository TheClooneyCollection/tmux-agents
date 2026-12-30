#!/usr/bin/env bash
# Receiver-aware request instructions, with isolated tmux.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
B="$here/bin"
sock="tmux-request-reply-mode-$$"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-request-reply-mode.XXXXXX")"
export XDG_STATE_HOME="$tmp/state" TMUX_AGENTS_CODEX_HOMES="codex-2nd=$tmp/codex-home"
export TMUX_ASK_ENTER_DELAY=0 TMUX_ASK_COPY_IDLE_SECS=0
. "$here/tests/helpers/cleanup.sh"
cleanup() { cleanup_test_server || return; rm -rf "$tmp"; }
trap cleanup EXIT

tmux -L "$sock" -f /dev/null new-session -d -s work -x 160 -y 50 cat
tmux -L "$sock" has-session || { echo 'ABORT: private test server unavailable'; exit 1; }
S="$(tmux -L "$sock" display-message -p '#{socket_path}')"
case "$S" in ''|*/default) echo 'ABORT: unsafe test socket'; exit 1 ;; esac
export TMUX="$S,1,0" TMUX_PANE=%0
tmux set -g default-shell /bin/sh
tmux set -p -t %0 @agent sender
. "$here/tests/helpers/fixtures.sh"
ensure_agent_ids "$tmp/empty-queue"

fail() { echo "FAIL: $*" >&2; exit 1; }
# The help and bare usage paths need no Python installation.
mkdir "$tmp/no-python"
for cmd in bash cat dirname basename od tr; do ln -s "$(command -v "$cmd")" "$tmp/no-python/$cmd"; done
without_python() { PATH="$tmp/no-python" TMUX_AGENTS_SOCK=stub "$B/tmux-ask" "$@"; }
(
  export PATH="$tmp/no-python"
  token="$(new_message_id)"
  [[ "$token" =~ ^m[0-9a-f]{12}$ ]] || fail 'message id without Python'
  notice_body sender hi receiver "$token" >/dev/null
  _message_body request sender hi receiver "$token" "" claude >/dev/null
)
without_python --help >"$tmp/help"
grep -q '^usage: tmux-ask' "$tmp/help" || fail 'missing help'
rc=0
without_python 2>"$tmp/usage" || rc=$?
[ "$rc" = 1 ] || fail 'bare usage exit status'
cmp "$tmp/help" "$tmp/usage" || fail 'bare usage without Python'
rc=0
without_python receiver text 2>"$tmp/error" || rc=$?
[ "$rc" = 1 ] || fail 'missing Python exit status'
if [ "${TMUX_AGENTS_IMPL:-}" = rust ]; then
  # The Rust binary needs no Python: it fails later, on the stub socket.
  if grep -Fq Python "$tmp/error"; then fail 'Rust send asked for Python'; fi
else
  grep -Fxq 'tmux-ask: Python 3.9+ is required (python3 not found on PATH)' "$tmp/error" || fail 'missing Python diagnostic'
fi

count=0
check() {
  label="$1"; shift; count=$((count + 1))
  if "$@"; then echo "ok $count: $label"; else fail "$label"; fi
}
contains() { case "$1" in *"$2"*) return 0 ;; *) return 1 ;; esac; }
kind_for() { request_receiver_kind "$1"; }
targets=(claude codex codex-2nd tool)
kinds=(claude codex codex-2nd external-cli)
p=()
for i in "${!targets[@]}"; do
  p[i]="$(tmux new-window -d -P -F '#{pane_id}' cat)"
  tmux set-option -p -t "${p[$i]}" @agent "${targets[$i]}"
done
ensure_agent_ids "$tmp/empty-queue"
for i in "${!targets[@]}"; do
  aid="$(ensure_agent_id "${p[$i]}")"
  record_set "$aid" kind "${kinds[$i]}"
done

flags=("" "--any")
expected=(claude codex codex unknown)
for i in "${!targets[@]}"; do
  aid="$(pane_agent_id "${p[$i]}")"
  for j in "${!flags[@]}"; do
    mode="${expected[$i]}"
    body="$(request_body sender sample "${targets[$i]}" "${flags[$j]}" "$aid")"
    last_lines="$(printf '%s\n' "$body" | tail -n 2)"
    check "${targets[$i]} resolves as $mode" test "$(kind_for "$aid")" = "$mode"
    command="tmux-ask --from ${targets[$i]}${flags[$j]:+ ${flags[$j]}} --reply sender"
    check "${targets[$i]} reply options ${flags[$j]:-none}" contains "$body" "$command"
    case "$mode" in
      claude)
        expected_last_lines="$(printf 'MSG)\n[end of request from sender to claude]')"
        check 'Claude trailer ends exactly at the heredoc wrapper' test "$last_lines" = "$expected_last_lines"
        check 'Claude gets quoted heredoc reply form' contains "$body" "${command} <<'MSG'"
        check 'Claude trailer includes reply placeholder' contains "$body" '<your reply>'
        if contains "$body" '--message-file'; then fail 'Claude trailer does not switch to message-file'; fi
        ;;
      *)
        check 'quoted positional reply names original requester' contains "$body" "$command \"answer\""
        check 'long reports use summary and inline body' contains "$body" '--reply sender --summary "short summary" -- "full report"'
        check 'reply preserves end marker' contains "$last_lines" "[end of request from sender to ${targets[$i]}]"
        if contains "$body" '--message-file' || contains "$body" "<<'MSG'"; then fail 'positional trailer stays portable'; fi
        ;;
    esac
  done
done

# Reply kind is formatting only; sending a reply requires no prior request.
body="$(reply_body sender 'answer' codex m123456789abc)"
check 'reply carries a delivery token' contains "$body" '[reply from sender to codex via tmux-ask · m123456789abc]'
check 'reply keeps matching end marker' contains "$body" '[end of reply from sender to codex]'
check 'request reply guidance omits retired ID' test "${body#*--request-id}" = "$body"
printf 'ok: receiver-aware reply formatting (%s checks)\n' "$count"
