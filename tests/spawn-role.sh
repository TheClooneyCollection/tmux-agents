#!/usr/bin/env bash
# Role selection supplies agent, literal CLI args and names, preserved on resume.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
B="$here/bin"
sock="tmux-agents-spawn-role-$$"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-agents-spawn-role.XXXXXX")"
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
printf 'SPAWN STUB READY %s\n' "${0##*/}"
exec cat >>"$SPAWN_ARGS_LOG/${TMUX_PANE#%}.input"
STUB
  chmod +x "$tmp/bin/$kind"
done
. "$here/tests/helpers/chain-environment.sh"
export TMUX_SPAWN_BIN="$tmp/bin" SPAWN_ARGS_LOG="$tmp/args"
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
spawn_agent() { local kind="$1"; shift; "$B/tmux-spawn" "$kind" --from main "$@"; }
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
# A supplied task follows the CLI options as one request argument.
actual = [arg for arg in actual if not arg.startswith(b"[request from ")]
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

# Assert the delivered request body, independently of CLI flag placement.
# Invoked indirectly by check().
# shellcheck disable=SC2329
body_starts() {
  local pane="$1" expected="$2"
  python3 - "$(args_file "$pane")" "$expected" <<'PYBODY'
import pathlib, sys
args = pathlib.Path(sys.argv[1]).read_bytes().split(b"\0")
requests = [arg.decode() for arg in args if arg.startswith(b"[request from ")]
assert len(requests) == 1, requests
body = requests[0].split("\n", 1)[1]
assert body.startswith(sys.argv[2] + "\n"), (body, sys.argv[2])
PYBODY
}
# Invoked indirectly by check().
# shellcheck disable=SC2329
no_preamble() { ! grep -Fq 'Load agent-chain.' "$(args_file "$1")"; }
# Wait for this particular forwarded brief, not a count of queue files.
# Invoked indirectly by check().
# shellcheck disable=SC2329
owner_received() {
  local pane="$1" expected="$2"
  python3 - "$SPAWN_ARGS_LOG/${pane#%}.input" "$expected" <<'PYOWNER'
import pathlib, sys, time
path = pathlib.Path(sys.argv[1])
deadline = time.monotonic() + 5
actual = ""
while time.monotonic() < deadline:
    actual = path.read_text() if path.exists() else ""
    if sys.argv[2] in actual:
        break
    time.sleep(0.05)
else:
    raise AssertionError((actual, sys.argv[2]))
PYOWNER
}
interface_line="[interface] Load agent-chain. Dispatch, don't implement: spawn helpers with tmux-spawn --role ROLE: a worker per part, each in its own worktree; reviewer and runners as the project's gates require. Never commit directly on main. No pane prose; report only via tmux-agent-report or tmux-ask. End your turn immediately after dispatch."
role_spawn --role interface --name empty-interface
empty_interface="$(pane_of claude-project-empty-interface)"
check 'empty interface starts' wait_ready "$empty_interface"
check 'empty interface gets no preamble' no_preamble "$empty_interface"
role_spawn --role interface --name exact-interface --exact 'Dispatch this plan'
exact_interface="$(pane_of exact-interface)"
check 'exact interface starts' wait_ready "$exact_interface"
check 'explicit exact name retains interface preamble without mission' body_starts "$exact_interface" "$interface_line"$'\n''Dispatch this plan'
printf 'Dispatch file plan\n' >"$tmp/interface-task"
role_spawn --role interface --name file-interface --message-file "$tmp/interface-task"
file_interface="$(pane_of claude-project-file-interface)"
check 'interface with message file starts' wait_ready "$file_interface"
check 'message file receives interface preamble' body_starts "$file_interface" "$interface_line"$'\n''Dispatch file plan'
role_spawn --role interface --name forwarded-interface --for exact-interface 'Dispatch forwarded plan'
forwarded_interface="$(pane_of claude-project-forwarded-interface)"
check 'forwarded interface starts' wait_ready "$forwarded_interface"
check 'forwarded interface starts without a preamble or task' no_preamble "$forwarded_interface"
check 'owner receives preamble under brief heading' owner_received "$exact_interface" "My brief for it:"$'\n'"$interface_line"$'\n''Dispatch forwarded plan'

