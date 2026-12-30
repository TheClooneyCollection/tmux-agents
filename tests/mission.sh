#!/usr/bin/env bash
# Mission CRUD, dispatch, helper limits, sub-missions, literal records and locks.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-mission.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT
export XDG_STATE_HOME="$tmp/state"
mkdir -p "$tmp/project/sub" "$tmp/stubs"
# These commands must never run during filesystem-only mission operations.
for name in codex claude; do
  cat > "$tmp/stubs/$name" <<'STUB'
#!/bin/sh
printf 'unexpected process: %s %s\n' "$0" "$*" >> "$MISSION_CALLS"
exit 1
STUB
  chmod +x "$tmp/stubs/$name"
done
# Read-only tmux boundary; these fixtures never contact a server.
cat > "$tmp/stubs/tmux" <<'STUB'
#!/bin/sh
case "$*" in
  'show-option -gqv @tmux_agents_interface_limit')
    [ -n "${MISSION_LIMIT:-}" ] || exit 1
    printf '%s\n' "$MISSION_LIMIT" ;;
  'list-panes -a -F #{pane_id} #{@agent}')
    [ -z "${MISSION_LIVE:-}" ] || printf '%%99 %s\n' "$MISSION_LIVE" ;;
  'show-option -pqv -t %99 @role') printf '%s\n' "${MISSION_ROLE:-interface}" ;;
  'display-message -p -t %99 #{pane_dead}') printf '%s\n' "${MISSION_DEAD:-0}" ;;
  *) printf 'unexpected process: %s %s\n' "$0" "$*" >> "$MISSION_CALLS"; exit 1 ;;
esac
STUB
chmod +x "$tmp/stubs/tmux"
export PATH="$tmp/stubs:$PATH" MISSION_CALLS="$tmp/calls"
cat > "$tmp/stubs/date" <<'STUB'
#!/bin/sh
printf '%s\n' "$MISSION_NOW"
STUB
chmod +x "$tmp/stubs/date"
export MISSION_NOW=100
git init -q "$tmp/project"
git -C "$tmp/project" -c user.name=Test -c user.email=test@example.com -c commit.gpgsign=false commit -q --allow-empty -m initial
git -C "$tmp/project" worktree add -q -b linked "$tmp/linked"
cd "$tmp/project/sub"
mission() { "$here/bin/tmux-agents" mission "$@" --from tester; }
fail=0
check() { local label="$1"; shift; if "$@"; then echo "ok    $label"; else echo "FAIL  $label"; fail=1; fi; }
# Called through check.
# shellcheck disable=SC2329
reject() {
  if mission "$@" > "$tmp/out" 2> "$tmp/err"; then return 1; fi
  [ ! -s "$tmp/out" ] && [ "$(wc -l < "$tmp/err" | tr -d ' ')" = 1 ]
}
check 'first ID' test "$(mission add 'Build mission')" = M1
dir="$XDG_STATE_HOME/tmux-agents/missions/project"
check 'default owner' grep -qx owner=tester "$dir/M1.mission"
check 'default status' grep -qx status=design "$dir/M1.mission"
check 'same creation/update time' test "$(sed -n 's/created=//p' "$dir/M1.mission")" = "$(sed -n 's/updated=//p' "$dir/M1.mission")"
mkdir -p ../x "../space dir"
check 'next ID with options' test "$(mission add Other --goal 'Ship usable board' --owner alice --status active --branch feat/x --worktree ../x)" = M2
check 'add stores goal' grep -Fqx 'goal=Ship usable board' "$dir/M2.mission"
check 'one owner field' test "$(grep -c '^owner=' "$dir/M2.mission")" = 1
printf 'future=keep=literal\\value\n' >> "$dir/M1.mission"
export MISSION_NOW=200
mission set M1 --title 'New=title\literal' --owner bob --status plan-ready --branch feat/mission --worktree '../space dir'
check 'set bumps updated' grep -qx updated=200 "$dir/M1.mission"
check 'set preserves created' grep -qx created=100 "$dir/M1.mission"
check 'unknown key survives' grep -Fqx 'future=keep=literal\value' "$dir/M1.mission"
check 'literal title survives' grep -Fqx 'title=New=title\literal' "$dir/M1.mission"
check 'status transition recorded with author' grep -q $'\ttester\tstatus\tstatus: design -> plan-ready$' "$dir/M1.log"
mission set M1 --status plan-ready
check 'same status produces no log' test "$(wc -l < "$dir/M1.log" | tr -d ' ')" = 1
export MISSION_NOW=300
mission log M1 'Decision\literal' --kind decision
mission log M1 'handoff text' --kind handoff
mission log M1 'done text' --kind 'done'
mission log M1 'progress text'
check 'log bumps updated' grep -qx updated=300 "$dir/M1.mission"
check 'default show includes five entries' test "$(mission show M1 | grep -c $'\t')" = 5
check 'default progress kind' grep -q $'\ttester\tprogress\tprogress text$' "$dir/M1.log"
mission show M1 --log 1 > "$tmp/show"
check 'show fields' grep -qx owner=bob "$tmp/show"
check 'show latest log' grep -q 'progress text$' "$tmp/show"
check 'show omits older logs' test "$(grep -c 'handoff text' "$tmp/show" || true)" = 0
mission show M1 --log 0 > "$tmp/show"
check 'zero logs' test "$(grep -c $'\t' "$tmp/show" || true)" = 0
mission set M2 --status 'done'
check 'list hides done' test "$(mission list | wc -l | tr -d ' ')" = 1
check 'all includes done' test "$(mission list --all | wc -l | tr -d ' ')" = 2
mission list --tsv > "$tmp/list"
check 'tsv field order' grep -Fq $'M1\tplan-ready\tbob\tNew=title\\literal\tfeat/mission\t'"$(cd '../space dir' && pwd -P)"$'\t' "$tmp/list"
for status in design plan-ready active needs-decision ready-to-push 'done'; do mission set M1 --status "$status"; done
# Logging the user's decision resumes only missions waiting for that decision.
mission set M1 --status needs-decision
export MISSION_NOW=400
check 'decision reports resumed status' test "$(mission log M1 'Use the approved layout' --kind decision)" = 'M1 status: needs-decision -> active'
check 'decision resumes waiting mission' grep -qx status=active "$dir/M1.mission"
check 'decision records text and author' grep -qx $'400\ttester\tdecision\tUse the approved layout' "$dir/M1.log"
check 'decision records usual status entry' grep -qx $'400\ttester\tstatus\tstatus: needs-decision -> active' "$dir/M1.log"
for status in active design plan-ready ready-to-push 'done'; do
  mission set M1 --status "$status"
  before=$(wc -l < "$dir/M1.log")
  check "decision on $status prints no transition" test -z "$(mission log M1 "Keep $status" --kind decision)"
  check "decision preserves $status" grep -qx "status=$status" "$dir/M1.mission"
  check "decision on $status adds only decision entry" test "$(wc -l < "$dir/M1.log")" -eq "$((before + 1))"
