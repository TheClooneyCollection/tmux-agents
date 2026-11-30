#!/usr/bin/env bash
# Subtree dismissal and authorization, using only an isolated tmux server.
set -eu
here="$(cd "$(dirname "$0")/.." && pwd)"
B="$here/bin"
sock="tmux-agents-dismiss-$$"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-agents-dismiss.XXXXXX")"
mkdir -p "$tmp/bin"
for a in claude codex; do
  printf '#!/bin/sh\necho "FAKE %s $*"\nexec cat\n' "$a" >"$tmp/bin/$a"
  chmod +x "$tmp/bin/$a"
done
unset TMUX TMUX_PANE CLAUDECODE TMUX_AGENTS_KIND TMUX_AGENTS_PINNED TMUX_AGENTS_DEPTH
export XDG_STATE_HOME="$tmp/state" TMUX_ASK_ENTER_DELAY=0 TMUX_SPAWN_BIN="$tmp/bin"
tmux -L "$sock" -f /dev/null new-session -d -s work -x 160 -y 40 -c "$tmp" cat
tmux -L "$sock" has-session 2>/dev/null || { echo 'ABORT: test server not up'; exit 1; }
S="$(tmux -L "$sock" display-message -p '#{socket_path}')"
case "$S" in ''|*/default) echo "ABORT: unsafe socket '$S'"; tmux -L "$sock" kill-server; exit 1 ;; esac
export TMUX="$S,1,0"
. "$here/tests/helpers/cleanup.sh"
# Invoked by the EXIT trap.
# shellcheck disable=SC2329
cleanup() { cleanup_test_server || return; rm -rf "$tmp"; }
trap cleanup EXIT
tmux set -g default-shell /bin/sh
tmux set -p -t %0 @agent main
. "$B/lib.sh"
ensure_agent_ids "$tmp/empty-queue"
fail=0
count=0
check() { local label="$1"; shift; count=$((count + 1)); if "$@"; then echo "ok    $label"; else echo "FAIL  $label"; fail=1; fi; }
pane_of() { tmux list-panes -a -F '#{pane_id} #{@agent}' | awk -v n="$1" '$2 == n {print $1}'; }
# Invoked indirectly by test helpers or by commands under test.
# shellcheck disable=SC2329
alive() { tmux list-panes -a -F '#{pane_id}' | grep -qx -- "$1"; }
# Invoked indirectly by test helpers or by commands under test.
# shellcheck disable=SC2329
gone() { ! alive "$1"; }
# Invoked indirectly by test helpers or by commands under test.
# shellcheck disable=SC2329
reject() { if "$B/tmux-dismiss" "$@" >"$tmp/error" 2>&1; then return 1; else return 0; fi; }
spawn() { TMUX_PANE=%0 "$B/tmux-spawn" claude --from main "$@" </dev/null >/dev/null; }
ready() {
  local i
  for ((i=0; i<100; i++)); do
    # Requests/notices may scroll the startup marker off the visible screen.
    if tmux capture-pane -p -S - -t "$1" | grep -q "FAKE claude"; then
      return 0
    fi
    sleep .05
  done
  return 1
}
tree() {
  spawn --exact --name secondary assist
  secondary="$(pane_of secondary)"
  spawn --for secondary --exact --name worker implement
  worker="$(pane_of worker)"
  TMUX_AGENTS_DEPTH=1 "$B/tmux-spawn" claude --from worker --exact --name child assist </dev/null >/dev/null
  child="$(pane_of child)"
  secondary_id="$(tmux show -pqv -t "$secondary" @agent_id)"
  worker_id="$(tmux show -pqv -t "$worker" @agent_id)"
  child_id="$(tmux show -pqv -t "$child" @agent_id)"
  if ! ready "$secondary" || ! ready "$worker" || ! ready "$child"; then echo "ABORT: stubs not ready"; exit 1; fi
}
records="$XDG_STATE_HOME/tmux-agents/$(basename "$S")/sessions"
# A top-level parent exits to its shell, then returns under the same name.
start_parent() {
  orphan_parent="$(tmux new-window -d -P -F '#{pane_id}' -c "$tmp" "'$B/tmux-agents-start' claude --name orphan-parent --exact; touch '$tmp/parent-exited'; exec cat")"
  ready "$orphan_parent" || { echo 'ABORT: parent stub not ready'; exit 1; }
}
start_parent
"$B/tmux-spawn" claude --from orphan-parent --exact --name orphan assist </dev/null >/dev/null
orphan="$(pane_of orphan)"
"$B/tmux-spawn" claude --from orphan --exact --name orphan-child assist </dev/null >/dev/null
orphan_child="$(pane_of orphan-child)"
if ! ready "$orphan" || ! ready "$orphan_child"; then echo 'ABORT: orphan stubs not ready'; exit 1; fi
tmux send-keys -t "$orphan_parent" C-d
for ((i=0; i<100; i++)); do [ ! -f "$tmp/parent-exited" ] || break; sleep .05; done
check 'parent launcher returned to shell' test -f "$tmp/parent-exited"
check 'exited parent leaves helper detached' test -z "$(tmux show -pqv -t "$orphan" @parent)"
start_parent
# A peer link alone must never authorize closing someone else's orphan.
tmux set -p -t "$orphan" @peer_names main
check 'unrelated caller cannot close orphan' reject --from main orphan
check 'unrelated caller cannot close orphan descendant' reject --from main orphan-child
check 'relaunched parent can close orphan descendant' "$B/tmux-dismiss" --from orphan-parent orphan-child
check 'orphan descendant closed' gone "$orphan_child"
"$B/tmux-spawn" claude --from orphan --exact --name orphan-child assist </dev/null >/dev/null
orphan_child="$(pane_of orphan-child)"
ready "$orphan_child" || { echo 'ABORT: orphan child stub not ready'; exit 1; }
check 'relaunched parent can close orphan subtree' "$B/tmux-dismiss" --from orphan-parent orphan
check 'orphan root closed' gone "$orphan"
check 'orphan subtree closed' gone "$orphan_child"
# Clean failed-regression fixtures without masking assertions.
[ -z "$(pane_of orphan)" ] || "$B/tmux-dismiss" orphan >/dev/null
"$B/tmux-dismiss" orphan-parent >/dev/null
tree
check 'worker belongs to secondary via --for' test "$(tmux show -pqv -t "$worker" @parent)" = "$secondary"
check 'child belongs to worker' test "$(tmux show -pqv -t "$child" @parent)" = "$worker"
check 'self dismissal refused' reject --from main main
check 'ancestor dismissal refused' reject --from child secondary
tmux set -pu -t "$secondary" @parent
tmux set -p -t "$secondary" @orphan_of child
check 'orphan name does not authorize closing an ancestor' reject --from child secondary
tmux set -p -t "$secondary" @parent %0
tmux set -pu -t "$secondary" @orphan_of
spawn --exact --name stranger assist
stranger="$(pane_of stranger)"
check 'unrelated dismissal refused' reject --from stranger worker
check 'nonexistent caller pane refused' reject --from %999999 worker
check 'unknown target refused' reject --from main missing
tmux set -p -t "$worker" @parent %999999
check 'stale parent refused' reject --from main child
check 'direct owner survives missing higher ancestor' pane_is_descendant "$child" "$worker"
# A connection to a replacement secondary never transfers ownership.
tmux set -p -t "$stranger" @peers "$worker"
tmux set -p -t "$worker" @peers "$stranger"
check 'replacement secondary peer cannot dismiss helper' reject --from stranger child
tmux set -p -t "$worker" @parent "$secondary"
tmux set -p -t "$secondary" @parent %999999
check 'multilevel owner survives missing higher ancestor' pane_is_descendant "$child" "$secondary"
check 'missing link before owner still refused' reject --from main child
# Continue walking above an already found owner to reject reachable cycles.
tmux set -p -t "$secondary" @parent "$stranger"
tmux set -p -t "$stranger" @parent "$secondary"
check 'cycle above direct owner refused' reject --from worker child
check 'cycle above multilevel owner refused' reject --from secondary child
tmux set -p -t "$stranger" @parent %0
tmux set -p -t "$secondary" @parent %bogus
check 'malformed parent above owner refused' reject --from worker child
tmux set -p -t "$secondary" @parent %0
tmux set -p -t "$worker" @parent "$child"
check 'cyclic ancestry refused' reject --from main child
tmux set -p -t "$worker" @parent "$secondary"
"$B/tmux-dismiss" --from main secondary >"$tmp/closed"
printf 'dismissed child (%s)\ndismissed worker (%s)\ndismissed secondary (%s)\n' "$child" "$worker" "$secondary" >"$tmp/expected"
check 'whole subtree printed deepest first' cmp -s "$tmp/expected" "$tmp/closed"
for name in secondary worker child; do
  case "$name" in secondary) aid="$secondary_id" ;; worker) aid="$worker_id" ;; child) aid="$child_id" ;; esac
  check "$name is closed" test -z "$(pane_of "$name")"
  check "$name retains session id" grep -Eq '^id=.+' "$records/$aid"
  check "$name retains closed timestamp" grep -Eq '^closed=[0-9]+$' "$records/$aid"