role_spawn --role runner
check 'default resolution printed separately' grep -Fxq 'role=runner agent=claude args="--model haiku" source=default' "$tmp/spawn"
runner="$(pane_of claude-project-runner)"
check 'runner starts Claude stub' wait_ready "$runner"
check 'runner pane role' test "$(tmux show-options -pqv -t "$runner" @role)" = runner
check 'runner default model reaches argv' suffix_is "$runner" --model haiku
runner_id="$(pane_agent_id "$runner")"
check 'runner effective args are saved' recorded_args_are "$runner_id" --model haiku
"$B/tmux-dismiss" --from main claude-project-runner >"$tmp/dismiss"
"$B/tmux-spawn" --from main --resume-id "$runner_id" </dev/null >"$tmp/resume"
runner="$(pane_of claude-project-runner)"
check 'role agent resumes' wait_ready "$runner"
check 'resume preserves role args' suffix_is "$runner" --model haiku

role_spawn --role reviewer
reviewer="$(pane_of claude-project-reviewer)"
check 'reviewer starts Claude stub' wait_ready "$reviewer"
check 'reviewer uses default model' no_model "$reviewer"
role_spawn --role secondary 'Dispatch alias plan'
interface="$(pane_of claude-project-interface)"
check 'secondary alias uses interface name' wait_ready "$interface"
check 'secondary pane role canonicalized' test "$(tmux show-options -pqv -t "$interface" @role)" = interface
check 'secondary gets interface preamble' body_starts "$interface" "$interface_line"$'\n''Dispatch alias plan'
check 'secondary alias uses interface args' suffix_is "$interface" --model sonnet

spawn_agent codex --role runner --name different </dev/null >"$tmp/spawn" 2>"$tmp/warning"
check 'positional override explains dropped args' grep -Fxq 'tmux-spawn: warning: codex overrides role runner; role args dropped (pass -- ARGS to supply them)' "$tmp/warning"
check 'positional resolution' grep -Fxq 'role=runner agent=codex args="" source=positional' "$tmp/spawn"
different="$(pane_of codex-project-different)"
check 'positional agent overrides role' wait_ready "$different"
check 'different positional agent drops role args' no_model "$different"
spawn_agent claude --role runner --name same </dev/null >"$tmp/spawn"
same="$(pane_of claude-project-same)"
check 'same positional agent starts' wait_ready "$same"
check 'same positional agent keeps role args' suffix_is "$same" --model haiku

role_spawn --role runner --name replaced -- --model x
replaced="$(pane_of claude-project-replaced)"
check 'explicit name overrides role name' wait_ready "$replaced"
check 'explicit CLI args replace role args' suffix_is "$replaced" --model x
check 'only replacement args are saved' recorded_args_are "$(pane_agent_id "$replaced")" --model x
role_spawn --role runner --name cleared --
cleared="$(pane_of claude-project-cleared)"
check 'bare separator starts agent' wait_ready "$cleared"
check 'bare separator clears role args' no_model "$cleared"
check 'empty effective args are saved' recorded_args_are "$(pane_agent_id "$cleared")"

# Exercise a real override before the option tests change runner to Codex.
# Keep unrelated stderr visible without treating it as a dropped-args warning.
role_spawn --role runner codex --name after-role -- --model supplied 2>"$tmp/after-role.err" \
  || { cat "$tmp/after-role.err" >&2; exit 1; }
cat "$tmp/after-role.err" >&2
check 'explicit args suppress dropped-args warning' awk '/role args dropped/ {exit 1}' "$tmp/after-role.err"
after_role="$(pane_of codex-project-after-role)"
check 'agent after role starts' wait_ready "$after_role"
check 'replacement args survive override' suffix_is "$after_role" --model supplied

tmux set-option -g @tmux_agents_chain_runner codex
role_spawn --role runner --name option-agent
option_agent="$(pane_of codex-project-option-agent)"
check 'role agent option selects Codex' wait_ready "$option_agent"
check 'overridden role agent drops default model' no_model "$option_agent"
tmux set-option -g @tmux_agents_chain_runner_args '--model option-model'
role_spawn --role runner --name option-args
option_args="$(pane_of codex-project-option-args)"
check 'role args option starts' wait_ready "$option_args"
check 'role args option reaches stub' suffix_is "$option_args" --model option-model

