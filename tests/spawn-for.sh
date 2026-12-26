#!/usr/bin/env bash
# Regression tests for tmux-spawn --for: main spawns a worker for its
# secondary. The worker must belong to the secondary only, start
# without a task, and keep the depth of whoever spawned it. Runs on an
# isolated tmux server with stub agents.
#
#   tests/spawn-for.sh
set -u
here="$(cd "$(dirname "$0")/.." && pwd)"
B="$here/bin"
sock="tmux-agents-test-$$"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-agents-test.XXXXXX")"

# Stub agents: print their arguments, then wait like an idle agent.
mkdir -p "$tmp/bin"
for a in claude codex; do
  cat > "$tmp/bin/$a" <<'STUB'
#!/bin/sh
kind="${0##*/}"
echo "FAKE $kind $*"
# Force the startup banner out of the viewport without depending on timing.
i=0
while [ "$i" -lt 100 ]; do echo "scroll-output-$i"; i=$((i+1)); done
echo SCROLL_COMPLETE
printf '%s\n' "$kind" > "${0%/*}/$TMUX_PANE.ready"
exec cat
STUB
  chmod +x "$tmp/bin/$a"
done

unset TMUX TMUX_PANE CLAUDECODE TMUX_AGENTS_KIND TMUX_AGENTS_PINNED TMUX_AGENTS_DEPTH
export XDG_STATE_HOME="$tmp/state" TMUX_ASK_ENTER_DELAY=0 TMUX_SPAWN_BIN="$tmp/bin"

tmux -L "$sock" -f /dev/null new-session -d -x 160 -y 40 -c "$tmp" cat
# Never let this reach the user's live server: the test server must be up,
# on a real socket that isn't the default one.
tmux -L "$sock" has-session 2>/dev/null || { echo "ABORT: test server not up"; exit 1; }
S="$(tmux -L "$sock" display -p '#{socket_path}')"
case "$S" in ''|*/default) echo "ABORT: unsafe socket '$S'"; tmux -L "$sock" kill-server; exit 1 ;; esac
export TMUX="$S,1,0"
. "$here/tests/helpers/cleanup.sh"
# Invoked by the EXIT trap.
# shellcheck disable=SC2329
cleanup() {
  local status=$? pane
  if [ "$status" -ne 0 ]; then
    tmux list-panes -a -F '#{pane_id} #{pane_height} #{history_size} #{@agent}' > "$tmp/panes.log" 2>&1 || true
    for pane in $(tmux list-panes -a -F '#{pane_id}'); do
      tmux capture-pane -p -S - -t "$pane" > "$tmp/$pane.screen" 2>&1 || true
      tmux show-options -p -t "$pane" > "$tmp/$pane.options" 2>&1 || true
    done
  fi
  cleanup_test_server || return
  if [ "$status" -eq 0 ]; then rm -rf "$tmp"
  else echo "Retained failure diagnostics: $tmp" >&2; fi
}
trap cleanup EXIT
tmux set -g default-shell /bin/sh

fail=0
ok() { echo "ok    $1"; }
bad() { echo "FAIL  $1"; fail=1; }
pane_of() { tmux list-panes -a -F '#{pane_id} #{@agent}' | awk -v n="$1" '$2 == n { print $1 }'; }
peers_of() { TMUX_PANE="$1" "$B/tmux-peers" 2>/dev/null | awk 'NR > 2 { print $1 }' | tr '\n' ' '; }

# Readiness belongs to this exact stub/pane, independent of terminal history.
wait_ready() {
  local pane="$1" kind="$2" i
  for ((i=0; i<100; i++)); do
    if [ -f "$tmp/bin/$pane.ready" ] && grep -qx "$kind" "$tmp/bin/$pane.ready"; then return 0; fi
    sleep .05
  done
  return 1
}
# The regression must prove the old visible-screen predicate is false after
# output has been processed, while the real startup marker exists in history.
check_scrolled() {
  local pane="$1" kind="$2" i
  for ((i=0; i<100; i++)); do
    tmux capture-pane -p -S - -t "$pane" | grep -q '^SCROLL_COMPLETE$' && break
    sleep .05
  done
  tmux capture-pane -p -S - -t "$pane" | grep -q '^SCROLL_COMPLETE$' || return 1
  tmux capture-pane -p -S - -t "$pane" | grep -q "FAKE $kind" || return 1
  ! tmux capture-pane -p -t "$pane" | grep -q "FAKE $kind"
}

# main (%0, depth 0) and secondary (%1, its depth-1 sub agent), connected.
tmux set -p -t %0 @agent main
. "$B/lib.sh"
ensure_agent_ids "$tmp/empty-queue"
CLAUDECODE=1 TMUX_AGENTS_ID="$(pane_agent_id %0)" TMUX_PANE=%0 "$B/tmux-spawn" --exact --name secondary "assist" </dev/null >/dev/null
coord="$(pane_of secondary)"
wait_ready "$coord" claude || { bad "secondary stub not ready"; exit 1; }
check_scrolled "$coord" claude || { bad "secondary scroll regression not exercised"; exit 1; }
ok "secondary ready with startup banner outside viewport"

