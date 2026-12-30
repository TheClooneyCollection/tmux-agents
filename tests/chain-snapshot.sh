#!/usr/bin/env bash
# Chain role choices and args stay fixed across launches and helper spawns.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
B="$here/bin"
sock="tmux-agents-chain-snapshot-$$"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-agents-chain-snapshot.XXXXXX")"
. "$here/tests/helpers/cleanup.sh"
# Invoked by the EXIT trap.
# shellcheck disable=SC2329
cleanup() { cleanup_test_server || return; rm -rf "$tmp"; }
trap cleanup EXIT
mkdir -p "$tmp/bin" "$tmp/project" "$tmp/args"
for kind in claude codex other-agent; do
  cat >"$tmp/bin/$kind" <<'STUB'
#!/bin/sh
set -eu
printf '%s' "${CODEX_HOME:-}" >"$SPAWN_ARGS_LOG/${TMUX_PANE#%}.home"
printf '%s\0' "$@" >"$SPAWN_ARGS_LOG/${TMUX_PANE#%}.args"
env | sort >"$SPAWN_ARGS_LOG/${TMUX_PANE#%}.env"
# Exercise the next role launch from the actual child process environment.
while [ "$#" -gt 0 ]; do
  if [ "$1" = --legacy-spawn ]; then
    shift
    probe_status=0
    tmux-spawn --role worker --name "$1" </dev/null >"$SPAWN_ARGS_LOG/${TMUX_PANE#%}.spawn" 2>"$SPAWN_ARGS_LOG/${TMUX_PANE#%}.error" || probe_status=$?
    printf '%s' "$probe_status" >"$SPAWN_ARGS_LOG/${TMUX_PANE#%}.probe-status"
  fi
  shift
done
printf 'SPAWN STUB READY %s\n' "${0##*/}"
exec cat >>"$SPAWN_ARGS_LOG/${TMUX_PANE#%}.input"
STUB
  chmod +x "$tmp/bin/$kind"
done
for env_role in MAIN DESIGNER SECONDARY WORKER REVIEWER RUNNER RESEARCHER; do
  unset "TMUX_AGENTS_CHAIN_$env_role" "TMUX_AGENTS_CHAIN_${env_role}_ARGS"
done
export HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/config"
export PATH="$B:$PATH"
export XDG_STATE_HOME="$tmp/state" TMUX_SPAWN_BIN="$tmp/bin" SPAWN_ARGS_LOG="$tmp/args"
export TMUX_AGENTS_SUB_EXIT=keep TMUX_ASK_ENTER_DELAY=0
tmux -L "$sock" -f /dev/null new-session -d -s work -x 180 -y 60 -c "$tmp/project" cat
tmux -L "$sock" has-session 2>/dev/null || { echo 'ABORT: private test server did not start'; exit 1; }
socket_path="$(tmux -L "$sock" display-message -p '#{socket_path}')"
case "$socket_path" in ''|*/default) echo "ABORT: unsafe test socket '$socket_path'"; exit 1 ;; esac
export TMUX="$socket_path,1,0" TMUX_PANE=%0
tmux set-option -g default-shell /bin/sh
tmux set-environment -g SPAWN_ARGS_LOG "$SPAWN_ARGS_LOG"
tmux set-option -p -t %0 @agent main
. "$B/lib.sh"
ensure_agent_ids

fail=0 count=0
check() {
  local label="$1"; shift
  count=$((count + 1))
  if "$@"; then echo "ok    $label"; else echo "FAIL  $label"; fail=1; fi
}
pane_of() { tmux list-panes -a -F '#{pane_id} #{@agent}' | awk -v n="$1" '$2 == n {print $1}'; }
# Invoked indirectly by tests.
# shellcheck disable=SC2329
ready() {
  local pane="$1" i
  for ((i=0; i<100; i++)); do
    tmux capture-pane -p -J -t "$pane" -S -100 >"$tmp/screen"
    if grep -q 'SPAWN STUB READY' "$tmp/screen"; then return 0; fi
    sleep 0.05
  done
  return 1
}
# Invoked indirectly by check().
# shellcheck disable=SC2329
wait_ready() {
  local pane="$1"
  ready "$pane"
}
args_file() { printf '%s/%s.args\n' "$SPAWN_ARGS_LOG" "${1#%}"; }
# Invoked indirectly by check().
# shellcheck disable=SC2329
suffix_is() {
  local pane="$1"; shift
  python3 - "$(args_file "$pane")" "$@" <<'PY'
import pathlib, sys
actual = pathlib.Path(sys.argv[1]).read_bytes().split(b"\0")[:-1]
expected = [value.encode() for value in sys.argv[2:]]
assert actual[-len(expected):] == expected, (actual, expected)
PY
}
# Invoked indirectly by check().
# shellcheck disable=SC2329
recorded_args_are() {
  local id="$1"; shift
  python3 - "$(record_get "$id" cli_args)" "$@" <<'PY'
import base64, sys
actual = base64.b64decode(sys.argv[1]).split(b"\0")[:-1]
expected = [value.encode() for value in sys.argv[2:]]
assert actual == expected, (actual, expected)
PY
}
# Invoked indirectly by check().
# shellcheck disable=SC2329
no_model() { ! grep -Fq -- '--model' "$(args_file "$1")"; }
# Invoked indirectly by check().
# shellcheck disable=SC2329
rejects_with() {
  local expected="$1"; shift
  if "$B/tmux-spawn" --from main "$@" </dev/null >"$tmp/error" 2>&1; then return 1; fi
  grep -Fq -- "$expected" "$tmp/error"
}
role_spawn() {
  "$B/tmux-spawn" --from main "$@" </dev/null >"$tmp/spawn"
}

# Execute with the environment captured by an actual launched stub process.
run_from_process() {
  local pane="$1"; shift
  python3 - "$SPAWN_ARGS_LOG/${pane#%}.env" "$@" <<'PYENV'
import pathlib, subprocess, sys
actual_env = dict(line.split("=", 1) for line in pathlib.Path(sys.argv[1]).read_text().splitlines() if "=" in line)
raise SystemExit(subprocess.run(sys.argv[2:], env=actual_env, stdin=subprocess.DEVNULL).returncode)
PYENV
}


