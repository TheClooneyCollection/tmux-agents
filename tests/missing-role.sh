#!/usr/bin/env bash
# Start roles and missing-role diagnostics through public commands, with stubs.
# Stub scripts and bash -c snippets intentionally defer variable expansion.
# shellcheck disable=SC2016
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
B="$here/bin"
sock="tmux-missing-role-$$"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-missing-role.XXXXXX")"
. "$here/tests/helpers/cleanup.sh"
# shellcheck disable=SC2329
cleanup() { cleanup_test_server || return; rm -rf "$tmp"; }
trap cleanup EXIT
unset TMUX TMUX_PANE CLAUDECODE
export XDG_STATE_HOME="$tmp/state" TMUX_AGENTS_PINNED=1
mkdir -p "$tmp/bin"
for agent in claude codex; do
  printf '#!/bin/sh\necho ROLE-STUB\nprintf "%%s\\n" "$@" > "$ROLE_TEST_LOG/$TMUX_PANE.args"\nexec cat\n' > "$tmp/bin/$agent"
  chmod +x "$tmp/bin/$agent"
done
export TMUX_SPAWN_BIN="$tmp/bin" ROLE_TEST_LOG="$tmp"
tmux -L "$sock" -f /dev/null new-session -d -s work -c "$tmp" cat
tmux -L "$sock" set -g default-shell /bin/sh
tmux -L "$sock" has-session || exit 1
S="$(tmux -L "$sock" display -p '#{socket_path}')"
case "$S" in ''|*/default) echo 'unsafe socket'; exit 1 ;; esac
export TMUX="$S,1,0" TMUX_PANE=%0
fail=0
check() { local label="$1"; shift; if "$@"; then echo "ok $label"; else echo "FAIL $label"; fail=1; fi; }
wait_marker() {
  local i
  for ((i=0; i<100; i++)); do
    tmux capture-pane -p -t "$1" > "$tmp/screen"
    if grep -q ROLE-STUB "$tmp/screen"; then return 0; fi
    if grep -Eq 'unknown launcher argument|unknown agent' "$tmp/screen"; then return 1; fi
    sleep .05
  done
  cat "$tmp/screen"; return 1
}
plain="$(tmux new-window -d -P -F '#{pane_id}' -c "$tmp" "'$B/tmux-agents' start claude --name roleless --exact; exec cat")"
wait_marker "$plain"
"$B/tmux-agents" status --from roleless > "$tmp/out" 2> "$tmp/err"
check 'tracked roleless caller warned on stderr' grep -q 'WARNING: no role assigned' "$tmp/err"
check 'warning gives explicit claim command' grep -Fq 'tmux-agents role ROLE --from roleless' "$tmp/err"
check 'warning absent from stdout' bash -c '! grep -q "WARNING: no role assigned" "$1"' _ "$tmp/out"
"$B/tmux-agent-report" --from roleless --needs-you 'Choose next' > "$tmp/out" 2> "$tmp/err"
check 'needs-you warns about missing role' grep -q 'WARNING: no role assigned' "$tmp/err"
check 'needs-you behavior preserved' test "$(tmux show -pqv -t "$plain" @state)" = needs_you
TMUX_PANE="$plain" "$B/tmux-agents" role main --from roleless > /dev/null
"$B/tmux-agents" status --from roleless > "$tmp/out" 2> "$tmp/err"
check 'claim clears status warning' test ! -s "$tmp/err"
"$B/tmux-agent-report" --from roleless --needs-you 'Choose next' > "$tmp/out" 2> "$tmp/err"
check 'claim clears report warning' test ! -s "$tmp/err"
tmux set -pu -t "$plain" @role
tmux set -p -t "$plain" @tracked 0
"$B/tmux-agents" status --from roleless > "$tmp/out" 2> "$tmp/err"
check 'untracked caller has no role warning' test ! -s "$tmp/err"
for role in main secondary; do
  p="$(tmux new-window -d -P -F '#{pane_id}' -c "$tmp" "'$B/tmux-agents' start codex --name '$role' --exact --role '$role' -- resume thread-id; exec cat")"
  check "start --role $role reaches stub" wait_marker "$p"
  expected="$role"; [ "$role" != secondary ] || expected=interface
  check "start --role $role sets canonical role" test "$(tmux show -pqv -t "$p" @role)" = "$expected"
  tmux send-keys -t "$p" C-d
  for ((i=0; i<100; i++)); do
    tmux capture-pane -pJ -S - -t "$p" > "$tmp/screen"
    if grep -Fq -- "--exact --role $expected -- resume" "$tmp/screen"; then break; fi
    sleep .05
  done
  check 'resume hint retains role' grep -Fq -- "--exact --role $expected -- resume" "$tmp/screen"
  check 'exit clears pane role' test -z "$(tmux show -pqv -t "$p" @role)"
done
# Status warnings describe only the caller, even when inspecting a peer.
tmux set -p -t "$plain" @tracked 1
tmux set -p -t "$plain" @role main
peer="$(tmux new-window -d -P -F '#{pane_id}' -c "$tmp" "'$B/tmux-agents' start claude --name peer --exact; exec cat")"
wait_marker "$peer"
tmux set -p -t "$plain" @peers "$peer"
"$B/tmux-agents" status --from roleless peer > "$tmp/out" 2> "$tmp/err"
check 'roleless peer does not warn for assigned caller' test ! -s "$tmp/err"
tmux set -pu -t "$plain" @role
options_before="$(tmux show-options -p -t "$plain")"
"$B/tmux-agents" status --from roleless > "$tmp/out" 2> "$tmp/err"
check 'status warning leaves pane state unchanged' test "$(tmux show-options -p -t "$plain")" = "$options_before"
before="$(tmux show-options -p -t %0)"
for role in unknown ''; do
  if "$B/tmux-agents" start claude --role "$role" > "$tmp/out" 2> "$tmp/err"; then check 'invalid role refused' false; fi
  check 'invalid role leaves caller unchanged' test "$(tmux show-options -p -t %0)" = "$before"
