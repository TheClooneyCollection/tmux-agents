#!/usr/bin/env bash
# Live autosave, role-aware restart, group isolation and startup services.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
B="$here/bin"
sock="tmux-agents-restore-$$"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-project-launchers.XXXXXX")"
tmp="$(cd "$tmp" && pwd -P)"
mkdir -p "$tmp/bin" "$tmp/home/.config/tmux-main-sequence" "$tmp/alpha" "$tmp/two words" "$tmp/scan/one/.git" "$tmp/scan/group/two/.git" "$tmp/scan/one/nested/.git" "$tmp/scan/tree" "$tmp/home/Source/Projects/implicit/.git"
printf 'gitdir: x\n' > "$tmp/scan/tree/.git"
for kind in claude codex; do
  cat > "$tmp/bin/$kind" <<'STUB'
#!/usr/bin/env bash
printf 'FAKE %s\n' "${0##*/}"
printf '%s\0' "$@" > "$TEST_LOG/$TMUX_PANE.args"
exec cat
STUB
  chmod +x "$tmp/bin/$kind"
done
cat > "$tmp/bin/fzf" <<'STUB'
#!/usr/bin/env bash
filter=''
while [ $# -gt 0 ]; do
  if [ "$1" = --filter ]; then filter="$2"; shift; fi
  shift
done
cat > "$TEST_LOG/choices"
grep -F -m 1 -- "$filter" "$TEST_LOG/choices"
STUB
chmod +x "$tmp/bin/fzf"
unset TMUX_MAIN_SEQUENCE_SESSION TMUX_MAIN_SEQUENCE_CONFIG TMUX_MAIN_SEQUENCE_AGENT TMUX_CHAIN_SCAN_ROOT
unset TMUX_AGENTS_CHAIN_MAIN TMUX_AGENTS_CHAIN_SECONDARY TMUX_AGENTS_CHAIN_WORKER
export HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/config" XDG_STATE_HOME="$tmp/state"
export TMUX_AGENTS_BOARD_PORT=0
export TEST_LOG="$tmp" TMUX_SPAWN_BIN="$tmp/bin" PATH="$tmp/bin:$PATH"
export TMUX_MAIN_SEQUENCE_SOCKET="$sock"
tmux -L "$sock" -f /dev/null new-session -d -s test cat
tmux -L "$sock" has-session || exit 1
socket="$(tmux -L "$sock" display -p '#{socket_path}')"
case "$socket" in ''|*/default) echo unsafe >&2; exit 1 ;; esac
export TMUX="$socket,1,0"
tmux -L "$sock" set -g default-shell /bin/sh
. "$here/tests/helpers/cleanup.sh"
# shellcheck disable=SC2329
cleanup() { local status=$?; if [ "$status" != 0 ]; then
  cat "$tmp/warn" "$tmp/command-warnings" 2>/dev/null || true
  tmux -L "$sock" list-windows -a 2>/dev/null || true
  tmux -L "$sock" list-panes -a -F '#{session_name}:#{window_index} pane=#{pane_id} dead=#{pane_dead} command=#{pane_current_command} agent=#{@agent_id} resume_shell=#{@resume_shell}' 2>/dev/null || true
  printf 'Last returned-shell observation: %s\n' "${shell_observation:-not checked}" >&2
fi
cleanup_test_server || return; rm -rf "$tmp"; }
trap cleanup EXIT
trap 'printf "FAIL main-sequence-restore line %s: %s\n" "$LINENO" "$BASH_COMMAND" >&2' ERR
wait_file() { local i; for ((i=0;i<200;i++)); do [ ! -s "$1" ] || return 0; sleep .05; done; return 1; }

# The first settings lookup runs before this server can load its config.
(
  sock="$sock-cold"
  unset TMUX TMUX_AGENTS_BOARD_PORT TMUX_MAIN_SEQUENCE_STARTUP
  trap 'tmux -L "$sock" kill-server 2>/dev/null || true' EXIT
  printf '%s shell\n' "$tmp/alpha" > "$tmp/cold-projects"
  cold_port="$(python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')"
  mkdir "$tmp/cold-bin"
  export REAL_PYTHON REAL_TMUX
  REAL_PYTHON="$(command -v python3)"
  REAL_TMUX="$(command -v tmux)"
  cat > "$tmp/cold-bin/python3" <<'STUB'
#!/bin/sh
case "$1" in
  */tmux-agents-board-serve.py) printf '%s\n' "$2" > "$TEST_LOG/cold-port" ;;
  *) exec "$REAL_PYTHON" "$@" ;;