done
mission set M1 --status needs-decision
for kind in spawn status request note report progress handoff 'done'; do
  before=$(wc -l < "$dir/M1.log")
  check "$kind log prints no transition" test -z "$(mission log M1 "Still waiting: $kind" --kind "$kind")"
  check "$kind preserves needs-decision" grep -qx status=needs-decision "$dir/M1.mission"
  check "$kind adds only requested entry" test "$(wc -l < "$dir/M1.log")" -eq "$((before + 1))"
done
before=$(wc -l < "$dir/M1.log")
mission 'done' M1 'Completed as before'
check 'done still completes waiting mission' grep -qx status=done "$dir/M1.mission"
check 'done still adds only completion entry' test "$(wc -l < "$dir/M1.log")" -eq "$((before + 1))"
check 'done records completion' grep -q $'\ttester\tdone\tCompleted as before$' "$dir/M1.log"
check 'invalid status' reject set M1 --status nope
check 'invalid kind' reject log M1 text --kind nope
check 'unknown ID' reject show M99
check 'invalid ID path' reject set ../M1 --title oops
check 'tab rejected' reject add $'bad\ttitle'
check 'LF rejected' reject log M1 $'bad\ntext'
check 'CR rejected' reject set M1 --owner $'bad\rname'
check 'author validated' reject list --from $'bad\nauthor'
# shellcheck disable=SC2016
check 'error names flag and escapes value' bash -c '"$1" mission list --from "$(printf "bad\nauthor")" 2>&1 | grep -Fq -- "--from must not contain tab, LF or CR (got \$'"'"'bad\\nauthor'"'"')"' _ "$here/bin/tmux-agents"
check 'missing option value' reject set M1 --title
check 'unknown flag' reject list --oops
check 'negative log count' reject show M1 --log -1
check 'extra argument' reject list extra
mkdir "$dir/.lock"
check 'stale lock refuses add' reject add Locked
check 'lock refuses set' reject set M1 --title Locked
check 'lock refuses log' reject log M1 Locked
check 'foreign lock retained' test -d "$dir/.lock"
rmdir "$dir/.lock"
check 'allocation continues after lock released' test "$(mission add Third)" = M3
mv "$dir/M3.mission" "$dir/M9.mission"
check 'allocation uses max existing filename' test "$(mission add Tenth)" = M10
check 'writer releases lock' test ! -d "$dir/.lock"
check 'numeric list order' test "$(mission list --all --tsv | cut -f1 | tr '\n' ' ')" = 'M1 M2 M3 M10 '
# A surviving log must not attach to a newly allocated mission.
printf 'old log\n' > "$dir/M12.log"
check 'orphan log reserves ID' test "$(mission add AfterOrphan)" = M13
cd "$tmp/linked"
mission log M1 'from linked worktree'
check 'linked worktree shares main record' grep -q 'from linked worktree$' "$dir/M1.log"
check 'linked worktree shares allocation' test "$(mission add Shared)" = M14
check 'no worktree project created' test ! -e "$XDG_STATE_HOME/tmux-agents/missions/linked"
cd "$tmp/project/sub"
check 'empty title rejected' reject add ''
check 'empty replacement title rejected' reject set M1 --title ''
check 'empty owner rejected' reject add EmptyOwner --owner ''
check 'empty replacement owner rejected' reject set M1 --owner ''
check 'empty log rejected' reject log M1 ''
check 'bare set rejected' reject set M1
check 'operation help' mission add --help
check 'option-like title' test "$("$here/bin/tmux-agents" mission add --from tester -- --title)" = M15
check 'option-like title preserved' grep -qx title=--title "$dir/M15.mission"
# Publish failure must not append either an explicit or implicit status log.
# The bash leg injects failures at the Python filesystem boundary. The Rust
# leg runs the binary under an ignored SIGXFSZ and a zero file size limit, so
# the staged record write fails with EFBIG; stderr and stdout stay a pipe and
# /dev/null, which the limit does not cover. Cargo covers the store seams
# (mission_store.rs foreign_lock_and_cleanup, atomic.rs publish_or_keep_old).
# Called through check.
# shellcheck disable=SC2329
unwritable() {
  local err
  if err="$( (trap '' XFSZ; ulimit -f 0; mission "$@" >/dev/null) 2>&1)"; then return 1; fi
  [ "$err" = 'tmux-agents-mission: cannot publish mission record' ] || { printf '%s\n' "$err" >&2; return 1; }
}
if [ "${TMUX_AGENTS_IMPL:-}" = rust ]; then
  cp "$dir/M1.log" "$tmp/log-before"
  cp "$dir/M1.mission" "$tmp/record-before"
  check 'failed log publication rejected' unwritable log M1 'must not appear'
  check 'failed log leaves log unchanged' cmp -s "$dir/M1.log" "$tmp/log-before"
  check 'failed set publication rejected' unwritable set M1 --status active
  check 'failed set leaves log unchanged' cmp -s "$dir/M1.log" "$tmp/log-before"
  check 'failed publication leaves record unchanged' cmp -s "$dir/M1.mission" "$tmp/record-before"
  check 'failed publication leaves no staged record' test -z "$(find "$dir" -name '.M1.*')"
  # A held lock outlasts every retry: the writer gives up and leaves it alone.
  mkdir "$dir/.lock"
  check 'held lock rejects writer after retries' reject add Contended
  check 'held lock names the retry boundary' grep -Fq 'locked after retries' "$tmp/err"
  check 'rejected writer keeps foreign lock' test -d "$dir/.lock"
  check 'rejected writer allocates nothing' test ! -e "$dir/M16.mission"
  # Released within the retry window (2s), the waiting writer acquires it.
  mission add Contended >"$tmp/contended" &
  writer=$!
  sleep 0.3
  check 'writer waits on held lock' kill -0 "$writer"
  rmdir "$dir/.lock"
  check 'writer retries then acquires released lock' wait "$writer"
  check 'retried writer gets next ID' test "$(cat "$tmp/contended")" = M16
  check 'retried writer releases lock' test ! -d "$dir/.lock"