out="$(TMUX_PANE=%0 "$B/tmux-spawn" codex --for secondary --exact --name worker "build the parser" </dev/null)" || bad "spawn --for failed: $out"
w="$(pane_of worker)"
wait_ready "$w" codex || { bad "worker stub not ready"; exit 1; }
check_scrolled "$w" codex || { bad "worker scroll regression not exercised"; exit 1; }
ok "worker ready with startup banner outside viewport"
if [ -n "$w" ]; then ok "worker spawned ($w)"; else bad "no worker pane"; exit 1; fi
if [ "$(tmux show -pqv -t "$w" @state)" = idle ]; then ok "worker starts idle"; else bad "worker did not start idle"; fi
listing="$(FZF_PROMPT='agents · all windows> ' "$B/tmux-agents" --list | tr '\0' '\n')"
case "$listing" in *"worker"*"○ idle"*) ok "list shows worker idle" ;; *) bad "list did not show worker idle" ;; esac

if [ "$(printf '%s\n' "$listing" | awk '/^%/ {print $1; exit}')" = "$coord" ]; then ok "working sorts before idle"; else bad "idle sorted before working"; fi
tmux set -p -t "$coord" @tracked 1; tmux set -p -t "$coord" @state "done"
listing="$(FZF_PROMPT='agents · all windows> ' "$B/tmux-agents" --list | tr '\0' '\n')"
if [ "$(printf '%s\n' "$listing" | awk '/^%/ {print $1; exit}')" = "$w" ]; then ok "idle sorts before done"; else bad "done sorted before idle"; fi
tmux set -p -t "$coord" @tracked 1; tmux set -p -t "$coord" @state working

# With the worker as the only sub agent, chip focus and counts are deterministic.
tmux set -pu -t "$coord" @parent
chip="$("$B/tmux-agents" --chip)"
case "$chip" in *'#[fg=colour244]○ worker: idle'*) ok "chip focuses idle worker in grey" ;; *) bad "chip idle focus missing" ;; esac
case "$chip" in *'#[fg=colour244]○ 1'*) ok "chip counts idle worker" ;; *) bad "chip idle count missing" ;; esac
tmux set -p -t "$coord" @parent %0
TMUX_PANE=%0 "$B/tmux-spawn" codex --exact --name no-task </dev/null >/dev/null
no_task="$(pane_of no-task)"
if [ "$(tmux show -pqv -t "$no_task" @state)" = idle ]; then ok "ordinary no-task spawn starts idle"; else bad "no-task spawn did not start idle"; fi
TMUX_PANE=%0 "$B/tmux-dismiss" --from main no-task >/dev/null

if [ "$(tmux show -pqv -t "$w" @parent)" = "$coord" ]; then ok "its parent is the secondary"; else bad "parent is $(tmux show -pqv -t "$w" @parent), not $coord"; fi
case " $(peers_of "$w")" in *" secondary "*) ok "connected to the secondary" ;; *) bad "not connected to the secondary" ;; esac
case " $(peers_of "$w")" in *" main "*) bad "connected to main" ;; *) ok "not connected to main" ;; esac
case " $(peers_of %0)" in *" worker "*) bad "main lists the worker as a peer" ;; *) ok "main has no link to it" ;; esac

screen="$(tmux capture-pane -p -J -t "$w" -S -)"
case "$screen" in *"FAKE codex"*) ok "it runs the requested agent" ;; *) bad "stub agent not started" ;; esac
case "$screen" in *"build the parser"*|*"[request from"*) bad "it got a task" ;; *) ok "it starts without a task" ;; esac

cs="$(tmux capture-pane -p -J -t "$coord" -S -100)"
case "$cs" in *"[request from main to secondary"*"I spawned worker"*) ok "the secondary was told, by main" ;; *) bad "the secondary wasn't told" ;; esac
case "$cs" in *"build the parser"*) ok "with main's brief" ;; *) bad "the brief didn't reach the secondary" ;; esac

if [ "$(grep '^depth=' "$XDG_STATE_HOME"/tmux-agents/*/sessions/"$(tmux show -pqv -t "$w" @agent_id)" | cut -d= -f2)" = 1 ]; then ok "its depth counts from main (1)"; else bad "recorded depth is not 1"; fi

TMUX_PANE=%0 "$B/tmux-spawn" codex --for secondary --exact --name ancestor-close "cleanup check" </dev/null >/dev/null
if TMUX_PANE=%0 "$B/tmux-dismiss" --from main ancestor-close >/dev/null 2>&1; then ok "main can close its descendant"; else bad "main could not close its descendant"; fi
if TMUX_PANE="$coord" "$B/tmux-dismiss" --from secondary worker >/dev/null 2>&1; then ok "the secondary can close it"; else bad "the secondary couldn't close it"; fi

tmux new-window -d -c "$tmp" cat; other="$(tmux list-panes -a -F '#{pane_id}' | tail -1)"; tmux set -p -t "$other" @agent stranger
if TMUX_PANE=%0 "$B/tmux-spawn" codex --for stranger --exact --name w2 </dev/null >/dev/null 2>&1; then bad "spawned for an agent main isn't connected to"; else ok "refuses an owner main isn't connected to"; fi

[ "$fail" -eq 0 ] && echo "all passed" || echo "some failed"
exit "$fail"