esac
STUB
  cat > "$tmp/cold-bin/tmux" <<'STUB'
#!/bin/sh
exec "$REAL_TMUX" -f "$TEST_LOG/cold.conf" "$@"
STUB
  # Rust launches the server directly. Capture that executable at the same boundary.
  cold_rs="${TMUX_AGENTS_RS:-}"
  if [ "${TMUX_AGENTS_IMPL:-}" = rust ]; then
    export REAL_RS="$TMUX_AGENTS_RS"
    cold_rs="$tmp/cold-bin/tmux-agents-rs"
    cat > "$cold_rs" <<'STUB'
#!/bin/sh
if [ "$1" = board-serve ]; then printf '%s\n' "$2" > "$TEST_LOG/cold-port"; exit 0; fi
exec "$REAL_RS" "$@"
STUB
  fi
  chmod +x "$tmp/cold-bin/"*
  cat > "$tmp/cold.conf" <<CONF
set -g default-shell /bin/sh
set -g @tmux_agents_board_port $cold_port
set -g @tmux_agents_main_sequence_startup 'echo started > "$tmp/cold-startup"'
CONF
  PATH="$tmp/cold-bin:$PATH" TMUX_AGENTS_RS="$cold_rs" TMUX_MAIN_SEQUENCE_SOCKET="$sock" TMUX_MAIN_SEQUENCE_CONFIG="$tmp/cold-projects" \
    "$B/tmux-agents" main-sequence --no-attach
  wait_file "$tmp/cold-port"
  actual="$(cat "$tmp/cold-port")"
  [ "$actual" = "$cold_port" ] || { echo "FAIL cold board port: expected $cold_port, got $actual" >&2; exit 1; }
  wait_file "$tmp/cold-startup"
  echo 'PASS cold server loads board port and startup command'
)

export TMUX_MAIN_SEQUENCE_CONFIG="$tmp/projects"
# Expansion belongs to the configured startup command.
# shellcheck disable=SC2016
export TMUX_MAIN_SEQUENCE_STARTUP='printf "startup\n" >> "$TEST_LOG/startup"'
id=11111111-1111-4111-8111-111111111111
next_id=22222222-2222-4222-8222-222222222222
printf '%s\n' "~ name=home resume=$id" "$tmp/alpha name=old 'command=claude --resume $id'" "$tmp/two\\ words name=plain shell" > "$TMUX_MAIN_SEQUENCE_CONFIG"
# Editing a legacy resume row normalizes it before changing the ID.
"$B/tmux-agents" main-sequence set old "resume=$next_id" > "$tmp/migration"
grep -q "role=main resume=$next_id" "$tmp/migration"
"$B/tmux-agents" main-sequence set old "resume=$id" >/dev/null
wait_for() {
  local i
  for ((i=0;i<200;i++)); do if "$@"; then return 0; fi; sleep .05; done
  echo "FAIL condition: $*" >&2
  cat "$TMUX_MAIN_SEQUENCE_CONFIG" >&2
  return 1
}
contains() { grep -q -- "$1" "$TMUX_MAIN_SEQUENCE_CONFIG"; }
absent() { ! contains "$1"; }
"$B/tmux-agents" chain-config set main claude -- --name '{name}' --remote-control '{name}' >/dev/null
# A named future main does not change the adapter used by standalone start main.
. "$B/lib.sh"
. "$B/tmux-agents-chain-profile.sh"
. "$B/tmux-agents-projects.sh"
(
  here="$B"
  root_pane="$(tmux display -p -t test:0 '#{pane_id}')"
  root_id=a111111111111
  tmux set -p -t "$root_pane" @agent test-profile-main
  tmux set -p -t "$root_pane" @agent_id "$root_id"
  tmux set -p -t "$root_pane" @role main
  record_set "$root_id" pane "$root_pane"
  chain_profile_name=future-codex chain_profile_revision=fixture chain_profile_codex_homes=''
  for role in "${CHAIN_ROLES[@]}"; do
    printf -v "chain_$role" %s codex
    printf -v "chain_${role}_args" %s ''
    printf -v "chain_${role}_source" %s profile:future-codex
  done
  chain_profile_publish "$root_id" "$(_chain_profile_encode)"
  export TMUX_PANE="$root_pane" TMUX_AGENTS_ID="$root_id"
  [ "$("$B/tmux-agents" chain-config main)" = codex ]
  # Capture the launcher command without launching its board or agent process.
  # Child chain-config commands still use the real private tmux socket.
  # shellcheck disable=SC2329
  tmux() {
    case "$1" in
      new-window) printf '%s\0' "$@" > "$tmp/project-main-command"; printf '%%fixture\n' ;;
      split-window) printf '%%board\n' ;;
      show-option|show-options) command tmux "$@" ;;
    esac
  }
  projects_start_main "$tmp/alpha" test: fixture "$id" test >/dev/null
  python3 - "$tmp/project-main-command" "$id" <<'PYTEST'