else
export MISSION_PYTHON
MISSION_PYTHON="$(command -v python3)"
cat > "$tmp/stubs/python3" <<'STUB'
#!/bin/sh
case "$2" in
  */tmux_agents_mission.py) exec "$MISSION_PYTHON" -S "$MISSION_FIXTURE" "$@" ;;
esac
exec "$MISSION_PYTHON" "$@"
STUB
chmod +x "$tmp/stubs/python3"
export MISSION_FIXTURE="$tmp/inject.py"
cat > "$MISSION_FIXTURE" <<'PYTEST'
import os, pathlib, runpy, sys, time
sys.argv = sys.argv[2:]
sys.path.insert(0, str(pathlib.Path(sys.argv[0]).parent))
def reject(*args):
    raise OSError("injected publish failure")
def release(delay):
    pathlib.Path(os.environ["MISSION_POLLS"]).write_text("poll")
    os.rmdir(os.environ["MISSION_LOCK"])
if os.environ.get("MISSION_POLLS"):
    time.sleep = release
else:
    pathlib.Path.replace = reject
runpy.run_path(sys.argv[0], run_name="__main__")
PYTEST
cp "$dir/M1.log" "$tmp/log-before"
cp "$dir/M1.mission" "$tmp/record-before"
TMUX_AGENTS_RUST=none check 'failed log publication rejected' reject log M1 'must not appear'
check 'failed log leaves log unchanged' cmp -s "$dir/M1.log" "$tmp/log-before"
TMUX_AGENTS_RUST=none check 'failed set publication rejected' reject set M1 --status active
check 'failed set leaves log unchanged' cmp -s "$dir/M1.log" "$tmp/log-before"
check 'failed publication leaves record unchanged' cmp -s "$dir/M1.mission" "$tmp/record-before"