# A plain launch with only an agent override must retain option/default args.
unset TMUX_AGENTS_CHAIN_WORKER_ARGS TMUX_AGENTS_CHAIN_RUNNER_ARGS
export TMUX_AGENTS_CHAIN_WORKER=codex TMUX_AGENTS_CHAIN_RUNNER=claude
tmux set-option -g @tmux_agents_chain_worker_args '--model option-worker'
for kind in claude codex; do
  plain="$(tmux new-window -d -P -F '#{pane_id}' -c "$tmp/project" -e TMUX_AGENTS_CHAIN_WORKER=codex -e TMUX_AGENTS_CHAIN_RUNNER=claude "'$B/tmux-agents-start' '$kind'; exec cat")"
  check "$kind plain launcher starts" wait_ready "$plain"
  # The child bash expands its own positional argument.
  # shellcheck disable=SC2016
  check "$kind absent args remain absent" bash -c '! grep -q "^TMUX_AGENTS_CHAIN_WORKER_ARGS=" "$1"' _ "$SPAWN_ARGS_LOG/${plain#%}.env"
done
for layout in hidden split; do
  split_args=()
  [ "$layout" != split ] || split_args=(--split main)
  role_spawn --role worker --name "option-$layout" ${split_args[@]+"${split_args[@]}"}
  helper="$(pane_of "codex-project-option-$layout")"
  check "$layout override helper starts" wait_ready "$helper"
  check "$layout override uses option args" suffix_is "$helper" --model option-worker
  # The child bash expands its own positional argument.
  # shellcheck disable=SC2016
  check "$layout forwarding preserves absent args" bash -c '! grep -q "^TMUX_AGENTS_CHAIN_WORKER_ARGS=" "$1"' _ "$SPAWN_ARGS_LOG/${helper#%}.env"
done
role_spawn --role runner --name legacy-default
legacy="$(pane_of claude-project-legacy-default)"
check 'role-only override starts runner' wait_ready "$legacy"
check 'role-only override retains default args' suffix_is "$legacy" --model haiku
unset TMUX_AGENTS_CHAIN_WORKER TMUX_AGENTS_CHAIN_RUNNER

# Start with every additional launch flag and snapshot all seven roles.
for role in main designer interface worker reviewer runner researcher; do
  tmux set-option -g "@tmux_agents_chain_${role}_args" "--model snapshot-$role"
done
chain="$("$B/tmux-agents" start chain "$tmp/project" --target work --main codex --designer codex --interface claude --worker codex --reviewer codex --runner claude --researcher codex)"
check 'chain main stub starts' wait_ready "$chain"
check 'chain main role recorded' test "$(tmux show-options -pqv -t "$chain" @role)" = main
for role in MAIN DESIGNER SECONDARY WORKER REVIEWER RUNNER RESEARCHER; do
  case "$role" in SECONDARY|RUNNER) expected=claude ;; *) expected=codex ;; esac
  check "$role agent snapshot" grep -Fxq "TMUX_AGENTS_CHAIN_$role=$expected" "$SPAWN_ARGS_LOG/${chain#%}.env"
done
for role in main designer interface worker reviewer runner researcher; do
  chain_role_env "$role" env_key
  check "$role args snapshot" grep -Fxq "${env_key}_ARGS=--model snapshot-$role" "$SPAWN_ARGS_LOG/${chain#%}.env"
done
# A helper receives the original snapshot even after live settings change.
while IFS= read -r entry; do
  case "$entry" in TMUX_AGENTS_CHAIN_*=*) export "${entry?}" ;; esac
done <"$SPAWN_ARGS_LOG/${chain#%}.env"
tmux set-option -g @tmux_agents_chain_reviewer claude
tmux set-option -g @tmux_agents_chain_reviewer_args '--model changed'
role_spawn --role reviewer --name retained
retained="$(pane_of codex-project-retained)"
check 'helper follows launch snapshot' wait_ready "$retained"
check 'helper retains launch args' suffix_is "$retained" --model snapshot-reviewer
check 'helper resolution reports chain' grep -Fxq 'role=reviewer agent=codex args="--model snapshot-reviewer" source=chain' "$tmp/spawn"
python3 - "$(record_get "$(pane_agent_id "$retained")" codex_preferences)" <<'CHECK'
import json, sys
pins=json.loads(sys.argv[1])
for role in ['MAIN','DESIGNER','SECONDARY','WORKER','REVIEWER','RUNNER','RESEARCHER']:
    assert 'TMUX_AGENTS_CHAIN_'+role in pins, (role,pins)
    assert 'TMUX_AGENTS_CHAIN_'+role+'_ARGS' in pins, (role,pins)
assert pins['TMUX_AGENTS_CHAIN_REVIEWER_ARGS']=='--model snapshot-reviewer', pins
CHECK
check 'Codex records every role and args' test "$?" = 0