import pathlib, sys
command = pathlib.Path(sys.argv[1]).read_bytes().split(b"\0")[-2].decode()
assert "'--' '--resume' '%s'" % sys.argv[2] in command, command
assert "'--' 'resume'" not in command, command
PYTEST
  TMUX_AGENTS_CHAIN_MAIN=resume-account TMUX_AGENTS_CODEX_HOMES="resume-account=$tmp/account" projects_start_main "$tmp/alpha" test: fixture "$id" test >/dev/null
  python3 - "$tmp/project-main-command" "$id" <<'PYTEST'
import pathlib, sys
command = pathlib.Path(sys.argv[1]).read_bytes().split(b"\0")[-2].decode()
assert "'--' 'resume' '%s'" % sys.argv[2] in command, command
PYTEST
  # An explicit name= row passes --name NAME; a default row leaves it to start main.
  projects_start_main "$tmp/alpha" test: random "$id" test 1 >/dev/null
  python3 - "$tmp/project-main-command" <<'PYTEST'
import pathlib, sys
command = pathlib.Path(sys.argv[1]).read_bytes().split(b"\0")[-2].decode()
assert "'start' 'main' '--name' 'random'" in command, command
PYTEST
  projects_start_main "$tmp/alpha" test: alpha "$id" test 0 >/dev/null
  python3 - "$tmp/project-main-command" <<'PYTEST'
import pathlib, sys
command = pathlib.Path(sys.argv[1]).read_bytes().split(b"\0")[-2].decode()
assert "'--name'" not in command, command
PYTEST
  unset -f tmux
  for option in agent agent_id role; do tmux set -pu -t "$root_pane" "@$option"; done
)
"$B/tmux-agents" main-sequence --no-attach
main="$(tmux display -p -t main:0.0 '#{pane_id}')"
other="$(tmux display -p -t main:1.0 '#{pane_id}')"
wait_file "$tmp/$main.args"
wait_file "$tmp/$other.args"
for pane in "$main" "$other"; do
  tmux capture-pane -p -t "$pane" | grep -q 'FAKE claude'
  [ "$(tmux display -p -t "$pane" '#{@role}')" = main ]
done
python3 - "$tmp/$main.args" "$id" <<'CHECK'
import sys
args=open(sys.argv[1],'rb').read().split(b'\0')[:-1]
assert args[-2:]==[b'--resume',sys.argv[2].encode()],args
assert args[args.index(b'--name')+1]==args[args.index(b'--remote-control')+1]
assert b'{name}' not in args
assert args[args.index(b'--name')+1]==b'home',args
CHECK
[ "$(tmux list-panes -t main:0 -F '#{pane_id}' | wc -l | tr -d ' ')" = 3 ]
tmux list-panes -t main:0 -F '#{pane_left} #{pane_top} #{pane_width} #{pane_height}' > "$tmp/layout"
python3 - "$tmp/layout" <<'CHECK'
import sys
main,board,shell=[list(map(int,l.split())) for l in open(sys.argv[1])]
assert main[0]==0 and abs(main[2]-board[2])<=1,(main,board)
assert board[0]==shell[0] and board[0]>main[0] and board[1]<shell[1],(board,shell)
assert main[3]>board[3] and main[3]>shell[3],(main,board,shell)
CHECK
contains 'name=old role=main resume='
wait_file "$tmp/startup"
"$B/tmux-agents" main-sequence --no-attach
[ "$(cat "$tmp/startup")" = startup ]
echo 'PASS role-aware resume, legacy command migration, home layout and one startup per session'

