#!/usr/bin/env bash
# Durable queue regression tests; all tmux operations use an isolated server.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
B="$here/bin"
sock="tmux-agents-ask-test-$$"
state_dir="$(mktemp -d "${TMPDIR:-/tmp}/tmux-ask-test.XXXXXX")"
export XDG_STATE_HOME="$state_dir" TMUX_ASK_ENTER_DELAY=0 TMUX_ASK_QUEUE_SECS=1 TMUX_ASK_COPY_IDLE_SECS=0
locks="/tmp/tmux-agents-$(id -u)/queue/$sock"
legacy="/tmp/tmux-agents-$(id -u)/queue/100-$$-99.undelivered"
. "$here/tests/helpers/cleanup.sh"
cleanup() {
  cleanup_test_server || return
  rm -rf "$state_dir"
  rm -f "$legacy"
}
trap cleanup EXIT
tmux -L "$sock" -f /dev/null new-session -d -x 150 -y 40 cat
tmux -L "$sock" has-session || { echo 'ABORT: no test server'; exit 1; }
S="$(tmux -L "$sock" display -p '#{socket_path}')"
case "$S" in ''|*/default) echo 'ABORT: unsafe socket'; exit 1 ;; esac
export TMUX="$S,1,0"
tmux set-option -g default-shell /bin/sh
tmux new-window -d cat
tmux set -p -t %0 @agent sender
tmux set -p -t %1 @agent receiver
tmux set -p -t %0 @peers %1
tmux set -p -t %1 @peers %0
. "$here/tests/helpers/fixtures.sh"
ensure_agent_ids "$state_dir/empty-queue"
receiver_id="$(pane_agent_id %1)"
(tmux() { echo 'missing pane' >&2; return 1; }; agent_get %1 @agent_id || true) 2>"$state_dir/identity-error"
[ ! -s "$state_dir/identity-error" ] || exit 1
agent_set %1 @state idle @tracked 1
[ "$(agent_get %1 @state @tracked pane_in_mode)" = $'idle\t1\t0' ] || exit 1
box="$(mailbox_root)/$receiver_id"
Q="$box/new"
count=0
check() { if "$@"; then count=$((count + 1)); echo "ok $count: $*"; else echo "FAIL: $*"; exit 1; fi; }
wait_for() { local n; for n in $(seq 1 60); do "$@" && return 0; sleep .1; done; return 1; }
# The remaining message must also have aged past the threshold before the
# partial-delivery assertion. On fast CI, the two enqueues can straddle an
# epoch second: marking the first does not imply the second is old enough.
queued_aged() {
  local now f stamp seen=0
  now="$(date +%s)"
  for f in "$Q"/*.msg; do
    [ -f "$f" ] || continue
    stamp="${f##*/}"; stamp="${stamp%%-*}"
    [ "$((now-stamp))" -ge "$TMUX_ASK_QUEUE_SECS" ] || return 1
    seen=1
  done
  [ "$seen" = 1 ]
}
chip_on() { [ "$(tmux show -gv status)" = 2 ]; }
marked() { [ -n "$(tmux show -pqv -t %1 @msg_waiting_since)" ]; }
# The delivery command can leave a child holding this advisory lock after its parent exits.
pane_lock_free() {
  perl -MFcntl=:flock -e '
    open(my $lock, ">>", $ARGV[0]) or die "$ARGV[0]: $!";
    exit(flock($lock, LOCK_EX | LOCK_NB) ? 0 : 1);
  ' "$locks/.pane-1.lock"
}
queued_message() {
  local source="$1" body="$2" message_id="$3"
  if [ -f "$source" ] && grep -qxF "$body" "$source" &&
      grep -qF "$message_id" "$source" &&
      grep -qxF "message_id=$message_id" "${source%.msg}.meta"; then return 0; fi
  echo "queue mismatch: expected $source body=$body message_id=$message_id" >&2
  find "$Q" -type f \( -name '*.msg' -o -name '*.sending' -o -name '*.meta' \) -print -exec cat {} \; >&2
  return 1
}
cleared() { [ -z "$(tmux show -pqv -t %1 @msg_waiting_since)" ]; }
no_queued() { [ -z "$(find "$Q" -name '*.msg' -o -name '*.sending')" ]; }
not_captured() { ! captured "$@"; }
captured() { tmux capture-pane -p -S - -t "$1" | grep -q "$2"; }
# Suppress only automatic loop startup so tests can own/stop worker PIDs.
mkdir "$state_dir/manual-bin"
real_tmux="$(command -v tmux)"
cat > "$state_dir/manual-bin/tmux" <<WRAP
#!/usr/bin/env bash
if [ "\$1" = run-shell ]; then case "\${3:-}" in *--deliver*) exit "\${TMUX_ASK_TEST_FAIL_RUN:-0}" ;; esac; fi
exec '$real_tmux' "\$@"
WRAP
chmod +x "$state_dir/manual-bin/tmux"
ask() { PATH="$state_dir/manual-bin:$PATH" "$B/tmux-ask" --from sender receiver "$1" </dev/null; }
mkdir -p "$locks" "$(mailbox_root)"
# Block one recipient's mailbox directory. Other imports and fresh sends
# must still work even when the alphabetically first import fails.
bad_id=a000000000099
: > "$(mailbox_root)/$bad_id"
printf 'blocked-import\n' > "$locks/001-123456-9.msg"
printf 'to_id=%s\nto_pane=%%9\nkind=notice\n' "$bad_id" > "$locks/001-123456-9.meta"
check test "$(ask despite-bad-import 2>"$state_dir/import-error")" = 'sent request to receiver (%1)'
check captured %1 despite-bad-import
check grep -q 'cannot import' "$state_dir/import-error"
check grep -qx blocked-import "$locks/001-123456-9.msg"
printf 'migrated-body\n' > "$locks/100-123456-1.sending"
printf 'to_id=%s\nto_pane=%%1\nkind=notice\n' "$receiver_id" > "$locks/100-123456-1.meta"
PATH="$state_dir/manual-bin:$PATH" "$B/tmux-ask" --pending > "$state_dir/migration"
check test ! -e "$locks/100-123456-1.sending"
rm "$locks/001-123456-9.msg" "$locks/001-123456-9.meta" "$(mailbox_root)/$bad_id"
check grep -qx migrated-body "$Q/100-123456-1.msg"
"$B/tmux-ask" --kick %1
check captured %1 migrated-body
check grep -qx migrated-body "$box/cur/100-123456-1.msg"
check test ! -e "$Q/100-123456-1.msg"
printf 'old-worker-body\n' > "$locks/101-123456-1.msg"
printf 'to_id=%s\nto_pane=%%1\nkind=notice\n' "$receiver_id" > "$locks/101-123456-1.meta"
PATH="$state_dir/manual-bin:$PATH" "$B/tmux-ask" --deliver %1 "$locks/101-123456-1.msg"
check captured %1 old-worker-body
check grep -qx old-worker-body "$box/cur/101-123456-1.msg"
printf 'old-attempt-body\n' > "$locks/102-123456-1.msg"
printf 'to_id=%s\nto_pane=%%1\nkind=notice\n' "$receiver_id" > "$locks/102-123456-1.meta"
PATH="$state_dir/manual-bin:$PATH" with_lock "$locks/.pane-1.lock" "$B/tmux-ask" --attempt %1 "$locks/102-123456-1.msg"
check grep -qx old-attempt-body "$Q/102-123456-1.msg"
"$B/tmux-ask" --kick %1
check captured %1 old-attempt-body
printf '[reply from old to receiver via tmux-ask]\nunknown\n' > "$locks/103-123456-1.undelivered"
"$B/tmux-ask" --retry > "$state_dir/unknown-retry"
check grep -Fq "unplaced: $locks/103-123456-1.undelivered" "$state_dir/unknown-retry"
check test -f "$locks/103-123456-1.undelivered"
rm "$locks/103-123456-1.undelivered"
# The mode-change hook runs in the server environment. Suppress polling
# and invoke the hook command through run-shell with a different state home.
tmux copy-mode -t %1
ask server-env-kick
tmux send-keys -t %1 -X cancel
tmux run-shell -t %1 "XDG_STATE_HOME='$state_dir/server' '$B/tmux-ask' --kick %1"
check captured %1 server-env-kick
check grep -qx server-env-kick "$box"/cur/*.msg
check test ! -d "$state_dir/server/tmux-agents"
tmux copy-mode -t %1
check test "$(ask durable-one)" = 'queued request to receiver (%1): the user is typing or scrolling there; it will be delivered once they stop'
ask durable-two
# Simulate two senders straddling PID rollover within one epoch second.
# The partial-delivery fault must target the second queue entry, not the
# second enqueue: tmux-ask deliberately orders by epoch-pid-pane filenames.
stamp="$(date +%s)"
for source in "$Q"/*.msg; do
  if grep -qxF durable-one "$source"; then pid=999999; else pid=000001; fi
  target="$Q/$stamp-$pid-1.msg"
  mv "${source%.msg}.meta" "${target%.msg}.meta"
  mv "$source" "$target"
done
first="$(find "$Q" -name '*.msg' | sort | head -n 1)"
second="$(find "$Q" -name '*.msg' | sort | tail -n 1)"
# Queue order is filename order, including when PIDs wrap in the same second.
blocked_body="$(sed -n '2p' "$second")"
blocked_id="$(sed -n 's/^message_id=//p' "${second%.msg}.meta")"
"$B/tmux-ask" --deliver %1 "$first" </dev/null &
worker=$!
check wait_for marked
check wait_for chip_on
kill "$worker"
wait "$worker" || true
check wait_for pane_lock_free
check test "$(find "$Q" -name '*.msg' | wc -l | tr -d ' ')" = 2
check test "$(find "$Q" -name '*.undelivered' | wc -l | tr -d ' ')" = 0
"$B/tmux-ask" --pending > "$state_dir/pending" </dev/null
check grep -q 'sender.*receiver.*msg' "$state_dir/pending"
check wait_for queued_aged
tmux send-keys -t %1 -X cancel
# Fail the second paste: the first delivery must leave the waiting marker.
mkdir "$state_dir/fail-bin"
real_tmux="$(command -v tmux)"
cat > "$state_dir/fail-bin/tmux" <<WRAP
#!/usr/bin/env bash
if [ "\$1" = paste-buffer ]; then
  grep -qx durable-two '$Q'/*.sending && touch '$state_dir/published'
  body="\$('$real_tmux' show-buffer -b "\$5")"
  case "\$body" in *'$blocked_id'*) exit 1 ;; esac
fi
exec '$real_tmux' "\$@"
WRAP
chmod +x "$state_dir/fail-bin/tmux"
PATH="$state_dir/fail-bin:$PATH" "$B/tmux-ask" --kick %1 </dev/null
check marked
check test -f "$state_dir/published"
check test ! -e "$first"
check test ! -e "${first%.msg}.meta"
check queued_message "$second" "$blocked_body" "$blocked_id"
check test "$(find "$Q" -name '*.sending' | wc -l | tr -d ' ')" = 0
"$B/tmux-ask" --kick %1 </dev/null &
"$B/tmux-ask" --kick %1 </dev/null &
wait
check wait_for no_queued
check cleared
check captured %1 durable-one
check captured %1 durable-two
check test "$(ask immediate-body)" = 'sent request to receiver (%1)'
check grep -qx immediate-body "$box"/cur/*.msg
# A dead receiver bounces, and a session id promises automatic reopen delivery.
tmux copy-mode -t %1
ask lost-but-kept
mkdir -p "$state_dir/tmux-agents/$sock/sessions"
record_set "$receiver_id" name receiver
record_set "$receiver_id" id test-session
tmux kill-pane -t %1
tmux set -p -t %0 @agent renamed-sender
lost="$(find "$Q" -name '*.msg' | head -n 1)"
"$B/tmux-ask" --deliver %1 "$lost" </dev/null
check wait_for captured %0 'notice from tmux-ask to renamed-sender'
check captured %0 'will be delivered if receiver is reopened'
check test "$(find "$Q" -name '*.undelivered' | wc -l | tr -d ' ')" = 1
"$B/tmux-ask" --retry --to receiver </dev/null > "$state_dir/retry"
check grep -q unplaced "$state_dir/retry"
check test "$(find "$Q" -name '*.undelivered' | wc -l | tr -d ' ')" = 1
# Unattributed legacy headers stay visible but cannot prove identity.
printf '[reply from old-sender to receiver via tmux-ask]\nlegacy-body\n' > "$legacy"
"$B/tmux-ask" --pending </dev/null > "$state_dir/pending"
check grep -q '100.*old-sender.*receiver.*undelivered' "$state_dir/pending"
tmux new-window -d cat
tmux set -p -t %2 @agent receiver
ensure_agent_id %2 >/dev/null
"$B/tmux-ask" --retry --to receiver </dev/null > "$state_dir/retry"
check not_captured %2 lost-but-kept
check not_captured %2 legacy-body
check test -f "$legacy"
check test "$(find "$Q" -name '*.undelivered' | wc -l | tr -d ' ')" = 1
# Restoring the original ID, with a different label, makes redelivery safe.
tmux set -p -t %2 @agent restored-receiver
tmux set -p -t %2 @agent_id "$receiver_id"
"$B/tmux-ask" --retry --to restored-receiver </dev/null > "$state_dir/retry"
check captured %2 lost-but-kept
check test -f "$legacy"
rm -f "$legacy"
tmux set -p -t %2 @agent receiver
check test "$(find "$Q" -name '*.undelivered' | wc -l | tr -d ' ')" = 0
tmux set -p -t %0 @agent sender
# A killed lock owner leaves .sending recoverable, without stealing an
# active owner's file. Advisory locks keep their diagnostic PID file.
tmux set -p -t %0 @peers %2
tmux copy-mode -t %2
ask interrupted-body
tmux send-keys -t %2 -X cancel
TMUX_ASK_ENTER_DELAY=2 "$B/tmux-ask" --kick %2 </dev/null &
kicker=$!
has_sending() { [ -n "$(find "$Q" -name '*-2.sending')" ]; }
check wait_for has_sending
"$B/tmux-ask" --kick %2 </dev/null
check has_sending
owner="$(cat "$locks/.pane-2.lock")"
case "$owner" in ''|*[!0-9]*) echo 'FAIL: no lock owner PID'; exit 1 ;; esac
kill -KILL "$owner"
wait "$kicker" || true
check has_sending
# The owner's short-lived sleep child also inherited the descriptor.
sleep 2.1
# A stale retry PID file is harmless: the kernel lock is authoritative.
check test -f "$locks/.retry.lock"
"$B/tmux-ask" --retry --to receiver </dev/null
check no_queued
check captured %2 interrupted-body
# A published .msg without any worker can likewise be restarted by retry.
tmux copy-mode -t %2
TMUX_ASK_TEST_FAIL_RUN=1 ask restart-worker-body
tmux send-keys -t %2 -X cancel
"$B/tmux-ask" --retry --to receiver </dev/null
check no_queued
check captured %2 restart-worker-body
# A reentrant attempt already holding SH must not upgrade if cleanup
# removes the migration marker. Bound this regression and kill its group.
marker="$(sessions_dir)/.ids-v1"
mv "$marker" "$marker.saved"
# Expanded by the child shell, Perl, or generated script, not this shell.
# shellcheck disable=SC2016
check agent_identity_lock shared perl -e '
  my $pid = fork(); die "fork: $!" unless defined $pid;
  if (!$pid) { setpgrp(0, 0); exec @ARGV; die "exec: $!"; }
  $SIG{ALRM} = sub { kill 9, -$pid; waitpid($pid, 0); exit 1; };
  alarm 5; waitpid($pid, 0); alarm 0; exit($? >> 8);
' env TMUX_ASK_IDENTITY_LOCKED=1 "$B/tmux-ask" --attempt %2 "$Q/absent.msg"
mv "$marker.saved" "$marker"
# Remove the marker inside an ordinary sender's shared-lock invocation,
# before it launches its synchronous --attempt child. The child must carry
# the flag along with the inherited descriptor, not try migration again.
mkdir "$state_dir/cleanup-bin"
cat > "$state_dir/cleanup-bin/tmux" <<WRAP
#!/usr/bin/env bash
if [ "\${TMUX_ASK_IDENTITY_LOCKED:-}" = 1 ] && [ -f '$marker' ]; then
  mv '$marker' '$marker.saved'
fi
exec '$real_tmux' "\$@"
WRAP
chmod +x "$state_dir/cleanup-bin/tmux"
# Expanded by the child shell, Perl, or generated script, not this shell.
# shellcheck disable=SC2016
check perl -e '
  my $pid = fork(); die "fork: $!" unless defined $pid;
  if (!$pid) { setpgrp(0, 0); exec @ARGV; die "exec: $!"; }
  $SIG{ALRM} = sub { kill 9, -$pid; waitpid($pid, 0); exit 1; };
  alarm 5; waitpid($pid, 0); alarm 0; exit($? >> 8);
' env PATH="$state_dir/cleanup-bin:$PATH" "$B/tmux-ask" --from sender --notice receiver inherited-lock-body
check test -f "$marker.saved"
check captured %2 inherited-lock-body
mv "$marker.saved" "$marker"
# Both endpoints gone: keep the body; client toast branch is captured by a
# wrapper around the real isolated-server tmux, without attaching a real UI.
tmux new-window -d cat
tmux kill-pane -t %0
tmux kill-pane -t %2
f="$Q/$(date +%s)-$$-2.msg"
printf '[request from sender to receiver via tmux-ask]\norphan-body\n' > "$f"
printf 'from_pane=%%0\nfrom_name=sender\nto_pane=%%2\nto_name=receiver\nkind=request\nqueued_at=1\n' > "${f%.msg}.meta"
mkdir "$state_dir/bin"
real_tmux="$(command -v tmux)"
cat > "$state_dir/bin/tmux" <<WRAP
#!/usr/bin/env bash
if [ "\$1" = list-clients ]; then echo fake-client; exit 0; fi
if [ "\$1" = display-message ] && [ "\${2:-}" = -c ]; then printf '%s\\n' "\$*" >> '$state_dir/toasts'; exit 0; fi
exec '$real_tmux' "\$@"
WRAP
chmod +x "$state_dir/bin/tmux"
f="$(find "$Q" -name '*-2.msg' | head -n 1)"
if [ -n "$f" ]; then PATH="$state_dir/bin:$PATH" "$B/tmux-ask" --deliver %2 "$f" </dev/null; fi
check test "$(find "$Q" -name '*.undelivered' | wc -l | tr -d ' ')" = 1
check grep -q 'orphan-body' "$Q"/*.undelivered
check grep -q 'fake-client.*message\|fake-client.*kept' "$state_dir/toasts"
echo "Passed $count durable queue checks"