# Deterministic contention: release the holder only when the writer polls.
export MISSION_LOCK="$dir/.lock" MISSION_POLLS="$tmp/polls"
mkdir "$dir/.lock"
check 'writer retries then acquires released lock' test "$(TMUX_AGENTS_RUST=none mission add Contended)" = M16
check 'contention reached retry boundary' test -s "$MISSION_POLLS"
check 'retried writer releases lock' test ! -d "$dir/.lock"
rm "$tmp/stubs/python3"
fi
mkdir -p docs
touch 'docs/a b.md' 'docs/c=d\literal.md'
mission set M1 --worktree ..
mission set M1 --goal 'Readable=goal\literal' --doc 'docs/a b.md' --doc 'docs/c=d\literal.md' --doc 'docs/a b.md'
mission show M1 --log 0 > "$tmp/metadata"
check 'show goal literally' grep -Fqx 'goal=Readable=goal\literal' "$tmp/metadata"
check 'show docs literally' grep -Fqx 'doc=sub/docs/c=d\literal.md' "$tmp/metadata"
check 'duplicate doc is idempotent' test "$(grep -c '^doc=' "$tmp/metadata")" = 2
mission set M1 --title Retained
check 'unrelated edit preserves docs' test "$(grep -c '^doc=' "$dir/M1.mission")" = 2
mission set M1 --goal '' --remove-doc 'sub/docs/a b.md' --remove-doc absent
check 'clear goal' grep -qx goal= "$dir/M1.mission"
check 'remove only selected doc' test "$(grep -c '^doc=' "$dir/M1.mission")" = 1
check 'remaining doc literal' grep -Fqx 'doc=sub/docs/c=d\literal.md' "$dir/M1.mission"
check 'empty doc rejected' reject set M1 --doc ''
check 'doc newline rejected' reject set M1 --doc $'bad\npath'
check 'goal newline rejected' reject set M1 --goal $'bad\ngoal'
check 'missing doc add rejected' reject add Bad --doc missing.md
check 'missing file error names caller absolute path' grep -Fq "$PWD/missing.md" "$tmp/err"
check 'missing worktree rejected' reject set M1 --worktree ../missing
check 'missing worktree add rejected' reject add Bad --worktree ../missing
check 'worktree stored canonically' grep -Fqx "worktree=$(cd .. && pwd -P)" "$dir/M1.mission"
saved="$(cat "$dir/M1.mission")"
check 'missing doc set rejected atomically' reject set M1 --title Changed --doc docs/absent.md
check 'failed addition preserves record' test "$(cat "$dir/M1.mission")" = "$saved"
check 'add accepts existing doc from subfolder' test "$(mission add 'With doc' --doc 'docs/a b.md')" = M17
check 'add resolves doc relative to repo' grep -Fqx 'doc=sub/docs/a b.md' "$dir/M17.mission"
printf 'doc=old/wrong/path.md\n' >> "$dir/M1.mission"
mission set M1 --remove-doc old/wrong/path.md
check 'remove missing legacy entry by stored path' test "$(grep -c '^doc=' "$dir/M1.mission")" = 1
ln -s "$tmp/linked" "$tmp/worktree-alias"
touch "$tmp/linked/branch.md"
mission set M17 --doc ../../linked/branch.md --worktree ../../worktree-alias
check 'symlink worktree stored canonically regardless of option order' grep -Fqx "worktree=$(cd "$tmp/linked" && pwd -P)" "$dir/M17.mission"
check 'branch-only doc relative to worktree' grep -Fqx 'doc=branch.md' "$dir/M17.mission"
check 'branch-only doc root' grep -Fqx 'doc-root=worktree:branch.md' "$dir/M17.mission"
touch "$tmp/outside.md"
mission set M17 --doc ../../outside.md
check 'outside doc stored absolute' grep -Fqx "doc=$(cd "$tmp" && pwd -P)/outside.md" "$dir/M17.mission"
check 'outside doc retains repo root for containment checks' grep -Fqx "doc-root=repo:$(cd "$tmp" && pwd -P)/outside.md" "$dir/M17.mission"
mkdir -p "$tmp/home/plans" "$tmp/home-sibling"
touch "$tmp/home/plans/a b.md" "$tmp/home-sibling/plan.md"
# Exercise application expansion of a literal home-relative path.
# shellcheck disable=SC2088
HOME="$tmp/home" mission set M17 --doc '~/plans/a b.md'
check 'home doc stored with tilde' grep -Fqx 'doc=~/plans/a b.md' "$dir/M17.mission"
HOME="$tmp/home" mission set M17 --doc "$tmp/home/plans/a b.md"
check 'absolute and tilde input deduplicate' test "$(grep -Fc 'doc=~/plans/a b.md' "$dir/M17.mission")" = 1
HOME="$tmp/home" mission set M17 --doc "$tmp/home-sibling/plan.md"
check 'home prefix sibling stays absolute' grep -Fqx "doc=$(cd "$tmp" && pwd -P)/home-sibling/plan.md" "$dir/M17.mission"
printf 'doc=../outside.md\ndoc-root=repo:../outside.md\n' >> "$dir/M17.mission"
mission show M17 --log 0 > "$tmp/metadata"
check 'show keeps old outside path' grep -Fqx 'doc=../outside.md' "$tmp/metadata"
check 'show keeps home path' grep -Fqx 'doc=~/plans/a b.md' "$tmp/metadata"
# Removal must match the literal stored path, without shell expansion.
# shellcheck disable=SC2088
mission set M17 --remove-doc '~/plans/a b.md'
check 'remove home path literally' test "$(grep -Fc 'doc=~/plans/a b.md' "$dir/M17.mission")" = 0
mission log M1 'Which design?' --kind decision-request
check 'decision request logged' grep -q $'\tdecision-request\tWhich design?$' "$dir/M1.log"
# Send's public boundaries are fakes: no real agents, messages or tmux server.
# The Rust binary runs these stubs through its test hook; bash finds them on PATH.
export TMUX_AGENTS_STUB_DIR="$tmp/stubs"
export MISSION_BIN="$here/bin/tmux-agents" MISSION_SPAWN_ARGS="$tmp/spawn-args" MISSION_ASK_ARGS="$tmp/ask-args"
cat > "$tmp/stubs/tmux-spawn" <<'STUB'
#!/bin/bash
set -eu
printf '%s\n' "$@" > "$MISSION_SPAWN_ARGS"
printf '%s' "${8}" > "$MISSION_SPAWN_ARGS.body"
[ "${MISSION_SPAWN_FAIL:-0}" = 0 ] || exit 1
[ "$1" = --from ] && [ "$3" = --role ] && [ "$4" = interface ] && [ "$5" = --member ] && [ "$6" = --mission ] || exit 2
[ "${MISSION_SPAWN_NO_LOG:-0}" = 0 ] || exit 0
"$MISSION_BIN" mission log "$7" "spawned stub-$7-interface (interface)" --from stub
printf 'spawned stub (%%99) as stub-%s-interface, hidden\n' "$7"
STUB
cat > "$tmp/stubs/tmux-ask" <<'STUB'
#!/bin/sh
printf '%s\n' "$@" > "$MISSION_ASK_ARGS"
printf '%s' "$4" > "$MISSION_ASK_ARGS.body"
[ "${MISSION_ASK_FAIL:-0}" = 0 ]
STUB
chmod +x "$tmp/stubs/tmux-spawn" "$tmp/stubs/tmux-ask"
root=$(mission add 'Send feature' --status plan-ready --branch linked --doc 'docs/a b.md')
# A live main owner is not an interface and must not receive the task.
export MISSION_LIVE=tester MISSION_ROLE=main
first=$(mission send "$root" 'Implement the plan')
printf 'fixture a, first dispatch: %s\n' "$first"
check 'first dispatch spawns interface' test "$first" = "$root: spawned stub-$root-interface"
check 'first dispatch transfers owner' grep -Fqx "owner=stub-$root-interface" "$dir/$root.mission"
check 'first dispatch activates mission' grep -qx status=active "$dir/$root.mission"
check 'first brief includes doc' grep -Fq "$(pwd -P)/docs/a b.md" "$MISSION_SPAWN_ARGS"
check 'first brief includes task' grep -Fq 'Implement the plan' "$MISSION_SPAWN_ARGS"
check 'first dispatch never asks main' test ! -e "$MISSION_ASK_ARGS"
export MISSION_LIVE="stub-$root-interface" MISSION_ROLE=interface
for role in worker runner reviewer; do mission log "$root" "spawned test-$role ($role)"; done
mission log "$root" 'not spawned fake (worker)'
mission log "$root" 'spawned fake (worker)' --kind handoff
cp "$dir/$root.mission" "$tmp/send-record"
cp "$dir/$root.log" "$tmp/send-log"
cp "$MISSION_SPAWN_ARGS" "$tmp/spawn-before"
under=$(mission send "$root" 'Polish the feature')
printf 'fixture b, below limit: %s\n' "$under"
check 'below limit sends to owner' test "$under" = "$root: 3/5 helpers; sent to stub-$root-interface"
check 'request includes mission label and task' grep -Fqx "[$root Send feature] Project base branch: main. Rebase and land into main. Polish the feature" "$MISSION_ASK_ARGS"
check 'request has explicit sender' test "$(head -2 "$MISSION_ASK_ARGS" | tail -1)" = tester
check 'below limit leaves record unchanged' cmp -s "$dir/$root.mission" "$tmp/send-record"
check 'below limit leaves log unchanged' cmp -s "$dir/$root.log" "$tmp/send-log"
check 'below limit never spawns' cmp -s "$MISSION_SPAWN_ARGS" "$tmp/spawn-before"
check 'show counts only automatic helpers' test "$(mission show "$root" --log 0 | tail -1)" = 'helpers 3/5'
# Text reaches the live interface byte-for-byte, including trailing newlines.
body=$'First\tline\r\nSecond line\n\n'
printf '[%s Send feature] Project base branch: main. Rebase and land into main. %s' "$root" "$body" > "$tmp/expected-body"
mission send "$root" "$body"
check 'multiline argument delivered unchanged' cmp -s "$tmp/expected-body" "$MISSION_ASK_ARGS.body"
"$MISSION_BIN" mission send --from tester -- "$root" "$body"
check 'multiline argument after separator unchanged' cmp -s "$tmp/expected-body" "$MISSION_ASK_ARGS.body"
mission send "$root" <<'BRIEF'
Literal $HOME and `commands`
Second line
BRIEF
# Literal shell syntax must survive the quoted heredoc.
# shellcheck disable=SC2016
printf '[%s Send feature] Project base branch: main. Rebase and land into main. Literal $HOME and `commands`\nSecond line\n' "$root" > "$tmp/expected-stdin"
check 'quoted heredoc delivered unchanged' cmp -s "$tmp/expected-stdin" "$MISSION_ASK_ARGS.body"
printf '%s' "$body" | mission send "$root" -
check 'dash stdin delivered unchanged' cmp -s "$tmp/expected-body" "$MISSION_ASK_ARGS.body"
check 'empty argument rejected' reject send "$root" ''
check 'empty send error names send' grep -Fxq 'tmux-agents-mission: send text must not be empty' "$tmp/err"
check 'empty omitted stdin rejected' reject send "$root" </dev/null
check 'empty send error names send' grep -Fxq 'tmux-agents-mission: send text must not be empty' "$tmp/err"
check 'empty dash stdin rejected' reject send "$root" - </dev/null
check 'empty send error names send' grep -Fxq 'tmux-agents-mission: send text must not be empty' "$tmp/err"
check 'terminal stdin without text fails promptly' python3 - "$MISSION_BIN" "$root" <<'PYTEST'
import os, pty, subprocess, sys
master, slave = pty.openpty()
try:
    for suffix in ([], ['-']):
        result = subprocess.run([sys.argv[1], 'mission', 'send', sys.argv[2],
                                 '--from', 'tester', *suffix], stdin=slave,
                                capture_output=True, timeout=5)
        assert result.returncode != 0 and b'send needs text' in result.stderr, result