# Real launch/report recording boundary, including /clear in the same pane.
printf '{"session_id":"%s","prompt":"hello"}\n' "$next_id" | "$B/tmux-agent-report" --pane "$main" --turn-start
wait_for contains "name=home role=main resume=$next_id"
tmux rename-window -t main:0 renamed
wait_for contains "name=renamed role=main resume=$next_id"
# The board/plain shell must not replace the main conversation or directory.
plain="$(tmux display -p -t main:0.2 '#{pane_id}')"
printf '{"session_id":"wrong","prompt":"hello"}\n' | "$B/tmux-agent-report" --pane "$plain" --turn-start
contains "name=renamed role=main resume=$next_id"
# Reordering within the session, including a swap that doesn't change selection.
tmux move-window -s main:1 -t main:5
last_is_old() { [ "$(tail -1 "$TMUX_MAIN_SEQUENCE_CONFIG")" = "$tmp/alpha name=old role=main resume=$id" ]; }
wait_for last_is_old
tmux swap-window -s main:0 -t main:5
# tmux does not notify every swap. The next window switch saves the snapshot.
tmux select-window -t main:2
first_is_old() { [ "$(head -1 "$TMUX_MAIN_SEQUENCE_CONFIG")" = "$tmp/alpha name=old role=main resume=$id" ]; }
wait_for first_is_old
tmux new-window -d -t main:7 -n newly-created -c "$tmp/alpha"
wait_for contains 'name=newly-created shell'
tmux kill-window -t main:7
wait_for absent 'name=newly-created'
echo 'PASS clear/session-ID hook, main-only selection, rename, move, swap, create and close autosave'

# A second client shares the windows and gets the same session-scoped hooks.
# Use the launcher's attachment path with a tmux wrapper intercepting attach only.
mkdir "$tmp/client-bin"
real_tmux="$(command -v tmux)"
printf '#!/bin/sh\ncase "$*" in *attach-session*) exit 0 ;; esac\nexec "%s" "$@"\n' "$real_tmux" > "$tmp/client-bin/tmux"
chmod +x "$tmp/client-bin/tmux"
PATH="$tmp/client-bin:$PATH" "$B/tmux-agents" main-sequence
# The detached group client exists because the wrapper skipped attach/destroy.
tmux rename-window -t main-1:5 through-client
wait_for contains "name=through-client role=main resume=$next_id"
cp "$TMUX_MAIN_SEQUENCE_CONFIG" "$tmp/saved"
tmux new-window -d -t test -n unrelated -c "$tmp/alpha"
# Explicit hook sync on the unrelated session must not acquire a config.
"$B/tmux-agents-project-sync" 'test'
cmp "$tmp/saved" "$TMUX_MAIN_SEQUENCE_CONFIG"
# A no-change hook must leave the existing file/inode intact.
python3 - "$B/tmux-agents-project-sync" "$TMUX_MAIN_SEQUENCE_CONFIG" <<'CHECK'
import os,subprocess,sys
before=os.stat(sys.argv[2])
subprocess.run([sys.argv[1],'main'],check=True)
after=os.stat(sys.argv[2])
assert (before.st_ino,before.st_mtime_ns)==(after.st_ino,after.st_mtime_ns)
CHECK
echo 'PASS grouped client hooks, unrelated session isolation and unchanged snapshot no-op'

# Malformed disk state fails closed even when a valid live session exists.
printf "'unterminated\n" > "$TMUX_MAIN_SEQUENCE_CONFIG"
cp "$TMUX_MAIN_SEQUENCE_CONFIG" "$tmp/broken"
if "$B/tmux-agents-project-sync" main 2> "$tmp/error"; then exit 1; fi
cmp "$tmp/broken" "$TMUX_MAIN_SEQUENCE_CONFIG"
grep -q 'malformed quoting' "$tmp/error"
if "$B/tmux-agents" main-sequence add "$tmp/alpha" 2>/dev/null; then exit 1; fi
cmp "$tmp/broken" "$TMUX_MAIN_SEQUENCE_CONFIG"
cp "$tmp/saved" "$TMUX_MAIN_SEQUENCE_CONFIG"
echo 'PASS malformed config preserves bytes for both autosave and edits'