# Returned shells restore presence and literal values for all added env keys.
export TMUX_AGENTS_CHAIN_DESIGNER_ARGS=''
unset TMUX_AGENTS_CHAIN_RESEARCHER_ARGS
launch_env_snapshot
export TMUX_AGENTS_CHAIN_DESIGNER_ARGS=changed TMUX_AGENTS_CHAIN_RESEARCHER_ARGS=changed
launch_env_restore
check 'empty original args restored' test "${TMUX_AGENTS_CHAIN_DESIGNER_ARGS+x}:${TMUX_AGENTS_CHAIN_DESIGNER_ARGS}" = x:
check 'absent original args restored' test -z "${TMUX_AGENTS_CHAIN_RESEARCHER_ARGS+x}"
# Named starts apply actual argv and remain frozen when catalog/account defaults move.
profile() {
  local label="$1" main_agent="${2:-extra}" row args
  for row in main designer interface worker reviewer runner researcher; do
    args="--model $label-$row"
    [ "$row" != runner ] || args=""
    if [ "$row" = main ]; then printf '%s\t%s\t%s\n' "$row" "$main_agent" "$args"
    else printf '%s\textra\t%s\n' "$row" "$args"; fi
  done
}
export TMUX_AGENTS_CODEX_HOMES="extra=$tmp/account-a"
profile A >"$tmp/A.tsv"
"$B/tmux-agents-chain-profile" save A "$tmp/A.tsv" >/dev/null
named="$("$B/tmux-agents" start chain "$tmp/project" --target work --profile A)"
check 'named main starts through outer and inner launchers' wait_ready "$named"
named_name="$(pane_name "$named")" root_id="$(pane_agent_id "$named")"
check 'named main retains role before collision suffix' test "$named_name" = codex-project-main-2
check 'named main account is frozen' test "$(cat "$SPAWN_ARGS_LOG/${named#%}.home")" = "$tmp/account-a"
check 'named main args exclude the brief in recorded actuals' recorded_args_are "$root_id" --model A-main
check 'named main actual argv includes model and separate brief' python3 - "$(args_file "$named")" <<'PYTEST'
import pathlib, sys
args = pathlib.Path(sys.argv[1]).read_bytes().split(b"\0")[:-1]
assert args[-3:-1] == [b"--model", b"A-main"], args
assert args[-1].startswith(b"start the chain."), args
PYTEST
check 'named root records its launch profile' test "$(record_get "$root_id" chain_launch_profile)" = A
revision_a="$(record_get "$root_id" chain_launch_revision)"
check 'named root records a revision' test -n "$revision_a"
named_mission="$("$B/tmux-agents" mission add --from "$named_name" 'Named dispatch')"
"$B/tmux-agents" mission send --from "$named_name" "$named_mission" 'Launch A work' >"$tmp/send" 2>"$tmp/send-err"
interface_name="codex-project-m${named_mission#M}-interface"
interface="$(pane_of "$interface_name")"
check 'named interface starts' wait_ready "$interface"
interface_id="$(pane_agent_id "$interface")"
check 'mission interface starts on A' recorded_args_are "$interface_id" --model A-interface
"$B/tmux-spawn" --from "$interface_name" --role worker --name first </dev/null >"$tmp/spawn"
first="$(pane_of codex-project-first)"
check 'first worker starts on A' wait_ready "$first"
check 'first worker actual argv' suffix_is "$first" --model A-worker
main_pid="$(tmux display -p -t "$named" '#{pane_pid}')"
interface_pid="$(tmux display -p -t "$interface" '#{pane_pid}')"
first_pid="$(tmux display -p -t "$first" '#{pane_pid}')"
# A named caller cannot lend its role env to a different legacy receiving root.
# Newly launched legacy roots retain complete startup rows in one root field.
legacy_root="$(TMUX_AGENTS_CODEX_HOMES="extra=$tmp/legacy-account" TMUX_AGENTS_CHAIN_WORKER=extra TMUX_AGENTS_CHAIN_WORKER_ARGS='--model legacy-captured' "$B/tmux-agents" start chain "$tmp/project" --target work --main codex)"
check 'legacy receiver with a complete snapshot starts' wait_ready "$legacy_root"
legacy_name="$(pane_name "$legacy_root")" legacy_id="$(pane_agent_id "$legacy_root")"
check 'complete legacy root stores one snapshot' test -n "$(record_get "$legacy_id" chain_legacy)"
tmux set-option -p -t %0 @role main
record_set "$(pane_agent_id %0)" kind codex
tmux set-option -g @tmux_agents_chain_worker codex
tmux set-option -g @tmux_agents_chain_worker_args '--model legacy-option'
add_peer "$named" %0; add_peer %0 "$named"
add_peer "$named" "$legacy_root"; add_peer "$legacy_root" "$named"
while IFS= read -r entry; do
  case "$entry" in TMUX_AGENTS_CHAIN_*=*) export "${entry?}" ;; esac