finally:
    os.close(slave)
    os.close(master)
PYTEST
check 'open stdin times out with supported send input advice' python3 - "$MISSION_BIN" "$root" <<'PYTEST'
import subprocess, sys
with subprocess.Popen([sys.argv[1], 'mission', 'send', sys.argv[2], '--from', 'tester'],
                      stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                      stderr=subprocess.PIPE) as proc:
    try:
        proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        proc.kill()
        raise
    out, err = proc.communicate()
    assert proc.returncode != 0 and not out, (proc.returncode, out, err)
    assert err == (b'stdin timed out after 2 seconds; supply text as an argument '
                   b'or on stdin (close stdin when finished)\n'), err
PYTEST
check 'extra send argument rejected' reject send "$root" body extra
check 'multiline ID rejected' reject send "$root"$'\ninvalid' body
check 'multiline option rejected' reject send "$root" body --from $'bad\nname'
check 'send leaves TSV log unchanged' cmp -s "$dir/$root.log" "$tmp/send-log"
# Closed interface below limit takes over the same mission, with recent context.
unset MISSION_LIVE
resume=$(mission send "$root" 'Resume polishing')
printf 'fixture d, closed below limit: %s\n' "$resume"
check 'closed interface respawns same mission' test "$resume" = "$root: spawned stub-$root-interface"
check 'takeover brief explains takeover' grep -Fq 'Take over this mission' "$MISSION_SPAWN_ARGS"
check 'takeover brief includes recent log' grep -Fq 'spawned test-reviewer (reviewer)' "$MISSION_SPAWN_ARGS"
for role in researcher worker; do mission log "$root" "spawned extra-$role ($role)"; done
export MISSION_LIVE="stub-$root-interface"
# Landing never rotates a full interface; ready-to-push implies --landing.
cp "$MISSION_SPAWN_ARGS" "$tmp/landing-spawn"
for landing_mode in explicit automatic; do
  options=()
  if [ "$landing_mode" = explicit ]; then
    options+=(--landing)
  else
    mission set "$root" --status ready-to-push
  fi
  check "$landing_mode landing keeps full live interface" test "$(mission send "$root" 'Land now' "${options[@]+"${options[@]}"}" --base dev)" = "$root: 5/5 helpers; sent to stub-$root-interface"
  check "$landing_mode landing honors base" grep -Fq 'Rebase and land into dev. Land now' "$MISSION_ASK_ARGS"
  check "$landing_mode landing never spawns" cmp -s "$MISSION_SPAWN_ARGS" "$tmp/landing-spawn"