# Restart from the persisted file: terminate only the test sequence sessions.
# Disable hooks so this simulates a sudden loss without orderly closing saves.
for hook in window-linked window-unlinked window-renamed session-window-changed client-session-changed after-new-window; do
  tmux set-hook -gu "${hook}[46]"
done
tmux kill-session -t =main-1
tmux kill-session -t =main
"$B/tmux-agents" main-sequence --no-attach
restored="$(tmux display -p -t main:2.0 '#{pane_id}')"
wait_file "$tmp/$restored.args"
tmux capture-pane -p -t "$restored" | grep -q 'FAKE claude'
python3 - "$tmp/$restored.args" "$next_id" <<'CHECK'
import sys
args=open(sys.argv[1],'rb').read().split(b'\0')[:-1]
assert args[-2:]==[b'--resume',sys.argv[2].encode()],args
CHECK
[ "$(tmux list-windows -t main -F '#{window_name}')" = $'old\nplain\nthrough-client' ]
echo 'PASS power-loss restart restores saved order, names, directories and latest main session ID'

# Cold boot: the selected named server does not exist at settings-read time.
cleanup_test_server
rm -f "$tmp"/%*.args
unset TMUX TMUX_PANE
SHELL=/bin/sh "$B/tmux-agents" main-sequence --no-attach
tmux -L "$sock" has-session || exit 1
socket="$(tmux -L "$sock" display -p '#{socket_path}')"
case "$socket" in ''|*/default) echo unsafe >&2; exit 1 ;; esac
export TMUX="$socket"
[ "$(tmux list-windows -t main -F '#{window_name}')" = $'old\nplain\nthrough-client' ]
boot_pane="$(tmux display -p -t main:2.0 '#{pane_id}')"
wait_file "$tmp/$boot_pane.args"
wait_for contains "name=through-client role=main resume=$next_id"
echo 'PASS cold boot pins snapshot helpers to the newly created named server'

# Codex reports its replacement thread through the same stable agent identity.
export TMUX_MAIN_SEQUENCE_CONFIG="$tmp/codex-projects" TMUX_MAIN_SEQUENCE_SESSION=codex-sequence
printf '%s name=codex-main role=main\n' "$tmp/alpha" > "$TMUX_MAIN_SEQUENCE_CONFIG"
TMUX_AGENTS_CHAIN_MAIN=codex "$B/tmux-agents" main-sequence --no-attach
codex_pane="$(tmux display -p -t codex-sequence:0.0 '#{pane_id}')"
wait_file "$tmp/$codex_pane.args"
tmux capture-pane -p -t "$codex_pane" | grep -q 'FAKE codex'
codex_agent="$(tmux display -p -t "$codex_pane" '#{@agent_id}')"
"$B/tmux-agent-report" --agent-id "$codex_agent" --codex-notify "{\"type\":\"agent-turn-complete\",\"thread-id\":\"$next_id\",\"input-messages\":[\"hello\"],\"last-assistant-message\":\"done\"}"
wait_for contains "name=codex-main role=main resume=$next_id"
echo 'PASS Codex thread notification saves the current main conversation'

# A plain-shell caller must attach, even though helpers pin TMUX internally.
# The wrapper routes every command to our private socket, never default.
mkdir "$tmp/outside-bin"
cat > "$tmp/outside-bin/tmux" <<'STUB'
#!/bin/sh
case "$*" in
  *attach-session*) printf 'attached\n' > "$TEST_LOG/outside-attach"; exit 0 ;;
  *switch-client*) echo 'outside caller incorrectly switched a client' >&2; exit 1 ;;