# Role defaults compose with the existing member, split, task and owner paths.
printf 'role task from file\n' >"$tmp/task"
role_spawn --role reviewer --name member --member --split main --message-file "$tmp/task"
member_pane="$(pane_of claude-project-member)"
check 'role member split starts' wait_ready "$member_pane"
check 'role member marker' test "$(tmux show-options -pqv -t "$member_pane" @member)" = 1
check 'role message-file reaches prompt' grep -Fq 'role task from file' "$(args_file "$member_pane")"
role_spawn --role reviewer --name owned --for claude-project-member
owned="$(pane_of claude-project-owned)"
check 'role with --for starts' wait_ready "$owned"
check 'role with --for keeps owner' test "$(tmux show-options -pqv -t "$owned" @parent)" = "$member_pane"

check 'PATH command after role requires quoted task' rejects_with 'quote the task text' --role worker git rebase onto main
check 'unknown word after role requires quoted task' rejects_with 'quote the task text' --role worker please inspect code
worker_dir="$(mission_directory "$tmp/project")"
mkdir -p "$worker_dir"
role_spawn --role worker --name quoted-task 'git rebase onto main'
quoted="$(pane_of codex-project-quoted-task)"
check 'quoted task retains configured worker' wait_ready "$quoted"
check 'worker task remains unchanged' body_starts "$quoted" 'git rebase onto main'
check 'Codex worker gets only its project mission directory' python3 - "$(args_file "$quoted")" "$worker_dir" <<'PYDIR'
import os, pathlib, sys
args = pathlib.Path(sys.argv[1]).read_bytes().split(b"\0")
roots = [args[i+1] for i, arg in enumerate(args) if arg == b"--add-dir"]
assert roots == [os.fsencode(sys.argv[2])], roots
PYDIR
check 'worker gets no preamble' no_preamble "$quoted"
check 'quoted command text reaches agent prompt' grep -Fq 'git rebase onto main' "$(args_file "$quoted")"
TMUX_AGENTS_CODEX_HOMES="extra=$tmp/profile" role_spawn --role worker extra --name role-profile
check 'profile after role remains supported' wait_ready "$(pane_of codex-project-role-profile)"

tmux set-option -p -t %0 @role main
record_set "$(pane_agent_id %0)" kind claude
"$B/tmux-spawn" --from main --name plain 'Plain task' </dev/null >"$tmp/spawn" 2>"$tmp/warning"
plain="$(pane_of claude-project-plain)"
check 'plain spawn starts' wait_ready "$plain"
check 'no-role task remains unchanged' body_starts "$plain" 'Plain task'
check 'no-role task gets no preamble' no_preamble "$plain"
check 'plain chain warning' grep -Fxq 'tmux-spawn: no --role; inheriting claude. Use --role ROLE to follow chain-config (or --plain to silence)' "$tmp/warning"
check 'plain resolution' grep -Fxq 'role=none agent=claude args="" source=inherited' "$tmp/spawn"
"$B/tmux-spawn" --from main --plain --name quiet </dev/null >"$tmp/spawn" 2>"$tmp/warning"
check 'plain flag silences warning' test ! -s "$tmp/warning"
check 'quiet spawn starts' wait_ready "$(pane_of claude-project-quiet)"