done
check 'unrelated agent stays alive' alive "$stranger"
"$B/tmux-spawn" --from main --resume child </dev/null >"$tmp/resume"
child="$(pane_of child)"
check 'closed grandchild can resume' alive "$child"
check 'resume removes closed timestamp' test "$(grep -c '^closed=' "$records/$child_id" || true)" = 0
"$B/tmux-dismiss" --from main child >/dev/null
tree
tmux set -p -t "$secondary" @parent %999999
check 'orphaned ancestor can dismiss descendant subtree' "$B/tmux-dismiss" --from secondary worker
check 'orphaned ancestor dismissal closes worker' gone "$worker"
check 'orphaned ancestor dismissal closes helper' gone "$child"
check 'orphaned ancestor remains alive' alive "$secondary"
# Clean up failed-regression fixtures too, without masking their assertions.
"$B/tmux-dismiss" secondary >/dev/null
tree
tmux set -p -t "$worker" @parent %999999
check 'orphaned direct owner can dismiss helper' "$B/tmux-dismiss" --from worker child
check 'orphaned direct owner dismissal closes helper' gone "$child"
check 'orphaned direct owner remains alive' alive "$worker"
"$B/tmux-dismiss" worker >/dev/null
"$B/tmux-dismiss" secondary >/dev/null
tree
"$B/tmux-dismiss" --from main worker >"$tmp/closed"
check 'main can directly close a grandchild' gone "$worker"
check 'direct grandchild dismissal closes its child' gone "$child"
check 'grandchild dismissal leaves its parent' alive "$secondary"
"$B/tmux-dismiss" secondary >/dev/null
tree
tmux set -p -t "$worker" @orphan_of main
"$B/tmux-dismiss" --from main --keep-children secondary >"$tmp/closed"
check 'keep-children closes target' gone "$secondary"
check 'keep-children preserves direct child' alive "$worker"
check 'keep-children clears direct parent' test -z "$(tmux show -pqv -t "$worker" @parent)"
check 'keep-children preserves deeper ownership' test "$(tmux show -pqv -t "$child" @parent)" = "$worker"
check 'former ancestor cannot close unowned subtree' reject --from main worker
"$B/tmux-dismiss" worker >"$tmp/closed"
check 'plain user dismissal closes subtree root' gone "$worker"
check 'plain user dismissal closes subtree child' gone "$child"
tree
# Bulk cleanup also recognizes a detached root owned by a previous main.
tmux set -pu -t "$secondary" @parent
tmux set -p -t "$secondary" @orphan_of main
tmux set -p -t "$secondary" @state "done"
tmux set -p -t "$worker" @state waiting
tmux set -p -t "$child" @state working
"$B/tmux-dismiss" --from main --done >"$tmp/done"
check 'done skips finished parent with active subtree' grep -q 'skipped secondary.*unfinished' "$tmp/done"
check 'done preserves finished parent' alive "$secondary"
check 'done preserves waiting child' alive "$worker"
check 'done preserves working descendant' alive "$child"
# Also verify accepted --done through a real test-server tty.
tmux set -p -t "$worker" @state "done"
tmux respawn-pane -k -t "$child" 'exit 0'
for ((i=0; i<50; i++)); do
  [ "$(tmux display-message -p -t "$child" '#{pane_dead}')" != 1 ] || break
  sleep 0.05