esac
exec "$TEST_REAL_TMUX" -L "$TEST_SOCKET" "$@"
STUB
chmod +x "$tmp/outside-bin/tmux"
export TEST_REAL_TMUX="$real_tmux" TEST_SOCKET="$sock"
tmux set-environment -g TEST_REAL_TMUX "$real_tmux"
tmux set-environment -g TEST_SOCKET "$sock"
TMUX='' TMUX_MAIN_SEQUENCE_SOCKET='' TMUX_MAIN_SEQUENCE_SESSION=outside PATH="$tmp/outside-bin:$PATH" "$B/tmux-agents" main-sequence
[ "$(cat "$tmp/outside-attach")" = attached ]
echo 'PASS fresh standalone callers attach instead of switching a nonexistent client'

# Adopt an existing main without sequence metadata, then retain its conversation
# when the agent returns to a shell and the user renames that window.
adopt_pane="$(tmux display -p -t outside:0.0 '#{pane_id}')"
wait_file "$tmp/$adopt_pane.args"
for option in owner pane shell command resume; do
  tmux set-option -wu -t "$adopt_pane" "@main_sequence_$option"
done
TMUX_MAIN_SEQUENCE_SESSION=outside "$B/tmux-agents" main-sequence --no-attach
[ "$(tmux show-option -wqv -t "$adopt_pane" @main_sequence_resume)" = "$next_id" ]
# EOF lets the cat stub exit normally. SIGINT can terminate the outer
# noninteractive launch shell too, after its child has cleared @agent_id.
returned_to_shell() {
  local target="${1:-$adopt_pane}" marks
  if ! marks="$(tmux display -p -t "$target" '#{pane_dead}|#{@agent_id}|#{@resume_shell}|#{pane_current_command}' 2>/dev/null)"; then
    shell_observation="$target missing"
    return 1
  fi
  shell_observation="$target $marks"
  # pane_current_command may report bash, sh or dash for /bin/sh. The next
  # assertion proves shell readiness by executing input, not by guessing a name.
  [ "${marks%|*}" = '0||1' ]
}
# Regression: a failed lookup is not an empty-agent returned shell.
if adopt_pane=%999999999 returned_to_shell; then
  echo 'FAIL missing pane was accepted as a returned shell' >&2
  exit 1
fi
tmux send-keys -t "$adopt_pane" C-d
wait_for returned_to_shell
# Verify the shell actually handles input, rather than racing launcher cleanup.
tmux send-keys -t "$adopt_pane" -l "printf 'returned\n' > '$tmp/returned-shell-ready'"
tmux send-keys -t "$adopt_pane" Enter
wait_file "$tmp/returned-shell-ready"
[ "$(cat "$tmp/returned-shell-ready")" = returned ]
tmux rename-window -t "$adopt_pane" adopted-shell
wait_for contains "name=adopted-shell role=main resume=$next_id"
echo 'PASS adopted mains retain the saved conversation after agent exit and window rename'

# An edited config may include a project that has never had a window. A hook
# saves live changes but must retain that pending row in its configured position.
mkdir "$tmp/skills"
"$B/tmux-agents" main-sequence add "$tmp/skills" --at 2 >/dev/null
# Simulate the first takeover of an existing session without saved history.
tmux set-option -u -t outside @main_sequence_seen
TMUX_MAIN_SEQUENCE_SESSION=outside "$B/tmux-agents" main-sequence --no-attach
tmux rename-window -t "$adopt_pane" adopted-renamed
wait_for contains "name=adopted-renamed role=main resume=$next_id"
contains "$tmp/skills"
[ "$(sed -n '2p' "$TMUX_MAIN_SEQUENCE_CONFIG")" = "$tmp/skills" ]
[ "$(tmux list-windows -t outside -F '#{window_name}')" = adopted-renamed ]
TMUX_MAIN_SEQUENCE_SESSION=outside "$B/tmux-agents" main-sequence --add-missing --no-attach
skills_pane="$(tmux display -p -t outside:1.0 '#{pane_id}')"
wait_file "$tmp/$skills_pane.args"
tmux capture-pane -p -t "$skills_pane" | grep -q 'FAKE claude'
[ "$(tmux display -p -t "$skills_pane" '#{pane_current_path}')" = "$tmp/skills" ]
[ "$(tmux display -p -t "$skills_pane" '#{@role}')" = main ]
contains 'name=skills role=main'
tmux kill-window -t outside:1
wait_for absent 'name=skills'
echo 'PASS unopened configured rows survive takeover/hooks; add-missing opens them before saving; later close removes them'