done
if "$B/tmux-agents" start claude --role > "$tmp/out" 2> "$tmp/err"; then check 'missing role refused' false; fi
check 'missing role diagnosed' grep -Fq -- '--role needs a role' "$tmp/err"
if "$B/tmux-agents" start main --role worker > "$tmp/out" 2> "$tmp/err"; then check 'conflicting role refused' false; fi
check 'conflicting role diagnosed' grep -Fq -- '--role conflicts' "$tmp/err"
check 'invalid flags preserve pane state' test "$(tmux show-options -p -t %0)" = "$before"
out=$("$B/tmux-agents" start --help)
check 'help advertises role' bash -c '[[ $1 == *"--role ROLE"* ]]' _ "$out"
# Role shorthand resolves configured agent/args, exact defaults and overrides.
tmux set -g @tmux_agents_chain_main codex
tmux set -g @tmux_agents_chain_main_args '--model role-model'
for variant in default named args empty; do
  extra=''
  case "$variant" in
    named) extra='--name chosen' ;;
    args) extra='-- --resume supplied-id' ;;
    empty) extra='--' ;;
  esac
  p="$(tmux new-window -d -P -F '#{pane_id}' -c "$tmp" "'$B/tmux-agents' start main $extra; exec cat")"
  if ! wait_marker "$p"; then check "role shorthand $variant starts" false; continue; fi
  expected="${tmp##*/}-main"; [ "$variant" != named ] || expected=chosen
  check "shorthand $variant exact name" test "$(tmux show -pqv -t "$p" @agent)" = "$expected"
  check 'shorthand role recorded' test "$(tmux show -pqv -t "$p" @role)" = main
  case "$variant" in
    default|named) check 'configured role arguments used' grep -Fxq role-model "$tmp/$p.args" ;;
    args) check 'explicit arguments replace role defaults' grep -Fxq supplied-id "$tmp/$p.args"
      check 'role defaults replaced' bash -c '! grep -Fxq role-model "$1"' _ "$tmp/$p.args" ;;
    empty) check 'bare separator clears role args' bash -c '! grep -Fxq role-model "$1"' _ "$tmp/$p.args" ;;
  esac
  tmux set -pu -t "$p" @launch_hooks
  "$B/tmux-agent-report" --from "$expected" --needs-you 'Choose' > "$tmp/out" 2> "$tmp/err"
  check 'hookless role warning suggests shorthand' grep -Fq 'tmux-agents start main' "$tmp/err"
  tmux kill-pane -t "$p"
done
# Environment/profile selection uses the same resolver as chain-config.
profile="$(tmux new-window -d -P -F '#{pane_id}' -c "$tmp" "env TMUX_AGENTS_CODEX_HOMES='extra=$tmp/profile' TMUX_AGENTS_CHAIN_WORKER=extra TMUX_AGENTS_CHAIN_WORKER_ARGS='--model env-model' '$B/tmux-agents' start worker; exec cat")"
check 'configured profile shorthand reaches stub' wait_marker "$profile"
check 'profile launch retains exact role name' test "$(tmux show -pqv -t "$profile" @agent)" = "${tmp##*/}-worker"
check 'profile launch sets worker role' test "$(tmux show -pqv -t "$profile" @role)" = worker
check 'profile role args passed' grep -Fxq env-model "$tmp/$profile.args"
check 'profile home pinned' grep -Fq "$tmp/profile" "$tmp/$profile.args"
# Claude role templates use the final pane name, including collision suffixes.
"$B/tmux-agents" chain-config set main claude -- --name '{name}' --remote-control '{name}' > "$tmp/configured"
for variant in fresh resume collision explicit empty; do
  extra='--name template'
  case "$variant" in
    resume) extra='--name resumed -- --resume saved-conversation' ;;
    collision) extra='--name template' ;;
    explicit) extra='--name explicit -- --name literal-{name}' ;;
    empty) extra='--name cleared --' ;;
  esac
  p="$(tmux new-window -d -P -F '#{pane_id}' -c "$tmp" "'$B/tmux-agents' start main $extra; exec cat")"
  check "Claude template $variant launches" wait_marker "$p"
  actual="$(tmux show -pqv -t "$p" @agent)"
  python3 - "$tmp/$p.args" "$actual" "$variant" <<'PYTEST'
import sys
args=open(sys.argv[1]).read().splitlines()
name,variant=sys.argv[2:]
if variant in ('fresh','resume','collision'):
    assert args[args.index('--name')+1]==name,args
    assert args[args.index('--remote-control')+1]==name,args
    if variant=='resume': assert args[-2:]==['--resume','saved-conversation'],args
    if variant=='collision': assert name!='template',name
elif variant=='explicit':
    assert args[-2:]==['--name','literal-{name}'],args
    assert '--remote-control' not in args,args
else: assert '--remote-control' not in args and '--name' not in args,args
PYTEST
  check "Claude template $variant argv" test "$?" = 0
done
tmux set -g @tmux_agents_chain_main codex
tmux set -g @tmux_agents_chain_main_args '--model {name}'
p="$(tmux new-window -d -P -F '#{pane_id}' -c "$tmp" "'$B/tmux-agents' start main; exec cat")"
check 'Codex template fixture launches' wait_marker "$p"
check 'Codex role args remain literal' grep -Fxq '{name}' "$tmp/$p.args"
exit "$fail"