done
unset MISSION_LIVE
check 'automatic landing replaces closed full interface in place' test "$(mission send "$root" 'Finish landing')" = "$root: spawned stub-$root-interface"
check 'automatic landing replacement preserves ready-to-push' grep -qx status=ready-to-push "$dir/$root.mission"
check 'automatic landing refuses parent start' reject send "$root" 'Conflicting start' --from-parent
mission log "$root" 'spawned over-limit (worker)'
check 'explicit landing replaces closed over-limit interface in place' test "$(mission send "$root" 'Finish landing' --landing)" = "$root: spawned stub-$root-interface"
export MISSION_LIVE="stub-$root-interface"
check 'explicit landing reuses over-limit interface' test "$(mission send "$root" 'Land again' --landing)" = "$root: 6/5 helpers; sent to stub-$root-interface"
mission set "$root" --status active
full=$(mission send "$root" "$body")
printf 'fixture c, at limit: %s\n' "$full"
child=${full%%:*}
check 'at limit reports new interface' test "$full" = "$child: sub-mission stub-$child-interface"
check 'child uses real sub-mission ID' test "$child" = "$root-1"
check 'first child title' grep -Fqx "title=First line" "$dir/$child.mission"
check 'child goal names root' grep -Fqx "goal=Continues $root. First line  Second line  " "$dir/$child.mission"
check 'sub-mission brief preserves full body' python3 - "$MISSION_SPAWN_ARGS.body" "$body" <<'PYTEST'
import pathlib, sys
assert pathlib.Path(sys.argv[1]).read_bytes().endswith(sys.argv[2].encode())
PYTEST
# $0 belongs to awk.
# shellcheck disable=SC2016
check 'mission record stays single-line per field' awk 'index($0,"=")==0 || /[\t\r]/ {exit 1}' "$dir/$child.mission"
check 'spawn log stays four-column TSV' awk -F '\t' 'NF != 4 || /\r/ {exit 1}' "$dir/$child.log"
check 'child owner transferred' grep -Fqx "owner=stub-$child-interface" "$dir/$child.mission"
check 'independent child starts from main' grep -qx base-branch=main "$dir/$child.mission"
check 'child inherits root document' grep -Fqx 'doc=sub/docs/a b.md' "$dir/$child.mission"
check 'old owner stays assigned' grep -Fqx "owner=stub-$root-interface" "$dir/$root.mission"
check 'old mission remains active' grep -qx status=active "$dir/$root.mission"
mission set "$child" --branch linked
for n in 1 2 3 4 5; do mission log "$child" "spawned child-$n (worker)"; done
unset MISSION_LIVE
second_output=$(mission send "$child" 'Dependent polish' --from-parent)
printf 'fixture d, closed at limit: %s\n' "$second_output"
second=${second_output%%:*}
check 'continued child keeps root sequence' test "$second" = "$root-2"
check 'continued child uses task title' grep -Fqx "title=Dependent polish" "$dir/$second.mission"
check 'continued child keeps root goal' grep -Fqx "goal=Continues $root. Dependent polish" "$dir/$second.mission"
check 'dependency records immediate parent' grep -Fqx "parent=$child" "$dir/$second.mission"
check 'dependency records parent branch' grep -qx base-branch=linked "$dir/$second.mission"
check 'dependency pins parent tip' grep -Fqx "base-commit=$(git rev-parse linked)" "$dir/$second.mission"
check 'brief requires parent landing first' grep -Fq "$child must land into main first" "$MISSION_SPAWN_ARGS"
check 'show excludes interface' test "$(mission show "$second" --log 0 | tail -1)" = 'helpers 0/5'
check 'unknown send rejected' reject send M999 'No mission'
check 'done send rejected' reject send M2 'Done mission'
check 'superseded continue command absent' reject continue "$root" 'Old entry point'
# Invalid explicit bases fail before dispatch, without changing mission state.
cp "$dir/$root.mission" "$tmp/base-record"
cp "$MISSION_SPAWN_ARGS" "$tmp/base-spawn"
for invalid_base in '' 'bad..branch' 'bad branch' '-option' 'topic.lock' 'topic@{1}' $'bad\nbranch'; do
  check "invalid explicit base rejected: $invalid_base" reject send "$root" body --base "$invalid_base"
done
check 'base requires a value' reject send "$root" body --base
for other_command in add set 'done' log show list; do
  check "base rejected by $other_command" reject "$other_command" --base dev
  check 'non-send error names base' grep -Fq -- '--base requires send' "$tmp/err"