export TMUX_AGENTS_CHAIN_RUNNER=claude TMUX_AGENTS_CHAIN_RUNNER_ARGS='--model snapshot'
role_spawn --role runner --name snapshot
snapshot="$(pane_of claude-project-snapshot)"
check 'snapshot spawn starts' wait_ready "$snapshot"
check 'snapshot args beat changed option' suffix_is "$snapshot" --model snapshot
check 'snapshot resolution' grep -Fxq 'role=runner agent=claude args="--model snapshot" source=chain' "$tmp/spawn"
check 'snapshot agent forwarded' grep -Fxq 'TMUX_AGENTS_CHAIN_RUNNER=claude' "$SPAWN_ARGS_LOG/${snapshot#%}.env"
check 'snapshot args forwarded' grep -Fxq 'TMUX_AGENTS_CHAIN_RUNNER_ARGS=--model snapshot' "$SPAWN_ARGS_LOG/${snapshot#%}.env"
export TMUX_AGENTS_CHAIN_RUNNER_ARGS=''
role_spawn --role runner --name snapshot-empty --split main
snapshot_empty="$(pane_of claude-project-snapshot-empty)"
check 'empty snapshot split starts' wait_ready "$snapshot_empty"
check 'empty snapshot args suppress option and default' no_model "$snapshot_empty"
unset TMUX_AGENTS_CHAIN_RUNNER TMUX_AGENTS_CHAIN_RUNNER_ARGS

mission_id="$("$B/tmux-agents" mission add --from main 'Spawn mission')"
mission_name="m${mission_id#M}"
mission_line="[$mission_id interface] Load agent-chain. Dispatch, don't implement: spawn helpers with tmux-spawn --role ROLE --mission $mission_id: a worker per part, each in its own worktree; reviewer and runners as the project's gates require. Never commit directly on main. No pane prose; report only via tmux-agent-report or tmux-ask. End your turn immediately after dispatch."
role_spawn --role interface --mission "$mission_id" --name mission-preamble "[$mission_id task] Dispatch mission plan"
mission_interface="$(pane_of claude-project-mission-preamble)"
check 'mission interface starts' wait_ready "$mission_interface"
check 'mission preamble is first body line even with existing mission tag' body_starts "$mission_interface" "$mission_line"$'\n'"[$mission_id task] Dispatch mission plan"

# A hand-written child record verifies ID consumers independently of allocation.
mission_dir="$(mission_directory)"
cat >"$mission_dir/M85-1.mission" <<'RECORD'
id=M85-1
title=Continuation
owner=main
status=active
created=1
updated=1
RECORD
role_spawn --role worker --mission M85-1
child_name=codex-project-m85-1-worker
child_pane="$(pane_of "$child_name")"
check 'continuation worker starts with full mission ID in name' wait_ready "$child_pane"
check 'continuation pane retains mission ID' test "$(tmux show-options -pqv -t "$child_pane" @mission)" = M85-1
check 'continuation record retains mission ID' test "$(record_get "$(pane_agent_id "$child_pane")" mission)" = M85-1
"$B/tmux-agent-report" --from "$child_name" 'Continuation progress' >"$tmp/report"
check 'continuation report inherits its mission' grep -Fq 'Continuation progress' "$mission_dir/M85-1.log"
"$B/tmux-ask" --from main --mission M85-1 "$child_name" 'Continuation request' >"$tmp/ask"
check 'continuation request retains label in delivery' owner_received "$child_pane" '[M85-1 Continuation] Continuation request'
check 'continuation request is logged' grep -Fq '[M85-1 Continuation] Continuation request' "$mission_dir/M85-1.log"
"$B/tmux-ask" --from "$child_name" --reply --mission M85-1 main 'Continuation reply' >"$tmp/reply"
check 'continuation reply is logged' grep -Fq '[M85-1 Continuation] Continuation reply' "$mission_dir/M85-1.log"
"$B/tmux-agents-status" --from main >"$tmp/status"
check 'status includes continuation ID' grep -Fq M85-1 "$tmp/status"