done <"$SPAWN_ARGS_LOG/${named#%}.env"
"$B/tmux-spawn" --from "$named_name" --for main --role worker --name legacy-option-owner </dev/null >"$tmp/spawn"
legacy_child="$(pane_of codex-project-legacy-option-owner)"
check 'named caller can spawn for pre-upgrade legacy root' wait_ready "$legacy_child"
check 'pre-upgrade receiver uses legacy option argv' suffix_is "$legacy_child" --model legacy-option
"$B/tmux-spawn" --from "$named_name" --for "$legacy_name" --role worker --name legacy-snapshot-owner </dev/null >"$tmp/spawn"
legacy_child="$(pane_of codex-project-legacy-snapshot-owner)"
check 'named caller can spawn for legacy snapshot root' wait_ready "$legacy_child"
check 'legacy snapshot receiver retains its original argv' suffix_is "$legacy_child" --model legacy-captured
check 'legacy snapshot receiver retains its account mapping' test "$(cat "$SPAWN_ARGS_LOG/${legacy_child#%}.home")" = "$tmp/legacy-account"
check 'legacy child does not duplicate the root snapshot' test -z "$(record_get "$(pane_agent_id "$legacy_child")" chain_legacy)"
TMUX_AGENTS_CODEX_HOMES="unrelated=$tmp/unrelated" "$B/tmux-spawn" unrelated --from "$named_name" --for "$legacy_name" --role worker --name legacy-unrelated </dev/null >"$tmp/spawn" 2>"$tmp/warning"
legacy_unrelated="$(pane_of codex-project-legacy-unrelated)"
check 'cross-owner unrelated explicit account starts' wait_ready "$legacy_unrelated"
check 'cross-owner unrelated account keeps caller mapping' test "$(cat "$SPAWN_ARGS_LOG/${legacy_unrelated#%}.home")" = "$tmp/unrelated"
TMUX_AGENTS_CHAIN_WORKER=codex TMUX_AGENTS_CHAIN_WORKER_ARGS='--model same-chain-env' "$B/tmux-spawn" --from "$legacy_name" --role worker --name legacy-same-chain </dev/null >"$tmp/spawn"
legacy_same="$(pane_of codex-project-legacy-same-chain)"
check 'ordinary legacy same-chain role starts' wait_ready "$legacy_same"
check 'ordinary legacy same-chain resolution keeps existing env semantics' suffix_is "$legacy_same" --model same-chain-env
# An ordinary legacy root still owns its explicit per-call account overrides.
run_from_process "$legacy_root" env "TMUX_AGENTS_CODEX_HOMES=extra=$tmp/explicit-new-home" "$B/tmux-spawn" --from "$legacy_name" --role worker --name legacy-direct-remap >"$tmp/spawn"
legacy_direct="$(pane_of codex-project-legacy-direct-remap)"
check 'ordinary legacy root accepts an explicit same-account remap' wait_ready "$legacy_direct"
check 'ordinary legacy same-account remap uses new home' test "$(cat "$SPAWN_ARGS_LOG/${legacy_direct#%}.home")" = "$tmp/explicit-new-home"
check 'ordinary legacy spawn has no delegated role source' test -z "$(record_get "$(pane_agent_id "$legacy_direct")" chain_legacy_inherited)"
# An explicit interface account must not replace its owner's future role map.
# The stub itself invokes the next spawn, retaining its real pins and env.
for mapping_case in missing collision; do
  launch_accounts="unrelated=$tmp/override-account"
  [ "$mapping_case" != collision ] || launch_accounts="$launch_accounts extra=$tmp/wrong-caller-account"
  TMUX_AGENTS_CODEX_HOMES="$launch_accounts" "$B/tmux-spawn" unrelated --from "$named_name" --for "$legacy_name" --role interface --name "legacy-probe-$mapping_case" -- --legacy-spawn "legacy-next-$mapping_case" </dev/null >"$tmp/spawn"
  legacy_probe="$(pane_of "codex-project-legacy-probe-$mapping_case")"
  check "$mapping_case override interface completes actual child probe" wait_ready "$legacy_probe"
  check "$mapping_case interface uses the explicit caller account" test "$(cat "$SPAWN_ARGS_LOG/${legacy_probe#%}.home")" = "$tmp/override-account"
  check "$mapping_case interface retains caller account mapping" grep -Fxq "TMUX_AGENTS_CODEX_HOMES=$launch_accounts" "$SPAWN_ARGS_LOG/${legacy_probe#%}.env"
  check "$mapping_case actual interface can launch its next worker" test "$(cat "$SPAWN_ARGS_LOG/${legacy_probe#%}.probe-status")" = 0
  legacy_next="$(pane_of "codex-project-legacy-next-$mapping_case")"
  check "$mapping_case next worker starts" wait_ready "$legacy_next"
  check "$mapping_case next worker uses receiver account mapping" test "$(cat "$SPAWN_ARGS_LOG/${legacy_next#%}.home")" = "$tmp/legacy-account"
  check "$mapping_case next worker preserves receiver argv" suffix_is "$legacy_next" --model legacy-captured
  check "$mapping_case interface does not duplicate root snapshot" test -z "$(record_get "$(pane_agent_id "$legacy_probe")" chain_legacy)"
  legacy_probe_id="$(pane_agent_id "$legacy_probe")"
  legacy_next_id="$(pane_agent_id "$legacy_next")"
  check "$mapping_case worker records actual legacy account map" test "$(record_get "$legacy_next_id" chain_launch_codex_homes)" = "extra=$tmp/legacy-account"
  check "$mapping_case worker account map is known without named revision" test "$(record_get "$legacy_next_id" chain_launch_codex_homes_known)" = 1
  check "$mapping_case worker has no invented named revision" test -z "$(record_get "$legacy_next_id" chain_launch_revision)"
  record_set "$legacy_next_id" id 44444444-4444-4444-8444-444444444444
  for resume_mode in reuse replace clear; do
    "$B/tmux-dismiss" --from "$(pane_name "$legacy_probe")" "$(pane_name "$legacy_next")" >"$tmp/dismiss"
    legacy_resume_args=() legacy_expected_args=(--model legacy-captured)
    if [ "$resume_mode" = replace ]; then
      legacy_resume_args=(-- --model legacy-resumed)
      legacy_expected_args=(--model legacy-resumed)
    elif [ "$resume_mode" = clear ]; then
      legacy_resume_args=(--)
      legacy_expected_args=()
    fi
    run_from_process "$legacy_probe" "$B/tmux-spawn" --from "$(pane_name "$legacy_probe")" --resume-id "$legacy_next_id" ${legacy_resume_args[@]+"${legacy_resume_args[@]}"} >"$tmp/resume"
    legacy_next="$(find_pane_by_id "$legacy_next_id")"
    check "$mapping_case legacy resume $resume_mode starts" wait_ready "$legacy_next"
    check "$mapping_case legacy resume $resume_mode retains historical home" test "$(cat "$SPAWN_ARGS_LOG/${legacy_next#%}.home")" = "$tmp/legacy-account"
    check "$mapping_case legacy resume $resume_mode keeps argv semantics" recorded_args_are "$legacy_next_id" ${legacy_expected_args[@]+"${legacy_expected_args[@]}"}
  done
  # Resume the delegated interface from a caller with unrelated roles/accounts.
  # Its historical launch and its future role source remain separate.
  record_set "$legacy_probe_id" id 55555555-5555-4555-8555-555555555555
  "$B/tmux-dismiss" --from "$legacy_name" "$(pane_name "$legacy_probe")" >"$tmp/dismiss"
  TMUX_AGENTS_CODEX_HOMES="other=$tmp/other-account" "$B/tmux-spawn" --from "$named_name" --resume-id "$legacy_probe_id" -- </dev/null >"$tmp/resume"
  legacy_probe="$(find_pane_by_id "$legacy_probe_id")"
  check "$mapping_case delegated interface resumes" wait_ready "$legacy_probe"
  check "$mapping_case resumed interface retains historical override home" test "$(cat "$SPAWN_ARGS_LOG/${legacy_probe#%}.home")" = "$tmp/override-account"
  check "$mapping_case resumed interface retains delegated source" test "$(record_get "$legacy_probe_id" chain_legacy_inherited)" = "$legacy_id"
  run_from_process "$legacy_probe" "$B/tmux-spawn" --from "$(pane_name "$legacy_probe")" --role worker --name "legacy-after-resume-$mapping_case" >"$tmp/spawn"
  legacy_next="$(pane_of "codex-project-legacy-after-resume-$mapping_case")"
  check "$mapping_case resumed interface can launch future role" wait_ready "$legacy_next"
  check "$mapping_case future role after interface resume uses receiver home" test "$(cat "$SPAWN_ARGS_LOG/${legacy_next#%}.home")" = "$tmp/legacy-account"
  check "$mapping_case future role after interface resume uses receiver argv" suffix_is "$legacy_next" --model legacy-captured
done
export TMUX_AGENTS_CODEX_HOMES="extra=$tmp/account-b"
profile B >"$tmp/B.tsv"
"$B/tmux-agents-chain-profile" save B "$tmp/B.tsv" >/dev/null
"$B/tmux-agents-chain-profile" use B --from "$named_name" >"$tmp/use"
"$B/tmux-agents" mission send --from "$named_name" "$named_mission" 'Launch B followup' >"$tmp/send" 2>"$tmp/send-err"
check 'mission dispatch keeps the existing interface identity' test "$(pane_agent_id "$(pane_of "$interface_name")")" = "$interface_id"
check 'mission dispatch reports delivery to the old interface' grep -Fq "sent to $interface_name" "$tmp/send"
new_mission="$("$B/tmux-agents" mission add --from "$named_name" 'Fresh B dispatch')"
"$B/tmux-agents" mission send --from "$named_name" "$new_mission" 'Launch fresh B interface' >"$tmp/send" 2>"$tmp/send-err"
new_interface="$(pane_of "codex-project-m${new_mission#M}-interface")"
check 'fresh mission interface starts on B' wait_ready "$new_interface"
check 'fresh mission interface records B args' recorded_args_are "$(pane_agent_id "$new_interface")" --model B-interface
# Simulate an old interface and a shared daemon with stale account/role exports.
export TMUX_AGENTS_CODEX_HOMES="extra=$tmp/account-a"
export TMUX_AGENTS_CHAIN_WORKER=claude TMUX_AGENTS_CHAIN_WORKER_ARGS='--model stale'
"$B/tmux-spawn" --from "$interface_name" --role worker --name second --split "$interface_name" </dev/null >"$tmp/spawn"
second="$(pane_of codex-project-second)"
check 'same interface launches a new B worker in a split' wait_ready "$second"
check 'new worker uses B argv' suffix_is "$second" --model B-worker
check 'new worker uses B account despite stale caller mapping' test "$(cat "$SPAWN_ARGS_LOG/${second#%}.home")" = "$tmp/account-b"
second_id="$(pane_agent_id "$second")"
check 'new worker actual provenance is B' test "$(record_get "$second_id" chain_launch_profile)" = B
check 'new worker retains owner chain root' test "$(record_get "$second_id" chain_root)" = "$root_id"
check 'new worker revision differs' test "$(record_get "$second_id" chain_launch_revision)" != "$revision_a"
check 'switch keeps main process' test "$(tmux display -p -t "$named" '#{pane_pid}')" = "$main_pid"
check 'switch keeps interface process' test "$(tmux display -p -t "$interface" '#{pane_pid}')" = "$interface_pid"
check 'switch keeps first worker process' test "$(tmux display -p -t "$first" '#{pane_pid}')" = "$first_pid"
check 'switch keeps old worker argv' suffix_is "$first" --model A-worker
for row in main designer interface worker reviewer runner researcher; do
  chain_role_env "$row" env_key
  expected="--model B-$row"; [ "$row" != runner ] || expected=""
  check "B $row agent forwarded" grep -Fxq "$env_key=extra" "$SPAWN_ARGS_LOG/${second#%}.env"
  check "B $row args forwarded including empty" grep -Fxq "${env_key}_ARGS=$expected" "$SPAWN_ARGS_LOG/${second#%}.env"
done
check 'B mapping and empty argv reach Codex record' python3 - "$(record_get "$second_id" codex_preferences)" "$tmp/account-b" "$(args_file "$second")" <<'PYTEST'
import json, sys
prefs = json.loads(sys.argv[1])
assert prefs["TMUX_AGENTS_CHAIN_RUNNER_ARGS"] == "", prefs
with open(sys.argv[3], "rb") as f:
    args = f.read().split(b"\0")
assert ("shell_environment_policy.set.TMUX_AGENTS_CODEX_HOMES=" + json.dumps("extra=" + sys.argv[2])).encode() in args
PYTEST
# Explicitly selecting the current row can use its newly frozen account mapping.
for position in leading after-role; do
  explicit_command=("$B/tmux-spawn")
  if [ "$position" = leading ]; then explicit_command+=(extra --role worker)
  else explicit_command+=(--role worker extra); fi
  TMUX_AGENTS_CODEX_HOMES="unrelated=$tmp/unrelated" "${explicit_command[@]}" --from "$interface_name" --name "explicit-$position" </dev/null >"$tmp/spawn"
  explicit_pane="$(pane_of "codex-project-explicit-$position")"
  check "$position same-row explicit account starts without caller mapping" wait_ready "$explicit_pane"
  check "$position same-row explicit account keeps row args" suffix_is "$explicit_pane" --model B-worker
  check "$position same-row explicit account uses frozen B home" test "$(cat "$SPAWN_ARGS_LOG/${explicit_pane#%}.home")" = "$tmp/account-b"
done
TMUX_AGENTS_CODEX_HOMES="unrelated=$tmp/unrelated" "$B/tmux-spawn" --role worker unrelated --from "$interface_name" --name unrelated-explicit </dev/null >"$tmp/spawn" 2>"$tmp/warning"
unrelated="$(pane_of codex-project-unrelated-explicit)"
check 'different explicit account starts from caller mapping' wait_ready "$unrelated"
check 'different explicit account uses caller home' test "$(cat "$SPAWN_ARGS_LOG/${unrelated#%}.home")" = "$tmp/unrelated"
check 'different explicit account drops row args' recorded_args_are "$(pane_agent_id "$unrelated")"
for position in leading after-role; do
  invalid_command=("$B/tmux-spawn")
  if [ "$position" = leading ]; then invalid_command+=(missing-profile-xyz --role worker)
  else invalid_command+=(--role worker missing-profile-xyz); fi
  if "${invalid_command[@]}" --from "$interface_name" --name invalid-explicit </dev/null >"$tmp/spawn" 2>"$tmp/error"; then
    check "$position invalid explicit account must fail" false
  fi
  check "$position invalid explicit account explains error" grep -Fq 'missing-profile-xyz' "$tmp/error"
  check "$position invalid explicit account creates no pane" test -z "$(pane_of codex-project-invalid-explicit)"
done
# Catalog removal does not mutate the active, frozen revision.
"$B/tmux-agents-chain-profile" delete B >/dev/null
"$B/tmux-spawn" --from "$interface_name" --role runner --name frozen-empty </dev/null >"$tmp/spawn"
empty="$(pane_of codex-project-frozen-empty)"
check 'deleted active profile still launches' wait_ready "$empty"
check 'empty named args remain empty' recorded_args_are "$(pane_agent_id "$empty")"
check 'empty actual argv is known' test "$(record_get "$(pane_agent_id "$empty")" cli_args_known)" = 1
# An explicit unrelated agent keeps the caller account map; future rows stay B.
"$B/tmux-spawn" claude --from "$interface_name" --role worker --name override </dev/null >"$tmp/spawn" 2>"$tmp/warning"
override="$(pane_of claude-project-override)"
check 'different agent override launches' wait_ready "$override"
check 'different agent drops incompatible row argv' no_model "$override"
check 'override keeps unrelated caller mapping' grep -Fxq "TMUX_AGENTS_CODEX_HOMES=extra=$tmp/account-a" "$SPAWN_ARGS_LOG/${override#%}.env"
printf 'explicit args task' | "$B/tmux-spawn" --from "$interface_name" --role worker --name explicit -- --model supplied >"$tmp/spawn"
explicit="$(pane_of codex-project-explicit)"
check 'stdin task with explicit argv launches' wait_ready "$explicit"
check 'explicit args replace only this launch' recorded_args_are "$(pane_agent_id "$explicit")" --model supplied
"$B/tmux-spawn" --from "$interface_name" --role worker --name clear -- </dev/null >"$tmp/spawn"
check 'bare separator clears named row argv' wait_ready "$(pane_of codex-project-clear)"
check 'cleared argv recorded distinctly' test "$(record_get "$(pane_agent_id "$(pane_of codex-project-clear)")" cli_args_known)" = 1
check 'cleared argv is empty' recorded_args_are "$(pane_agent_id "$(pane_of codex-project-clear)")"
# Receiving owner controls --for even when caller belongs to another chain.
add_peer %0 "$interface"; add_peer "$interface" %0
"$B/tmux-spawn" --from main --for "$interface_name" --role worker --name received </dev/null >"$tmp/spawn"
received="$(pane_of codex-project-received)"
check 'for-owner named launch starts' wait_ready "$received"
check 'for-owner uses B rather than caller legacy rows' suffix_is "$received" --model B-worker
# A switch after owner lookup cannot mix the child argv, forwarding or revision.
mkdir "$tmp/barrier-bin"
real_tmux="$(command -v tmux)"
# tmux forwards the client PATH into the pane, but not arbitrary test env vars.
printf '#!/usr/bin/env bash\nCHAIN_REAL_TMUX=%q\nCHAIN_BARRIER=%q\n' "$real_tmux" "$tmp/barrier-bin" >"$tmp/barrier-bin/tmux"
cat >>"$tmp/barrier-bin/tmux" <<'BARRIER'
for arg in "$@"; do
  if [ "$arg" = codex-project-race-worker ]; then
    case "$1" in new-window|new-session)
      : >"$CHAIN_BARRIER/ready"
      for ((i=0;i<400;i++)); do
        [ ! -f "$CHAIN_BARRIER/release" ] || break
        sleep .05
      done
      [ -f "$CHAIN_BARRIER/release" ] || exit 90 ;;
    esac
  fi
done
exec "$CHAIN_REAL_TMUX" "$@"
BARRIER
chmod +x "$tmp/barrier-bin/tmux"
PATH="$tmp/barrier-bin:$PATH" \
  "$B/tmux-spawn" --from "$interface_name" --role worker --name race-worker </dev/null >"$tmp/race-out" 2>"$tmp/race-err" &
race_pid=$!
for ((attempt=0; attempt<400; attempt++)); do
  [ ! -f "$tmp/barrier-bin/ready" ] || break
  sleep .05
done
check 'concurrent spawn reaches post-selection barrier' test -f "$tmp/barrier-bin/ready"
# Preserve B solely to restore this test chain after the concurrent switch.
active_b="$(record_get "$root_id" chain_active)"
"$B/tmux-agents-chain-profile" use A --from "$named_name" >"$tmp/use"
: >"$tmp/barrier-bin/release"
wait "$race_pid" || { echo "concurrent spawn failed: $?" >&2; cat "$tmp/race-err" >&2; exit 1; }
raced="$(pane_of codex-project-race-worker)"
check 'concurrent spawn starts' wait_ready "$raced"
check 'concurrent spawn retains captured B argv' suffix_is "$raced" --model B-worker
check 'concurrent spawn retains captured B home' test "$(cat "$SPAWN_ARGS_LOG/${raced#%}.home")" = "$tmp/account-b"
check 'concurrent spawn retains captured B revision' test "$(record_get "$(pane_agent_id "$raced")" chain_launch_revision)" = "$(record_get "$second_id" chain_launch_revision)"
check 'concurrent spawn forwards captured B rows' grep -Fxq 'TMUX_AGENTS_CHAIN_MAIN_ARGS=--model B-main' "$SPAWN_ARGS_LOG/${raced#%}.env"
record_set "$root_id" chain_active "$active_b"
# Reopening keeps historical A account/argv, while future children consult B.
record_set "$interface_id" id 44444444-4444-4444-8444-444444444444
"$B/tmux-dismiss" --from "$named_name" "$interface_name" >"$tmp/dismiss"
"$B/tmux-spawn" --from "$named_name" --resume-id "$interface_id" </dev/null >"$tmp/resume"
interface="$(pane_of "$interface_name")"
check 'historical interface reopens' wait_ready "$interface"
check 'reopened interface keeps A argv' suffix_is "$interface" --model A-interface
check 'reopened interface keeps A account' test "$(cat "$SPAWN_ARGS_LOG/${interface#%}.home")" = "$tmp/account-a"
"$B/tmux-spawn" --from "$interface_name" --role worker --name after-resume </dev/null >"$tmp/spawn"
check 'resumed interface launches using live B root' wait_ready "$(pane_of codex-project-after-resume)"
check 'resumed interface child uses B argv' suffix_is "$(pane_of codex-project-after-resume)" --model B-worker
check 'resumed interface restores its role' test "$(tmux show-option -pqv -t "$interface" @role)" = interface
for resume_mode in replace clear; do
  "$B/tmux-dismiss" --from "$named_name" "$interface_name" >"$tmp/dismiss"
  resume_args=(--model resumed-override)
  [ "$resume_mode" != clear ] || resume_args=()
  "$B/tmux-spawn" --from "$named_name" --resume-id "$interface_id" -- ${resume_args[@]+"${resume_args[@]}"} </dev/null >"$tmp/resume"
  interface="$(pane_of "$interface_name")"
  check "resume $resume_mode starts historical account" wait_ready "$interface"
  check "resume $resume_mode records exact argv" recorded_args_are "$interface_id" ${resume_args[@]+"${resume_args[@]}"}
  check "resume $resume_mode argv is known" test "$(record_get "$interface_id" cli_args_known)" = 1
  check "resume $resume_mode retains historical revision" test "$(record_get "$interface_id" chain_launch_revision)" = "$revision_a"
done
# An explicit account override on resume becomes the account saved for next time.
"$B/tmux-dismiss" --from "$named_name" "$interface_name" >"$tmp/dismiss"
TMUX_AGENTS_CODEX_HOMES="other=$tmp/account-other" "$B/tmux-spawn" other --from "$named_name" --resume-id "$interface_id" </dev/null >"$tmp/resume"
interface="$(pane_of "$interface_name")"
check 'explicit resume account starts' wait_ready "$interface"
check 'explicit resume account reaches process' test "$(cat "$SPAWN_ARGS_LOG/${interface#%}.home")" = "$tmp/account-other"
"$B/tmux-dismiss" --from "$named_name" "$interface_name" >"$tmp/dismiss"
"$B/tmux-spawn" --from "$named_name" --resume-id "$interface_id" </dev/null >"$tmp/resume"
interface="$(pane_of "$interface_name")"
check 'next resume retains overridden account without caller mapping' wait_ready "$interface"
check 'saved override account reaches process' test "$(cat "$SPAWN_ARGS_LOG/${interface#%}.home")" = "$tmp/account-other"
# Selection defaults only affect start chain and preserve explicit launch flags.
"$B/tmux-agents-chain-profile" default set A >/dev/null
defaulted="$("$B/tmux-agents" start chain "$tmp/project" --target work)"
check 'defaulted chain starts' wait_ready "$defaulted"
check 'defaulted main gets actual args' recorded_args_are "$(pane_agent_id "$defaulted")" --model A-main
"$B/tmux-agents-chain-profile" default clear >/dev/null
same="$("$B/tmux-agents" start chain "$tmp/project" --target work --profile A --main extra)"
check 'same-agent launch override keeps args' wait_ready "$same"
check 'same-agent launch actual argv' recorded_args_are "$(pane_agent_id "$same")" --model A-main
changed="$("$B/tmux-agents" start chain "$tmp/project" --target work --profile A --main claude 2>"$tmp/warning")"
check 'different-agent launch override starts' wait_ready "$changed"
check 'different-agent launch clears args' recorded_args_are "$(pane_agent_id "$changed")"
profile Generic other-agent >"$tmp/generic.tsv"
PATH="$tmp/bin:$PATH" "$B/tmux-agents-chain-profile" save generic "$tmp/generic.tsv" >/dev/null
generic="$(PATH="$tmp/bin:$PATH" "$B/tmux-agents" start chain "$tmp/project" --target work --profile generic)"
check 'generic named main starts' wait_ready "$generic"
check 'generic main receives only role argv' suffix_is "$generic" --model Generic-main
# The child bash expands its own positional argument.
# shellcheck disable=SC2016
check 'generic main does not receive chain brief' bash -c '! grep -Fq "start the chain" "$1"' _ "$(args_file "$generic")"
# Failure before publication returns nonzero and leaves no bootstrap pane/record.
mkdir "$tmp/failing-bin"
for entry in "$B/"*; do [ ! -f "$entry" ] || cp "$entry" "$tmp/failing-bin/"; done
# Fail only publication's live root recheck, in either implementation. A
# publish-hook.sh next to the stub runs first with $pane set to the publishing
# root (a file, as the inner launcher does not inherit the caller's variables).
mkdir "$tmp/failing-tmux"
cat >"$tmp/failing-tmux/tmux" <<FAILTMUX
#!/bin/bash
case "\$*" in
  *'#{pane_id}	#{@agent_id}	#{@agent}	#{@role}	#{@parent}	#{pane_dead}	#{@shell}'*)
    [ ! -f "$tmp/failing-tmux/publish-hook.sh" ] || /bin/bash -c '. "\$1/lib.sh"
      for f in "\$(sessions_dir)"/a*; do
        id="\${f##*/}"
        [ "\$(record_get "\$id" chain_root)" = "\$id" ] && [ -z "\$(record_get "\$id" chain_active)" ] || continue
        pane="\$(find_pane_by_id "\$id")"
      done
      . "\$2"' _ "$B" "$tmp/failing-tmux/publish-hook.sh"
    exit 1 ;;
esac
exec $(command -v tmux) "\$@"
FAILTMUX
chmod +x "$tmp/failing-tmux/tmux"
windows_before="$(tmux list-windows -a -F '#{window_id}' | sort)"
records_before="$(find "$(sessions_dir)" -type f -name 'a*' | sort)"
if PATH="$tmp/failing-tmux:$PATH" "$tmp/failing-bin/tmux-agents-start" chain "$tmp/project" --target work --profile A >"$tmp/failed-out" 2>"$tmp/failed-err"; then
  check 'bootstrap publication must fail' false
fi
check 'bootstrap failure returns no success pane' test ! -s "$tmp/failed-out"
check 'bootstrap failure is visible' grep -Fq 'could not publish' "$tmp/failed-err"
check 'bootstrap failure removes new pane' test "$(tmux list-windows -a -F '#{window_id}' | sort)" = "$windows_before"
check 'bootstrap failure removes new record' test "$(find "$(sessions_dir)" -type f -name 'a*' | sort)" = "$records_before"
# Exercise named bootstrap synchronously from a real shell terminal, including
# catalog defaults and publication rollback with no parent rendezvous file.
python3 - "$B" "$tmp" <<'PYCURRENT'
import os
from pathlib import Path
import shlex
import subprocess
import sys
import time

bin_dir, tmp = map(Path, sys.argv[1:])
def tmux(*args):
    return subprocess.check_output(['tmux', *args], text=True).strip()
def field(pane, key):
    return tmux('display', '-p', '-t', pane, '#{' + key + '}')
def wait(predicate):
    until = time.monotonic() + 15
    while time.monotonic() < until:
        if predicate():
            return
        time.sleep(.03)
    raise AssertionError('current named launch did not complete')
def send(pane, command):
    tmux('send-keys', '-t', pane, '-l', command)
    tmux('send-keys', '-t', pane, 'Enter')
def record(identity):
    records = list((Path(os.environ['XDG_STATE_HOME']) / 'tmux-agents').rglob(identity))
    assert len(records) == 1, records
    return dict(line.split('=', 1) for line in records[0].read_text().splitlines() if '=' in line)

pane = tmux('new-window', '-d', '-P', '-F', '#{pane_id}', '-c', str(tmp))
windows = tmux('list-windows', '-a', '-F', '#{window_id}')
forward = ['env', 'PATH=' + str(tmp / 'bin') + ':' + os.environ['PATH']]
for key in ('HOME', 'XDG_CONFIG_HOME', 'XDG_STATE_HOME', 'TMUX_AGENTS_CODEX_HOMES',
            'TMUX_SPAWN_BIN', 'SPAWN_ARGS_LOG'):
    forward.append(key + '=' + os.environ[key])
status = tmp / 'current-status'
args_file = tmp / 'args' / (pane[1:] + '.args')
for mode in ('explicit', 'default', 'generic', 'failed'):
    status.unlink(missing_ok=True)
    args_file.unlink(missing_ok=True)
    if mode == 'default':
        subprocess.run([str(bin_dir / 'tmux-agents-chain-profile'), 'default', 'set', 'A'], check=True)
    launcher = (tmp / 'failing-bin' if mode == 'failed' else bin_dir) / 'tmux-agents-start'
    args = [str(launcher), 'chain', str(tmp / 'project')]
    if mode == 'failed':
        args = ['env', 'PATH=' + str(tmp / 'failing-tmux') + ':' + str(tmp / 'bin') + ':' + os.environ['PATH']] + args
    if mode != 'default':
        args += ['--profile', 'generic' if mode == 'generic' else 'A']
    # Registration happens before publication. Rollback removes session records
    # immediately, while the next registry snapshot prunes stale pane IDs.
    records_before = sorted(str(p) for p in Path(os.environ['XDG_STATE_HOME']).rglob('sessions/a*') if p.is_file())
    send(pane, shlex.join(forward + args) + '; echo $? > ' + shlex.quote(str(status)))
    if mode == 'failed':
        wait(status.exists)
        assert status.read_text().strip() != '0'
        assert not args_file.exists(), 'agent launched despite failed publication'
        assert not field(pane, '@agent_id') and not field(pane, '@agent')
        assert records_before == sorted(str(p) for p in Path(os.environ['XDG_STATE_HOME']).rglob('sessions/a*') if p.is_file())
        screen = tmux('capture-pane', '-p', '-S', '-', '-t', pane)
        assert 'could not publish chain profile' in screen
    else:
        wait(lambda: args_file.exists() and field(pane, '@tracked') != '')
        identity = field(pane, '@agent_id')
        row = record(identity)
        selected = 'generic' if mode == 'generic' else 'A'
        assert row['chain_launch_profile'] == selected and row['chain_root'] == identity
        assert row['chain_launch_revision'] and row['chain_active']
        argv = args_file.read_bytes().split(b'\0')[:-1]
        if mode == 'generic':
            assert argv == [b'--model', b'Generic-main'], argv
            assert field(pane, '@tracked') == '0'
        else:
            assert argv[-3:-1] == [b'--model', b'A-main'], argv
            assert argv[-1].startswith(b'start the chain.')
            actual_home = (tmp / 'args' / (pane[1:] + '.home')).read_text()
            assert Path(actual_home).resolve() == (tmp / 'account-a').resolve(), actual_home
        assert field(pane, '@agent').startswith(('other-agent-project-main', 'codex-project-main'))
        tmux('send-keys', '-t', pane, 'C-d')
        wait(status.exists)
        assert status.read_text().strip() == '0'
        assert record(identity)['closed']
    assert tmux('list-windows', '-a', '-F', '#{window_id}') == windows
    assert field(pane, '@resume_shell') == '1'
    if mode == 'default':
        subprocess.run([str(bin_dir / 'tmux-agents-chain-profile'), 'default', 'clear'], check=True)
    print('ok    current-pane named profile', mode)
PYCURRENT
# Deterministic identity replacements exercise both check/claim and the
# parent bootstrap failure cleanup without touching a production server.
python3 - "$B" "$tmp" <<'PYRACES'
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
import time

bin_dir, tmp = map(Path, sys.argv[1:])
def tmux(*args):
    return subprocess.check_output(['tmux', *args], text=True).strip()
def wait(predicate):
    until = time.monotonic() + 15
    while time.monotonic() < until:
        if predicate():
            return
        time.sleep(.03)
    raise AssertionError(('identity race did not finish', tmux('capture-pane', '-p', '-J', '-S', '-', '-t', pane)))
def send(pane, command):
    tmux('send-keys', '-t', pane, '-l', command)
    tmux('send-keys', '-t', pane, 'Enter')

replacement = 'a111111111111'
for mode in ('claim', 'window'):
    copied = tmp / ('race-' + mode)
    shutil.copytree(bin_dir, copied)
    observed = tmp / ('race-' + mode + '.options')
    record_copy = tmp / ('race-' + mode + '.record')
    hook = r'''tmux set-option -p -t "$pane" @agent_id a111111111111
  tmux set-option -p -t "$pane" @agent replacement-agent
  record_set a111111111111 name replacement-agent
  record_set a111111111111 kind codex
  record_set a111111111111 id replacement-session
  tmux show-options -p -t "$pane" > "$M100_RACE_OPTIONS"
  cp "$(sessions_dir)/a111111111111" "$M100_RACE_RECORD"
'''
    hook = hook.replace('"$M100_RACE_OPTIONS"', shlex.quote(str(observed)))
    hook = hook.replace('"$M100_RACE_RECORD"', shlex.quote(str(record_copy)))
    if mode == 'claim':
        library = copied / 'lib.sh'
        library.write_text(library.read_text().replace('format_given_name() {', 'original_format_given_name() {') +
                           '\nformat_given_name() {\n  ' + hook + '  original_format_given_name "$@"\n}\n')
    environment = dict(os.environ, M100_RACE_OPTIONS=str(observed), M100_RACE_RECORD=str(record_copy))
    if mode == 'window':
        (tmp / 'failing-tmux' / 'publish-hook.sh').write_text(hook)
        environment.update(PATH=str(tmp / 'failing-tmux') + ':' + os.environ['PATH'])
    if mode == 'window':
        result = subprocess.run([str(copied / 'tmux-agents-start'), 'chain', str(tmp / 'project'),
                                 '--profile', 'A', '--target', 'work'], env=environment, capture_output=True)
        assert result.returncode != 0 and not result.stdout, result
        panes = tmux('list-panes', '-a', '-F', '#{pane_id} #{@agent_id}').splitlines()
        matches = [line.split()[0] for line in panes if line.endswith(' ' + replacement)]
        assert len(matches) == 1, ('replacement pane was removed', panes)
        pane = matches[0]
    else:
        pane = tmux('new-window', '-d', '-P', '-F', '#{pane_id}', '-c', str(tmp))
        status = tmp / 'claim-status'
        forward = ['env']
        for key in ('HOME', 'XDG_CONFIG_HOME', 'XDG_STATE_HOME', 'TMUX_AGENTS_CODEX_HOMES',
                    'TMUX_SPAWN_BIN', 'SPAWN_ARGS_LOG', 'M100_RACE_OPTIONS', 'M100_RACE_RECORD'):
            forward.append(key + '=' + environment[key])
        command_file = tmp / 'claim-command.sh'
        command_file.write_text(shlex.join(forward + [str(copied / 'tmux-agents-start'), 'chain', str(tmp / 'project'),
                                                     '--profile', 'A']) + '; echo $? > ' + shlex.quote(str(status)) + '\n')
        send(pane, shlex.join(['/bin/bash', str(command_file)]))
        wait(status.exists)
        assert status.read_text().strip() != '0'
    assert tmux('show-options', '-p', '-t', pane) == observed.read_text().strip(), mode
    records = list(Path(os.environ['XDG_STATE_HOME']).rglob(replacement))
    assert len(records) == 1 and records[0].read_bytes() == record_copy.read_bytes(), mode
    assert not (tmp / 'args' / (pane[1:] + '.args')).exists(), mode
    records[0].unlink()
    (tmp / 'failing-tmux' / 'publish-hook.sh').unlink(missing_ok=True)
    tmux('kill-pane', '-t', pane)
    print('ok    replacement identity and record survive', mode)
PYRACES
active_before="$(record_get "$root_id" chain_active)"
record_set "$root_id" chain_active invalid-blob
if "$B/tmux-spawn" --from "$named_name" --role worker --name invalid-active </dev/null >"$tmp/failed-out" 2>"$tmp/failed-err"; then
  check 'malformed active profile must fail new role launch' false
fi
check 'malformed active selection creates no pane' test -z "$(pane_of codex-project-invalid-active)"
record_set "$root_id" chain_active "$active_before"
for bad in duplicate missing; do
  bad_args=(--profile A --profile A)
  [ "$bad" != missing ] || bad_args=(--profile)
  if "$B/tmux-agents" start chain "$tmp/project" --target work "${bad_args[@]}" >"$tmp/failed-out" 2>"$tmp/failed-err"; then
    check "$bad profile must fail" false
  fi
  check "$bad profile returns no success pane" test ! -s "$tmp/failed-out"
done

[ "$fail" -eq 0 ] && echo "all $count passed" || echo 'some failed'
exit "$fail"