done
check 'invalid bases leave record unchanged' cmp -s "$dir/$root.mission" "$tmp/base-record"
check 'invalid bases never spawn' cmp -s "$MISSION_SPAWN_ARGS" "$tmp/base-spawn"
# Configured base is read from the worktree root even in a subdirectory.
config="$(git rev-parse --show-toplevel)/.tmux-agents.conf"
printf '[chain]\nbaseBranch = dev\n' > "$config"
custom=$(mission send "$root" 'Start on dev'); custom=${custom%%:*}
check 'configured child starts from dev' grep -qx base-branch=dev "$dir/$custom.mission"
check 'configured brief lands on dev' grep -Fq 'Rebase and land into dev' "$MISSION_SPAWN_ARGS"
export MISSION_LIVE="stub-$custom-interface"
mission send "$custom" 'Follow up on dev' >/dev/null
check 'live interface uses dev' grep -Fq 'Project base branch: dev. Rebase and land into dev.' "$MISSION_ASK_ARGS"
unset MISSION_LIVE
for n in 1 2 3 4 5; do mission log "$custom" "spawned custom-$n (worker)"; done
mission set "$custom" --branch linked
custom_child=$(mission send "$custom" 'Dependent dev' --from-parent); custom_child=${custom_child%%:*}
check 'configured dependency keeps parent start' grep -qx base-branch=linked "$dir/$custom_child.mission"
check 'configured dependency lands parent on dev' grep -Fq "$custom must land into dev first" "$MISSION_SPAWN_ARGS"
printf '[chain]\nbaseBranch = bad..branch\n' > "$config"
check 'invalid configured branch rejected' reject send "$root" 'Invalid base'
rm "$config"
export MISSION_LIMIT=2
check 'show uses configured limit' test "$(mission show "$second" --log 0 | tail -1)" = 'helpers 0/2'
for n in 1 2; do mission log "$second" "spawned limited-$n (runner)"; done
limited=$(mission send "$second" 'Configured limit')
limited=${limited%%:*}
check 'configured threshold creates next child' test "$limited" = "$root-5"
check 'dependent send needs branch' reject send "$second" 'Missing branch' --from-parent
# Explicit base wins over project config for each dispatch path.
printf '[chain]\nbaseBranch = dev\n' > "$config"
export MISSION_LIVE="stub-$limited-interface"
mission send "$limited" 'Land on release' --base release/next >/dev/null
check 'live interface honors explicit base' grep -Fq 'Project base branch: release/next. Rebase and land into release/next.' "$MISSION_ASK_ARGS"
mission send "$limited" 'Use default again' >/dev/null
check 'override applies only to one send' grep -Fq 'Project base branch: dev. Rebase and land into dev.' "$MISSION_ASK_ARGS"
unset MISSION_LIVE
mission send "$limited" 'Restart on release' --base release/next >/dev/null
check 'replacement names explicit project base' grep -Fq 'Project base branch: release/next.' "$MISSION_SPAWN_ARGS"
check 'replacement starts and lands on explicit base' grep -Fq 'Independent work starts from release/next; rebase and land into release/next.' "$MISSION_SPAWN_ARGS"
explicit=$(mission send "$root" 'Independent release' --base release/next); explicit=${explicit%%:*}
check 'explicit child records base' grep -Fqx 'base-branch=release/next' "$dir/$explicit.mission"
check 'explicit child starts at base' grep -Fq 'Independent work starts from release/next.' "$MISSION_SPAWN_ARGS"
check 'explicit child lands on base' grep -Fq 'Rebase and land into release/next.' "$MISSION_SPAWN_ARGS"
check 'explicit child selects base' grep -Fq 'Selected base: release/next.' "$MISSION_SPAWN_ARGS"
check 'explicit independent child has no pinned commit' grep -Fxq 'base-commit=' "$dir/$explicit.mission"
dependent=$(mission send "$child" 'Dependent release' --base release/next --from-parent); dependent=${dependent%%:*}
check 'explicit dependency records landing base' grep -Fqx 'base-branch=release/next' "$dir/$dependent.mission"
check 'explicit dependency pins parent start' grep -Fqx "base-commit=$(git rev-parse linked)" "$dir/$dependent.mission"
check 'explicit dependency selects landing and start separately' grep -Fq "Selected base: release/next. Selected start: linked at $(git rev-parse linked)." "$MISSION_SPAWN_ARGS"
check 'explicit dependency lands parent first' grep -Fq "$child must land into release/next first" "$MISSION_SPAWN_ARGS"
printf '[chain]\nbaseBranch = bad..branch\n' > "$config"
mission send "$explicit" 'Override invalid config' --base release/next >/dev/null
check 'explicit base bypasses project default validation' grep -Fq 'Project base branch: release/next.' "$MISSION_SPAWN_ARGS"
rm "$config"
export MISSION_LIMIT=invalid
check 'invalid limit falls back' test "$(mission show "$limited" --log 0 | tail -1)" = 'helpers 0/5'
export MISSION_LIMIT=0
check 'zero limit falls back' test "$(mission show "$limited" --log 0 | tail -1)" = 'helpers 0/5'
unset MISSION_LIMIT
failed_id="$root-$((${dependent##*-} + 1))"
export MISSION_SPAWN_FAIL=1
check 'spawn failure returns nonzero' reject send "$root" 'Failed spawn'
check 'spawn failure marked' grep -qx status=needs-decision "$dir/$failed_id.mission"
check 'spawn failure actionable log' grep -Fq 'send spawn failed; inspect any partial interface before retrying' "$dir/$failed_id.log"
check 'spawn failure releases global lock' test ! -d "$dir/.lock"
check 'spawn failure releases send lock' test ! -d "$dir/.send-$root.lock"
unset MISSION_SPAWN_FAIL
export MISSION_SPAWN_NO_LOG=1
check 'missing spawn identity fails' reject send "$limited" 'Incomplete spawn'
check 'missing identity cannot reuse old spawn log' grep -qx status=needs-decision "$dir/$limited.mission"
unset MISSION_SPAWN_NO_LOG
export MISSION_LIVE="stub-$limited-interface" MISSION_ASK_FAIL=1
check 'message failure returns nonzero' reject send "$limited" 'Cannot deliver'
unset MISSION_ASK_FAIL
mkdir "$dir/.send-$limited.lock"
check 'concurrent send refused' reject send "$limited" 'Duplicate'
check 'busy send names lock and safe recovery' grep -Fq "mission send already in progress ($dir/.send-$limited.lock); remove a stale lock only after verifying no writer remains" "$tmp/err"
check 'foreign send lock retained' test -d "$dir/.send-$limited.lock"
rmdir "$dir/.send-$limited.lock"
# A dead pane is not a live interface, even while it still has a name and role.
export MISSION_DEAD=1
check 'dead pane is replaced' test "$(mission send "$limited" 'Replace dead pane')" = "$limited: spawned stub-$limited-interface"
unset MISSION_DEAD
# Inherited plans from a different worktree must keep resolving to that file.
mission set M17 --status active
for n in 1 2 3 4 5; do mission log M17 "spawned doc-$n (worker)"; done
with_docs=$(mission send M17 'Use branch-only plan')
with_docs=${with_docs%%:*}
check 'worktree plan copied without assigning parent worktree' grep -Fqx "doc=$(cd "$tmp/linked" && pwd -P)/branch.md" "$dir/$with_docs.mission"
check 'copied plan uses repo root' grep -Fqx "doc-root=repo:$(cd "$tmp/linked" && pwd -P)/branch.md" "$dir/$with_docs.mission"
check 'parent worktree not reused' test "$(sed -n 's/^worktree=//p' "$dir/$with_docs.mission")" = ''
check 'brief carries parent plan absolute path' grep -Fq "$(cd "$tmp/linked" && pwd -P)/branch.md" "$MISSION_SPAWN_ARGS"
# Real sub IDs work throughout CRUD and sort numerically by root then suffix.
for invalid_id in M0 M01 M1-0 M1-01 M1-1-1 M1- M1-x; do
  cp "$dir/$child.mission" "$dir/$invalid_id.mission"
  check "malformed existing ID refused: $invalid_id" reject show "$invalid_id"
  rm "$dir/$invalid_id.mission"