# Read-only comparison uses its own group without autosave hooks. All panes
# remain cat fixtures; no real agent is started for this inspection.
export TMUX_MAIN_SEQUENCE_SESSION=compare TMUX_MAIN_SEQUENCE_CONFIG="$tmp/diff-projects"
tmux new-session -d -s compare -c "$HOME" cat
tmux set-option -t compare base-index 0
tmux rename-window -t compare:0 home
for spec in '1 alpha' '2 plain' '3 command'; do
  read -r index name <<< "$spec"
  tmux new-window -d -t "compare:$index" -n "$name" -c "$tmp/alpha" cat
done
for index in 0 1; do
  tmux set-option -p -t "compare:$index.0" @role main
  tmux set-option -p -t "compare:$index.0" @agent_id "a00000000000$index"
done
session_records="$XDG_STATE_HOME/tmux-agents/${socket##*/}/sessions"
mkdir -p "$session_records"
printf 'id=%s\nturns=1\n' "$id" > "$session_records/a000000000000"
printf 'id=%s\nturns=1\n' "$next_id" > "$session_records/a000000000001"
tmux set-option -w -t compare:3 @main_sequence_command 'echo hello'
printf '%s\n' "~ name=home resume=$id" "$tmp/alpha name=alpha resume=$next_id" "$tmp/alpha name=plain shell" "$tmp/alpha name=command 'command=echo hello'" > "$TMUX_MAIN_SEQUENCE_CONFIG"
cp "$TMUX_MAIN_SEQUENCE_CONFIG" "$tmp/diff-saved"
"$B/tmux-agents" main-sequence diff > "$tmp/diff-out"
grep -qx '4 match, 0 differ' "$tmp/diff-out"
grep -q 'home  *~  *resume ok' "$tmp/diff-out"
"$B/tmux-agents" main-sequence diff --json > "$tmp/diff-json"
python3 - "$tmp/diff-json" <<'CHECK'
import json,sys
r=json.load(open(sys.argv[1]))
assert (r['match'],r['differ'])==(4,0),r
assert [w['index'] for w in r['rows']]==[0,1,2,3]
assert r['rows'][0]['live']['resume']=='11111111-1111-4111-8111-111111111111'
CHECK
# A surviving client still identifies the group when its base has gone.
tmux new-session -d -t compare -s compare-client
tmux kill-session -t =compare
"$B/tmux-agents" main-sequence diff > "$tmp/diff-out"
grep -qx '4 match, 0 differ' "$tmp/diff-out"
tmux rename-session -t compare-client compare
# Ordering is ordinal, not the literal (possibly sparse) tmux index.
tmux move-window -s compare:3 -t compare:9
"$B/tmux-agents" main-sequence diff > "$tmp/diff-out"
grep -qx '4 match, 0 differ' "$tmp/diff-out"
tmux swap-window -s compare:0 -t compare:1
printf 'turns=0\n' > "$session_records/a000000000001"
if "$B/tmux-agents" main-sequence diff > "$tmp/diff-out"; then exit 1; else [ "$?" = 1 ]; fi
grep -q 'order: config 2, live 1' "$tmp/diff-out"
grep -q 'unknown (no turn yet)' "$tmp/diff-out"
grep -qx '2 match, 2 differ' "$tmp/diff-out"
# A fresh/resumed main with no first turn must differ even without config resume.
sed "s/ resume=$next_id//" "$tmp/diff-saved" > "$TMUX_MAIN_SEQUENCE_CONFIG"
if "$B/tmux-agents" main-sequence diff > "$tmp/diff-out"; then exit 1; else [ "$?" = 1 ]; fi
grep -q 'resume: config none, live unknown (no turn yet)' "$tmp/diff-out"
cat "$tmp/diff-out"
cp "$tmp/diff-saved" "$TMUX_MAIN_SEQUENCE_CONFIG"
# Known changed IDs offer a concrete setter; absent IDs never reuse metadata.
tmux set-option -w -t compare:0 @main_sequence_resume "$next_id"
printf 'id=%s\nturns=2\n' "$id" > "$session_records/a000000000001"
if "$B/tmux-agents" main-sequence diff > "$tmp/diff-out"; then exit 1; else [ "$?" = 1 ]; fi
grep -q "fix: tmux-agents main-sequence set alpha resume=$id" "$tmp/diff-out"
rm "$session_records/a000000000001"
if "$B/tmux-agents" main-sequence diff > "$tmp/diff-out"; then exit 1; else [ "$?" = 1 ]; fi
grep -q 'unknown (no record)' "$tmp/diff-out"
printf 'turns=1\n' > "$session_records/a000000000001"
if "$B/tmux-agents" main-sequence diff > "$tmp/diff-out"; then exit 1; else [ "$?" = 1 ]; fi
grep -q 'unknown (record has no id)' "$tmp/diff-out"
tmux set-option -pu -t compare:0.0 @role
# A renamed main and different directory remain readable in the same row.
tmux rename-window -t compare:1 renamed-home
tmux respawn-pane -k -t compare:1.0 -c "$tmp/alpha" cat
tmux new-window -d -t compare:10 -n extra -c "$tmp/alpha" cat
printf '%s\n' "$tmp/two\\ words name=missing role=main" >> "$TMUX_MAIN_SEQUENCE_CONFIG"
tmux set-option -w -t compare:9 @main_sequence_command 'echo changed'
if "$B/tmux-agents" main-sequence diff --json > "$tmp/diff-json"; then exit 1; else [ "$?" = 1 ]; fi
python3 - "$tmp/diff-json" <<'CHECK'
import json,sys
r=json.load(open(sys.argv[1])); rows={w['name']:w for w in r['rows']}
assert 'role=main missing (shell/command window)' in rows['alpha']['issues'],r
assert rows['missing']['issues']==['missing live window'],r
assert rows['extra']['issues']==['not in config'],r
assert any(s.startswith('command:') for s in rows['command']['issues']),r
CHECK
# Rename detection uses an unambiguous directory, tested separately from cwd drift.
tmux respawn-pane -k -t compare:1.0 -c "$HOME" cat
if "$B/tmux-agents" main-sequence diff > "$tmp/diff-out"; then exit 1; else [ "$?" = 1 ]; fi
grep -q 'name: config home, live renamed-home' "$tmp/diff-out"
tmux rename-window -t compare:1 home
tmux respawn-pane -k -t compare:1.0 -c "$tmp/alpha" cat
if "$B/tmux-agents" main-sequence diff > "$tmp/diff-out"; then exit 1; else [ "$?" = 1 ]; fi
grep -q 'directory: config' "$tmp/diff-out"
cat "$tmp/diff-out"
# Inspection preserves config bytes, inode, metadata and hooks, including errors.
python3 - "$B/tmux-agents" "$TMUX_MAIN_SEQUENCE_CONFIG" <<'CHECK'
import os,subprocess,sys
cmd,path=sys.argv[1:]
def snapshot():
    st=os.stat(path)
    return (open(path,'rb').read(),st.st_ino,st.st_mtime_ns,
            subprocess.check_output(['tmux','show-hooks','-t','compare']),
            subprocess.check_output(['tmux','show-options','-w','-t','compare:0']))
before=snapshot()
p=subprocess.run([cmd,'main-sequence','diff'],capture_output=True)
assert p.returncode==1 and b'\x1b' not in p.stdout,p
assert snapshot()==before
assert not os.path.exists(path+'.lock')
CHECK
if "$B/tmux-agents" main-sequence diff --bad 2>/dev/null; then exit 1; else [ "$?" = 2 ]; fi
if TMUX_MAIN_SEQUENCE_SESSION=absent "$B/tmux-agents" main-sequence diff 2>/dev/null; then exit 1; else [ "$?" = 2 ]; fi
printf "'unterminated\n" > "$TMUX_MAIN_SEQUENCE_CONFIG"
if "$B/tmux-agents" main-sequence diff 2> "$tmp/diff-error"; then exit 1; else [ "$?" = 2 ]; fi
grep -q 'malformed quoting' "$tmp/diff-error"
echo 'PASS read-only diff: matching/group fallback, sparse indices, order, IDs, turns=0, plain windows, rename, directory, missing/extra, JSON and errors'