# Exceeding a child mission's lifetime helper limit warns without blocking.
# Its first worker above has already contributed one helper.
tmux set-option -g @tmux_agents_interface_limit 3
limit_interface=claude-project-mission-preamble
"$B/tmux-spawn" --from "$limit_interface" --role worker --mission M85-1 --name below-limit </dev/null >"$tmp/spawn" 2>"$tmp/warning"
check 'below-limit helper starts' wait_ready "$(pane_of codex-project-below-limit)"
check 'below-limit spawn is quiet' test ! -s "$tmp/warning"
"$B/tmux-spawn" --from "$limit_interface" --role worker --mission M85-1 --name at-limit </dev/null >"$tmp/spawn" 2>"$tmp/warning"
check 'at-limit helper starts' wait_ready "$(pane_of codex-project-at-limit)"
check 'at-limit spawn is quiet' test ! -s "$tmp/warning"
"$B/tmux-notes" --from main --all >"$tmp/notes"
check 'at or below limit sends no helper warning note' test -z "$(grep 'helpers .*after spawning' "$tmp/notes" || true)"
check 'at or below limit logs no helper warning' test -z "$(grep 'helpers .*after spawning' "$mission_dir/M85-1.log" || true)"
tmux set-option -p -t "$mission_interface" @mission M85-1
main_state="$(tmux show-option -pqv -t %0 @state)"
"$B/tmux-spawn" --from "$limit_interface" --role worker --mission M85-1 --name over-limit </dev/null >"$tmp/spawn" 2>"$tmp/warning"
check 'over-limit spawn still starts' wait_ready "$(pane_of codex-project-over-limit)"
warning='M85-1: helpers 4/3 after spawning codex-project-over-limit. Ask main to send follow-ups via mission send so a sub-mission takes over.'
check 'over-limit warning includes count and next action' grep -Fxq "tmux-spawn: warning: $warning" "$tmp/warning"
check 'over-limit warning is a note log' grep -Fq "$(printf '\tnote\t%s' "$warning")" "$mission_dir/M85-1.log"
check 'over-limit warning logs exactly once' test "$(grep -Fc "$warning" "$mission_dir/M85-1.log")" = 1
"$B/tmux-notes" --from main --all >"$tmp/notes"
check 'parent main receives quiet warning' grep -Fq "$warning" "$tmp/notes"
check 'quiet warning does not change main state' test "$(tmux show-option -pqv -t %0 @state)" = "$main_state"
"$B/tmux-spawn" --from "$limit_interface" --role interface --mission M85-1 --name over-interface </dev/null >"$tmp/spawn" 2>"$tmp/warning"
check 'over-limit interface starts' wait_ready "$(pane_of claude-project-over-interface)"
check 'over-limit interface never warns' test ! -s "$tmp/warning"
check 'warning logs and interfaces do not count as helpers' test "$(python3 -S "$B/tmux_agents_mission.py" usage "$mission_dir/M85-1.log")" = '4 3'
# If parent metadata is absent, use the project main name via existing peers.
tmux set-option -p -t "$mission_interface" -u @parent
tmux set-option -p -t %0 @agent project-main
"$B/tmux-spawn" --from "$limit_interface" --role worker --mission M85-1 --name fallback-limit </dev/null >"$tmp/spawn" 2>"$tmp/warning"
check 'fallback spawn starts' wait_ready "$(pane_of codex-project-fallback-limit)"
"$B/tmux-notes" --from project-main --all >"$tmp/notes"
check 'project main receives fallback note' grep -Fq 'M85-1: helpers 5/3 after spawning codex-project-fallback-limit.' "$tmp/notes"
tmux set-option -p -t %0 @agent main
"$B/tmux-spawn" --from "$limit_interface" --plain --mission M85-1 --name unavailable-main </dev/null >"$tmp/spawn" 2>"$tmp/warning"
check 'unroled over-limit helper survives missing main' wait_ready "$(pane_of claude-project-unavailable-main)"
check 'unroled helper also warns' grep -Fq 'helpers 6/3 after spawning claude-project-unavailable-main.' "$tmp/warning"
check 'unavailable main is reported without failing spawn' grep -Fq 'could not quietly notify project-main' "$tmp/warning"
tmux set-option -p -t "$mission_interface" @parent %0
# Acquire the mission lock at the first git call after the membership log
# (the warning path's mission_directory), in either implementation. Keep it
# held through the warning log's real retry timeout.
export SPAWN_REAL_GIT
SPAWN_REAL_GIT="$(command -v git)"
# The child may run git with the stub PATH too.
tmux set-environment -g SPAWN_REAL_GIT "$SPAWN_REAL_GIT"
cat >"$tmp/bin/git" <<'STUB'
#!/bin/sh
if [ -n "${SPAWN_WARNING_LOCK:-}" ] &&
   grep -Fq 'spawned codex-project-locked-warning (worker)' "$SPAWN_WARNING_LOG" 2>/dev/null; then
  mkdir "$SPAWN_WARNING_LOCK" 2>/dev/null || true