done
check 'landing only allowed on send' reject show "$child" --landing
check 'landing refuses parent start' reject send "$child" 'Conflicting start' --landing --from-parent
check 'landing conflict explains options' grep -Fq -- '--landing cannot be combined with --from-parent' "$tmp/err"
# An orphan child log reserves its suffix without affecting plain mission IDs.
printf 'old log\n' > "$dir/$root-20.log"
reserved=$(mission send "$root" $'\n  \t\n  A   focused\t task title\nIgnored second line')
reserved=${reserved%%:*}
check 'orphan child log reserves sequence' test "$reserved" = "$root-21"
check 'child title uses first non-empty collapsed line' grep -Fqx 'title=A focused task title' "$dir/$reserved.mission"
long_title=$(mission send "$root" 'abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 more text')
long_title=${long_title%%:*}
check 'task title limited to sixty characters' grep -Fqx 'title=abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ01234567' "$dir/$long_title.mission"
# A large body must be consumed even after its title has been found.
large_body=$(python3 -c 'print("中文标题"); print("正文" * 10000)')
large_child=$(mission send "$root" "$large_body"); large_child=${large_child%%:*}
check 'large Unicode brief gets intact first-line title' grep -Fqx 'title=中文标题' "$dir/$large_child.mission"
mission set "$reserved" --title Updated --branch linked --doc 'docs/a b.md'
check 'sub ID supports doc updates' grep -Fqx 'doc=sub/docs/a b.md' "$dir/$reserved.mission"
mission log "$reserved" 'Child decision' --kind decision
check 'sub ID supports log' grep -Fq 'Child decision' "$dir/$reserved.log"
mission 'done' "$reserved" 'Completed child'
check 'sub ID supports done and show' test "$(mission show "$reserved" --log 0 | sed -n 's/^status=//p')" = 'done'
plain=$(mission add 'Legacy continuation' --goal "Continues $root. Older task")
check 'plain allocation ignores sub IDs and logs' test "$plain" = M19
for n in 1 2 3 4 5; do mission log "$plain" "spawned legacy-$n (worker)"; done
legacy_child=$(mission send "$plain" 'Continue legacy'); legacy_child=${legacy_child%%:*}
check 'legacy continuation goal retains root' test "$legacy_child" = "$root-24"
# Real sub IDs determine the root even without a legacy Continues goal.
mission set "$child" --goal 'An edited goal'
next_child=$(mission send "$child" 'Continue real child'); next_child=${next_child%%:*}
check 'real child root independent of goal' test "$next_child" = "$root-25"
mission list --all --tsv > "$tmp/sorted-missions"
check 'list sorts root then numeric suffix' python3 - "$tmp/sorted-missions" <<'PYTEST'
import pathlib, sys
ids = [line.split('\t')[0] for line in pathlib.Path(sys.argv[1]).read_text().splitlines()]
key = lambda value: tuple(map(int, (value[1:].split('-') + ['0'])[:2]))
assert ids == sorted(ids, key=key), ids
PYTEST
# Historical visible labels also reserve a sequence, even with plain record IDs.
mission set "$plain" --title "$root-40: Legacy child" --status 'done'
legacy_reserved=$(mission send "$root" 'After legacy label'); legacy_reserved=${legacy_reserved%%:*}
check 'legacy title reserves child sequence' test "$legacy_reserved" = "$root-41"
# Malformed bytes must survive dispatch and inherited-doc filtering without
# diagnostics (GNU awk warns on index/substr in a multibyte locale).
malformed=$(mission send "$root" $'Task \xff title' 2> "$tmp/malformed-stderr"); malformed=${malformed%%:*}
check 'malformed UTF-8 goal retains original bytes' env LC_ALL=C grep -Fqx "goal=Continues $root. "$'Task \xff title' "$dir/$malformed.mission"
check 'malformed UTF-8 brief retains original bytes' env LC_ALL=C grep -Fq $'Task \xff title' "$MISSION_SPAWN_ARGS.body"
check 'malformed UTF-8 child inherits document' grep -Fqx 'doc=sub/docs/a b.md' "$dir/$malformed.mission"
check 'malformed UTF-8 title uses replacement character' grep -Fqx 'title=Task � title' "$dir/$malformed.mission"
printf 'spawned stub (%%99) as stub-%s-interface, hidden\n' "$malformed" > "$tmp/expected-malformed-stderr"
check 'malformed UTF-8 produces no diagnostic' diff -u "$tmp/expected-malformed-stderr" "$tmp/malformed-stderr"
# Notify uses a sibling executable; copy the command with a recording boundary.
mkdir -p "$tmp/notify-bin"
cp "$here/bin/tmux-agents" "$here/bin/tmux-agents-mission" "$here/bin/impl.sh" "$here/bin/lib.sh" "$here/bin/turn-state.sh" "$tmp/notify-bin/"
[ "${TMUX_AGENTS_IMPL:-}" = rust ] || cp "$here/bin/tmux_agents_core.py" "$here/bin/tmux_agents_mission.py" "$here/bin/tmux_agents_board_git.py" "$tmp/notify-bin/"
export MISSION_NOTICE="$tmp/notice"
cat > "$tmp/notify-bin/tmux-ask" <<'STUB'
#!/bin/sh
printf '%s\n' "$@" > "$MISSION_NOTICE"
STUB
chmod +x "$tmp/notify-bin/tmux-ask"
# The Rust binary runs the tmux-ask stub through its test hook.
notify_mission() { TMUX_AGENTS_STUB_DIR="$tmp/notify-bin" "$tmp/notify-bin/tmux-agents" mission "$@" --from tester; }
for mode in note notice; do
  options=()
  [ "$mode" != notice ] || options+=(--notice)
  mission set M2 --status design
  notify_mission set M2 --status plan-ready --notify main "${options[@]+"${options[@]}"}"
  printf '%s\n' --from tester "--$mode" main 'M2 status: design -> plan-ready' > "$tmp/expected-notice"
  check "changed status sends $mode" cmp -s "$tmp/expected-notice" "$MISSION_NOTICE"
  rm "$MISSION_NOTICE"
  cp "$dir/M2.log" "$tmp/notify-log-before"
  notify_mission set M2 --status plan-ready --notify main "${options[@]+"${options[@]}"}"
  check "same status sends no $mode" test ! -e "$MISSION_NOTICE"
  check "same status with $mode leaves log unchanged" cmp -s "$dir/M2.log" "$tmp/notify-log-before"
  notify_mission set M2 --status plan-ready --notify main "${options[@]+"${options[@]}"}" --owner "owner-$mode" --doc 'docs/a b.md'
  check "same status with other fields sends no $mode" test ! -e "$MISSION_NOTICE"
  check "same status still saves owner with $mode" grep -Fqx "owner=owner-$mode" "$dir/M2.mission"
  check "same status still saves doc with $mode" grep -Fqx 'doc=sub/docs/a b.md' "$dir/M2.mission"
  check "same status with other fields leaves log unchanged for $mode" cmp -s "$dir/M2.log" "$tmp/notify-log-before"
  check "same status releases record lock for $mode" test ! -d "$dir/.lock"
  mission set M2 --remove-doc 'sub/docs/a b.md'
done
# Explicit completion reports remain deliverable even when already done.
mission set M2 --status 'done'
notify_mission 'done' M2 'Completion report' --notify main
check 'done still notifies for already done mission' grep -Fxq 'M2 done: Completion report' "$MISSION_NOTICE"
check 'no real agent or tmux invocation'  test ! -e "$MISSION_CALLS"
[ ! -f "$MISSION_CALLS" ] || cat "$MISSION_CALLS"
exit "$fail"