done
check 'exited process is retained as a dead pane' test "$(tmux display-message -p -t "$child" '#{pane_dead}')" = 1
# Run in a dedicated pane so /dev/tty confirmation never uses the caller tty.
printf '#!/bin/sh\n"%s/tmux-dismiss" --from main --done >"%s/done-confirmed" 2>&1\necho $? >"%s/done-status"\nexec cat\n' "$B" "$tmp" "$tmp" >"$tmp/confirm"
confirm="$(tmux new-window -d -P -F '#{pane_id}' "/bin/sh '$tmp/confirm'")"
for ((i=0; i<100; i++)); do
  if [ -f "$tmp/done-confirmed" ] && grep -q '\[y/N\]' "$tmp/done-confirmed"; then break; fi
  sleep 0.05
done
tmux send-keys -t "$confirm" y Enter
for ((i=0; i<100; i++)); do [ ! -f "$tmp/done-status" ] || break; sleep 0.05; done
check 'confirmed done succeeds' test "$(cat "$tmp/done-status" 2>/dev/null)" = 0
grep -o 'dismissed .*' "$tmp/done-confirmed" >"$tmp/actual"
printf 'dismissed child (%s)\ndismissed worker (%s)\ndismissed secondary (%s)\n' "$child" "$worker" "$secondary" >"$tmp/expected"
check 'done closes overlapping candidates once deepest first' diff -u "$tmp/expected" "$tmp/actual"
check 'done respects caller ownership' alive "$stranger"
[ "$fail" -ne 0 ] || echo "all $count checks passed"
exit "$fail"