fi
exec "$SPAWN_REAL_GIT" "$@"
STUB
chmod +x "$tmp/bin/git"
PATH="$tmp/bin:$PATH" SPAWN_WARNING_LOCK="$mission_dir/.lock" SPAWN_WARNING_LOG="$mission_dir/M85-1.log" \
  "$B/tmux-spawn" --from main --role worker --mission M85-1 --name locked-warning --for "$limit_interface" </dev/null >"$tmp/spawn" 2>"$tmp/warning" \
    || { cat "$tmp/warning"; exit 1; }
check 'warning log was held beyond its retry window' grep -Fq 'mission directory locked after retries' "$tmp/warning"
check 'failed warning log is explicitly reported' grep -Fq 'could not log helper limit warning for M85-1' "$tmp/warning"
check 'locked warning still prints usage' grep -Fq 'helpers 7/3 after spawning codex-project-locked-warning.' "$tmp/warning"
check 'for-owner spawn succeeds despite warning log failure' grep -Fq 'as codex-project-locked-warning for claude-project-mission-preamble' "$tmp/spawn"
check 'child passed its gate while warning log lock remains held' wait_ready "$(pane_of codex-project-locked-warning)"
check 'warning test retained the lock' test -d "$mission_dir/.lock"
rmdir "$mission_dir/.lock"
rm "$tmp/bin/git"
tmux set-option -gu @tmux_agents_interface_limit

