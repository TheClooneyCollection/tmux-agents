#!/usr/bin/env bash
# Shared mission tasks, persistent holder IDs and simultaneous claims.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/mission-tasks.XXXXXX")"
socket="mission-tasks-$$"
server() { tmux -L "$socket" "$@"; }
trap 'server kill-server 2>/dev/null || true; rm -rf "$tmp"' EXIT
export XDG_STATE_HOME="$tmp/state" TMUX_SPAWN_BIN="$tmp/stubs"
mkdir -p "$tmp/project" "$tmp/stubs" "$tmp/docs"
cd "$tmp/project"
cat > "$tmp/stubs/claude" <<'STUB'
#!/bin/sh
echo stub
tmux -L "$1" wait-for -S "ready-${0##*/}"
exec cat
STUB
chmod +x "$tmp/stubs/claude"
cp "$tmp/stubs/claude" "$tmp/stubs/codex"
server -f /dev/null new-session -d -s tasks 'exec /bin/sh'
server set -g default-shell /bin/sh
server has-session -t tasks
sock="$(server display-message -p '#{socket_path}')"
[ -n "$sock" ] && [ "${sock##*/}" = "$socket" ] || exit 1
export TMUX="$sock,1,0"
alice="$(server new-window -dP -F '#{pane_id}' "$tmp/stubs/claude" "$socket")"
bob="$(server new-window -dP -F '#{pane_id}' "$tmp/stubs/codex" "$socket")"
server wait-for ready-claude
server wait-for ready-codex
server capture-pane -p -t "$alice" | grep -x stub
server capture-pane -p -t "$bob" | grep -x stub
server set -p -t "$alice" @agent alice
server set -p -t "$alice" @agent_id a000000000001
server set -p -t "$bob" @agent bob
server set -p -t "$bob" @agent_id a000000000002
mission() { "$here/bin/tmux-agents" mission "$@"; }
task() { mission task "$@"; }
reject() {
  local message="$1"
  shift
  if task "$@" > "$tmp/out" 2> "$tmp/err"; then exit 1; fi
  grep -F -- "$message" "$tmp/err"
}
[ "$(mission add Tasks --from owner)" = M1 ]
dir="$XDG_STATE_HOME/tmux-agents/missions/project"
printf 'id=M1-2\nowner=interface\n' > "$dir/M1-2.mission"
[ "$(task add M1 Blocked --needs T2,T3)" = T1 ]
task add M1-2 Ready --task T2 --size S --doc file
task add M1 Third
grep -q $'\tprogress\ttask T2 added by user$' "$dir/M1-2.log"
reject --from claim M1 T2
reject 'no live registration' claim M1 T2 --from unknown
reject 'T2, T3' claim M1 T1 --from alice
[ "$(task claim M1-2 --next --from alice)" = $'T2\tfile\tReady' ]
grep -q $'\talice\tprogress\ttask T2 claimed by alice$' "$dir/M1-2.log"
[ ! -e "$dir/M1-2.tasks" ]
awk -F '\t' 'NF!=10 {exit 1} $1=="T2" && $2=="claimed" && $3=="a000000000001" && $4=="alice" && $9>0 && $10>0 {ok=1} END {if (!ok) exit 1}' "$dir/M1.tasks"
reject T2 claim M1 T3 --from alice
reject alice claim M1 T2 --from bob
reject alice release M1 T2 --from bob
reject alice 'done' M1 T2 --from bob
[ "$(task list M1 --mine --from alice --tsv)" = $'T2\tclaimed\talice\t\tS\tReady' ]
task claim M1 T3 --from bob
mission show M1-2 --from owner | grep -Fx 'tasks: 1 open, 2 claimed, 0 done'
task 'done' M1 T3 finished --from bob
reject 'no open task is ready (1 claimed, 1 blocked)' claim M1 --next --from bob
reject bob claim M1 T3 --from bob
grep -q $'\tprogress\ttask T3 done by bob: finished$' "$dir/M1.log"
server set -p -t "$alice" @agent_id a000000000003
task list M1 --claimed | grep 'alice (holder gone)'
reject alice 'done' M1 T2 --from alice
task release M1-2 T2 stale --from interface
grep -q $'\tprogress\ttask T2 released by interface: stale$' "$dir/M1-2.log"
task claim M1 T2 --from bob
task release M1 T2 --from bob
task claim M1 T2 --from alice
task 'done' M1 T2 --from owner
task list M1 --open | grep Blocked
# Both children inherit the same read end. Closing the only writer broadcasts EOF.
python3 - "$here/bin/tmux-agents" <<'PY'
import os, subprocess, sys
reader, writer = os.pipe()
def contender(name):
    return subprocess.Popen(['/bin/sh', '-c', 'echo ready; read -r gate || exec "$@"', 'gate', sys.argv[1],
                             'mission', 'task', 'claim', 'M1', 'T1', '--from', name],
                            stdin=reader, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
a, b = contender('alice'), contender('bob')
assert a.stdout.readline() == b"ready\n" and b.stdout.readline() == b"ready\n"
os.close(reader)
os.close(writer)
results = a.communicate(), b.communicate()
assert sorted([a.returncode, b.returncode]) == [0, 1], results
assert results[a.returncode][0] == b'T1\t\tBlocked\n', results
assert b'claimed by' in results[b.returncode][1], results
PY
[ "$(grep -c 'task T1 claimed by' "$dir/M1.log")" = 1 ]
task release M1 T1
grep -q $'\tuser\tprogress\ttask T1 released by user$' "$dir/M1.log"
printf '# T1: Revised\n- Depends on: T2, T3\n- Size: M\n' > ../docs/new.md
task import M1 ../docs
grep -q $'\tprogress\ttasks imported by user: T1$' "$dir/M1.log"
[ "$(task claim M1 --next --from bob)" = $'T1\t../docs/new.md\tRevised' ]
printf '# T1: Updated\n- Depends on: T3\n- Size: L\n' > ../docs/new.md
task import M1 ../docs
[ "$(task list M1 --claimed --tsv)" = $'T1\tclaimed\tbob\tT3\tL\tUpdated' ]
task 'done' M1 T1
task import M1 ../docs
[ "$(task list M1 --done | wc -l)" -eq 3 ]
task add M1 'Gate: Review'
task add M1 'Gate:Publish' --needs T4
task add M1 'Prepare Gate: Review'
task add M1 Waiting --needs T4
[ "$(task claim M1 --next --from alice)" = $'T6\t\tPrepare Gate: Review' ]
reject 'no open task is ready (1 claimed, 1 blocked)' claim M1 --next --from bob
[ "$(task claim M1 T4 --from bob)" = $'T4\t\tGate: Review' ]
task 'done' M1 T6 --from alice
reject 'no open task is ready (0 claimed, 1 blocked)' claim M1 --from alice
reject 'already holding task T4' claim M1 --next --from bob
echo 'ok shared mission tasks, holder identity, claim race and import'