# Mission work keeps names distinct from reusable role labels and preserves
# the owner while designers/interfaces/workers/reviewers/runners join the mission.
role_spawn --role designer --mission "$mission_id"
check 'mission keeps designer role name' wait_ready "$(pane_of "claude-project-$mission_name-designer")"
"$B/tmux-agents" mission show --from main "$mission_id" >"$tmp/mission"
check 'designer preserves mission ownership' grep -Fxq 'owner=main' "$tmp/mission"
check 'designer carries mission tag' test "$(tmux show-options -pqv -t "$(pane_of "claude-project-$mission_name-designer")" @mission)" = "$mission_id"
role_spawn --role secondary --member --mission "$mission_id"
mission_owner="claude-project-$mission_name-interface"
check 'mission keeps canonical interface role name' wait_ready "$(pane_of "$mission_owner")"
"$B/tmux-agents" mission show --from main "$mission_id" >"$tmp/mission"
check 'interface preserves mission ownership' grep -Fxq 'owner=main' "$tmp/mission"
check 'interface carries mission tag' test "$(tmux show-options -pqv -t "$(pane_of "$mission_owner")" @mission)" = "$mission_id"
role_spawn --role worker --mission "$mission_id"
check 'worker uses mission name' wait_ready "$(pane_of "codex-project-$mission_name-worker")"
mission_worker="$(pane_of "codex-project-$mission_name-worker")"
check 'worker carries mission tag' test "$(tmux show-options -pqv -t "$mission_worker" @mission)" = "$mission_id"
check 'worker record preserves mission tag' test "$(record_get "$(pane_agent_id "$mission_worker")" mission)" = "$mission_id"
TMUX_AGENTS_NAME_FORMAT=exact role_spawn --role worker --mission "$mission_id"
check 'implicit mission name keeps prefix and collision suffix' wait_ready "$(pane_of "codex-project-$mission_name-worker-2")"
role_spawn --role reviewer --name mission-review --mission "$mission_id"
check 'explicit name overrides mission default' wait_ready "$(pane_of claude-project-mission-review)"
role_spawn --role runner --mission "$mission_id"
check 'runner uses mission name' wait_ready "$(pane_of "codex-project-$mission_name-runner")"
check 'runner carries mission tag' test "$(tmux show-options -pqv -t "$(pane_of "codex-project-$mission_name-runner")" @mission)" = "$mission_id"
role_spawn --role researcher --mission "$mission_id" --name exact-mission --exact 2>"$tmp/warning"
check 'default helper limit warns on sixth helper' grep -Fq "helpers 6/5 after spawning exact-mission." "$tmp/warning"
check 'exact name overrides mission default' wait_ready "$(pane_of exact-mission)"
"$B/tmux-agents" mission show --from main "$mission_id" --log 20 >"$tmp/mission"
check 'helper roles preserve mission ownership' grep -Fxq 'owner=main' "$tmp/mission"
check 'helper spawn still logs canonical role' grep -Fq 'spawned claude-project-mission-review (reviewer)' "$tmp/mission"
"$B/tmux-spawn" --help >"$tmp/help"
check 'help shows continuation mission naming' grep -Fq 'kind-project-m85-1-role' "$tmp/help"
check 'help explains mission tag and preserved ownership' grep -Fq 'tag the agent for the mission; keep its existing owner' "$tmp/help"
# The saved tag survives reopening the same stub conversation.
designer_name="claude-project-$mission_name-designer"
designer_id="$(pane_agent_id "$(pane_of "$designer_name")")"
"$B/tmux-dismiss" --from main "$designer_name" >"$tmp/dismiss"
"$B/tmux-spawn" --from main --resume-id "$designer_id" </dev/null >"$tmp/resume"
check 'mission designer resumes' wait_ready "$(pane_of "$designer_name")"
check 'resume restores mission tag' test "$(tmux show-options -pqv -t "$(pane_of "$designer_name")" @mission)" = "$mission_id"
# No-role --mission also preserves ownership. After
# dismissal, the next mission gets its own label rather than the old owner.
old_mission="$("$B/tmux-agents" mission add --from main 'Old mission')"
spawn_agent codex --mission "$old_mission" </dev/null >"$tmp/spawn"
old_name="codex-project-m${old_mission#M}"
check 'unroled mission agent starts' wait_ready "$(pane_of "$old_name")"
"$B/tmux-agents" mission show --from main "$old_mission" >"$tmp/mission"
check 'unroled mission preserves ownership' grep -Fxq 'owner=main' "$tmp/mission"
check 'unroled agent carries mission tag' test "$(tmux show-options -pqv -t "$(pane_of "$old_name")" @mission)" = "$old_mission"
"$B/tmux-agents" mission 'done' --from main "$old_mission" 'Old work shipped'
"$B/tmux-dismiss" --from main "$old_name" >"$tmp/dismiss"
new_mission="$("$B/tmux-agents" mission add --from main 'New mission')"
spawn_agent codex --mission "$new_mission" </dev/null >"$tmp/spawn"
new_name="codex-project-m${new_mission#M}"
check 'new mission cannot reuse dismissed owner name' wait_ready "$(pane_of "$new_name")"
check 'old mission name stays absent' test -z "$(pane_of "$old_name")"
"$B/tmux-agents" mission show --from main "$old_mission" >"$tmp/mission"
check 'completed mission keeps its original owner' grep -Fxq 'owner=main' "$tmp/mission"
# A headless test server has no client: --open still creates the helper and
# surfaces the open command's precise error instead of silently ignoring it.
check 'open surfaces missing client' rejects_with 'no client showing the session' --role reviewer --name open-request --open
check 'open failure retains spawned agent' wait_ready "$(pane_of claude-project-open-request)"
check 'unknown mission rejected'  rejects_with 'unknown mission ID' --role runner --mission M999999 --name invalid-mission
check 'invalid mission creates no pane' test -z "$(pane_of claude-project-invalid-mission)"

check 'main role rejected' rejects_with 'main is started by the user, not spawned' --role main
check 'unknown role rejected' rejects_with "unknown chain role 'mystery'" --role mystery
check 'missing role rejected' rejects_with '--role needs a role' --role
for incompatible in --resume --resume-id; do
  check "$incompatible rejects role" rejects_with '--role is only for new agents' --role runner "$incompatible" missing
done
for incompatible in --here --list-closed; do
  check "$incompatible rejects role" rejects_with '--role is only for new agents' --role runner "$incompatible"
done

check "no interactive picker" test ! -e "$tmp/no-picker/called"
[ "$fail" -eq 0 ] && echo "all $count passed" || echo 'some failed'
exit "$fail"
