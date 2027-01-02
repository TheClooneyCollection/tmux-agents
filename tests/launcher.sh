#!/usr/bin/env bash
# Launcher argv, shared hooks, profile pinning, lifecycle and chain, isolated.
# Commands and literal argv below intentionally contain unexpanded dollars.
# shellcheck disable=SC2016
set -eu
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
B="$here/bin"
sock="tmux-agents-launcher-$$"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-agents-launcher.XXXXXX")"
mkdir -p "$tmp/bin"
for a in claude codex; do
  cat > "$tmp/bin/$a" <<'STUB'
#!/usr/bin/env bash
printf '%s\n' "${CLAUDECODE-unset}" > "$TEST_LOG/$TMUX_PANE.claudecode"
printf 'FAKE %s\n' "${0##*/}"
printf '%s\0' "$@" > "$TEST_LOG/$TMUX_PANE.args"
printf '%s\n' "${CODEX_HOME:-}" > "$TEST_LOG/$TMUX_PANE.home"
python3 - "$TEST_LOG/$TMUX_PANE.env" <<'ENV'
import json, os, sys
with open(sys.argv[1] + ".daemon", "w") as f:
    json.dump({k: os.environ[k] for k in ("TMUX_PANE", "TMUX_AGENTS_ID", "TMUX_AGENTS_PINNED", "TMUX_AGENTS_DEPTH",
                                          "TMUX_AGENTS_KIND") if k in os.environ}, f)
keys = ['TMUX_AGENTS_CHAIN_MAIN', 'TMUX_AGENTS_CHAIN_SECONDARY', 'TMUX_AGENTS_CHAIN_WORKER', 'TMUX_AGENTS_CODEX_HOMES']
with open(sys.argv[1], 'w') as f:
    json.dump({k: os.environ.get(k, '') for k in keys}, f)
ENV
printf '%s\n' "${TMUX_AGENTS_NAME_FORMAT-unset}" > "$TEST_LOG/$TMUX_PANE.name-format"
printf '%s\n' "${TMUX_START_NAME_EXACT-unset}" > "$TEST_LOG/$TMUX_PANE.name-marker"
printf '%s\n' "${TMUX_START_CHAIN_WORK-unset}" > "$TEST_LOG/$TMUX_PANE.chain-marker"
tmux display -p -t "$TMUX_PANE" '#{@tracked} #{@agent_id} #{@started}' > "$TEST_LOG/$TMUX_PANE.init"
while IFS= read -r line; do [ "$line" != exit ] || exit 7; done
STUB
  chmod +x "$tmp/bin/$a"
done
unset TMUX_AGENTS_NAME_FORMAT TMUX_START_NAME_EXACT TMUX_START_CHAIN_WORK
unset TMUX_AGENTS_CHAIN_MAIN TMUX_AGENTS_CHAIN_SECONDARY TMUX_AGENTS_CHAIN_WORKER
export HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/config"
mkdir -p "$HOME" "$XDG_CONFIG_HOME"
export XDG_STATE_HOME="$tmp/state" TMUX_SPAWN_BIN="$tmp/bin" TEST_LOG="$tmp"
export TMUX_AGENTS_CODEX_HOMES="extra=$tmp/profile"
tmux -L "$sock" -f /dev/null new-session -d -s work -x 180 -y 70 -c "$tmp" cat
tmux -L "$sock" has-session || { echo 'ABORT: test server not up'; exit 1; }
S="$(tmux -L "$sock" display -p '#{socket_path}')"
case "$S" in ''|*/default) echo 'ABORT: unsafe socket'; tmux -L "$sock" kill-server; exit 1 ;; esac
export TMUX="$S,1,0"
. "$here/tests/helpers/cleanup.sh"
# shellcheck disable=SC2329
cleanup() { cleanup_test_server || return; rm -rf "$tmp"; }
trap cleanup EXIT
tmux set -g default-shell /bin/sh
tmux set -g @tmux_agents_name_format prefixed
. "$here/tests/helpers/fixtures.sh"
fail=0
check() { local label="$1"; shift; if "$@"; then echo "ok    $label"; else echo "FAIL  $label"; fail=1; fi; }
wait_file() { local i; for ((i=0;i<100;i++)); do [ ! -s "$1" ] || return 0; sleep .05; done; return 1; }
info() { tmux display -p -t "$1" "#{@$2}"; }
tmux set -p -t %0 @agent_id a000000000088
if TMUX_PANE=%0 "$B/tmux-agents-start" codex </dev/null 2>"$tmp/claim-error"; then
  check 'start refuses a conflicting pane ID' false
fi
check 'start explains a conflicting pane ID' grep -q 'identity.*%0' "$tmp/claim-error"
check 'start preserves the previous ID' test "$(pane_agent_id %0)" = a000000000088
tmux set -pu -t %0 @agent_id
# Current-pane invocation returns to its calling shell even on agent failure.
# The test server uses /bin/sh (dash on Linux), so Bash %q is not portable.
cmd="$(python3 - "$B/tmux-agents-start" <<'PYARGV'
import shlex, sys
print(shlex.join(['env', 'CLAUDECODE=parent', 'TMUX_AGENTS_NAME_FORMAT=exact', sys.argv[1],
                  'claude', '--name', 'exactness', '--', 'space here', '',
                  'quote" $value; *', 'line\nbreak']))
PYARGV
)"
new="$(tmux new-window -d -P -F '#{pane_id}' -c "$tmp" "$cmd; echo SHELL_RETURN; exec cat")"
wait_file "$tmp/$new.init"
check 'nested Claude starts without parent marker' test "$(cat "$tmp/$new.claudecode")" = unset
check 'current pane preserves genuine user name-format environment' test "$(cat "$tmp/$new.name-format")" = exact
check 'current pane has no internal name marker' test "$(cat "$tmp/$new.name-marker")" = unset
check 'stub reports its marker' bash -c 'tmux capture-pane -p -t "$1" | grep -q "FAKE claude"' _ "$new"
check 'tracked, identity and work initialized before child' grep -Eq '^1 a[0-9a-f]{12} [0-9]+$' "$tmp/$new.init"
python3 - "$tmp/$new.args" <<'PY'
import sys,json
args=open(sys.argv[1],'rb').read().split(b'\0')[:-1]
assert args[-4:]==[b'space here',b'',b'quote" $value; *',b'line\nbreak'],args
assert b'--permission-mode' not in args
hooks=json.loads(args[args.index(b'--settings')+1]); assert set(hooks['hooks'])=={'Notification','ElicitationResult','PreToolUse','PostToolUse','PostToolUseFailure','UserPromptSubmit','Stop','StopFailure'}
note={g['matcher']:g['hooks'][0]['command'].rsplit(' ',1)[-1] for g in hooks['hooks']['Notification']}
assert note=={'permission_prompt':'on','elicitation_dialog|elicitation_url_dialog':'--asking','elicitation_complete|elicitation_response':'--tool-end'},note
h=lambda e: hooks['hooks'][e][0]['hooks'][0]['command'].rsplit(' ',1)[-1]
assert [h(e) for e in ('ElicitationResult','PreToolUse','PostToolUse','PostToolUseFailure','Stop','StopFailure')]==['--tool-end','--tool-start','--tool-end','--tool-end','--turn-end','--turn-end'],hooks
PY
check 'Claude argv exactness, hooks and default permission mode' test "$?" = 0
# start stays as a Bash foreground wrapper while the real agent runs below it.
# Only macOS tmux reports that wrapper as the pane command; Linux tmux reads
# the foreground process group differently, so check the precondition there
# only. The rename checks below must pass on both.
wrapper_check() { [ "$(uname)" != Darwin ] || check "$1" test "$(pane_command "$2")" = bash; }
wrapper_check 'Claude launcher exposes the wrapper command' "$new"
claude_name="claude-${tmp##*/}-main"
check 'rename uses recorded Claude kind through wrapper' "$B/tmux-rename" --from exactness exactness main
check 'Claude rename retains kind prefix' test "$(pane_name "$new")" = "$claude_name"
check 'rename accepts a prefixed Claude task' "$B/tmux-rename" --from "$claude_name" "$claude_name" "$claude_name"
check 'Claude prefix is added again' test "$(pane_name "$new")" = "claude-${tmp##*/}-$claude_name"
check 'suggested name uses recorded Claude kind' test "$(suggest_name "$new")" = "claude-${tmp##*/}-1"
tmux set-option -pu -t "$new" @agent
check 'self lookup auto-names recorded wrapper pane' test "$(FROM_PANE=not-yet-named TMUX_PANE="$new" TMUX_AGENTS_ID="$(pane_agent_id "$new")" self_pane)" = "$new"
check 'self lookup preserves Claude prefix' test "$(pane_name "$new")" = "claude-${tmp##*/}-1"
# Invalid/stale records use the same current-command fallback as no record.
for stale_kind in missing-agent-xyz codex-removed ''; do
  record_set "$(pane_agent_id "$new")" kind "$stale_kind"
  check "unknown kind '$stale_kind' renames using wrapper fallback" "$B/tmux-rename" "$(pane_name "$new")" fallback
  check "unknown kind '$stale_kind' does not invent codex prefix" test "$(pane_name "$new")" = "${tmp##*/}-fallback"
  check "unknown kind '$stale_kind' auto-name uses wrapper fallback" test "$(suggest_name "$new")" = "${tmp##*/}-1"
done
record_set "$(pane_agent_id "$new")" kind claude

check 'plain Claude with opaque arguments begins idle' test "$(info "$new" state)" = idle
check 'plain Claude has no active clock' test -z "$(info "$new" turn_start)"
check 'plain Claude starts with zero work' test "$(info "$new" worked)" = 0
/usr/bin/perl -MJSON::PP -e 'print encode_json({prompt=>$ARGV[0]})' "$(notice_body parent information agent)" | "$B/tmux-agent-report" --pane "$new" --turn-start
check 'notice hook starts idle launcher turn' test "$(info "$new" state)" = working
check 'notice hook starts clock' test -n "$(info "$new" turn_start)"
"$B/tmux-agent-report" --pane "$new" --turn-end </dev/null
check 'notice turn ends idle' test "$(info "$new" state)" = idle
printf '%s\n' '{"prompt":"perform the task"}' | "$B/tmux-agent-report" --pane "$new" --turn-start
check 'real turn-start wakes idle launcher' test "$(info "$new" state)" = working
check 'real turn-start starts clock' test -n "$(info "$new" turn_start)"
TMUX_PANE="$new" TMUX_AGENTS_ID="$(pane_agent_id "$new")" "$B/tmux-agents" status > "$tmp/hooked-status"
"$B/tmux-agent-report" --from "$(pane_name "$new")" --needs-you 'Await answer' > "$tmp/hooked-report" 2> "$tmp/hooked-warning"
check 'launcher status has no hook warning' test "$(grep -c 'WARNING: launch hooks not verified' "$tmp/hooked-status")" = 0
check 'launcher needs-you has no hook warning' test "$(grep -c 'WARNING: launch hooks not verified' "$tmp/hooked-warning")" = 0
"$B/tmux-agent-report" --from "$(pane_name "$new")" 'Continue' >/dev/null
aid="$(info "$new" agent_id)"
# Notice turns now contribute real elapsed time; preserve their accrued total.
prior_work="$(info "$new" worked)"
tmux set-option -p -t "$new" @turn_start 100
agent_save_work "$new" 105
add_peer %0 "$new"
add_peer "$new" %0
tmux set-option -p -t %0 @parent "$new"
tmux set-option -p -t "$new" @attention_since 1
# Turn markers must be removed before this pane is a shell.
for marker in turn_began last_delivered; do
  tmux set -p -t "$new" "@$marker" 1
done
tmux send-keys -t "$new" exit Enter
for ((i=0;i<100;i++)); do tmux capture-pane -p -t "$new" | grep -q SHELL_RETURN && break; sleep .05; done
check 'child exit clears identity' test -z "$(info "$new" agent_id)"
check 'child exit clears launch provenance' test -z "$(info "$new" launch_hooks)"
check 'child exit clears tracking' test -z "$(info "$new" tracked)"
for marker in turn_began last_delivered; do
  check "exit clears $marker before shell reuse" test -z "$(info "$new" "$marker")"
done
check 'exit removes peer relationship' test -z "$(info %0 peers)"
check 'exit detaches children from reused shell pane' test -z "$(info %0 parent)"
check 'exit clears attention marker' test -z "$(info "$new" attention_since)"
check 'record retains worked time' test "$(record_get "$aid" worked)" = "$((prior_work + 5))"
check 'record closed' test -n "$(record_get "$aid" closed)"
check 'record tagged top-level' test "$(record_get "$aid" launcher)" = 1
check 'top-level omitted from resumable subagents' bash -c '! "$1/tmux-spawn" --list-closed | grep -q "$2"' _ "$B" "$aid"
for ((i=0;i<100;i++)); do tmux capture-pane -p -t "$new" | grep -q SHELL_RETURN && break; sleep .05; done
check 'caller resumes after child exit' bash -c 'tmux capture-pane -p -t "$1" | grep -q SHELL_RETURN' _ "$new"
resume_name="$(record_get "$aid" name)"
resume_sid="$(record_get "$aid" id)"
check 'top-level Claude prints an exact resume command' bash -c 'tmux capture-pane -pJ -S - -t "$1" | grep -Fq "$2"' _ "$new" \
  "Resume this session with: tmux-agents start claude --name $resume_name --exact -- --resume $resume_sid"
check 'top-level Codex picker hint omits unknown session id' test \
  "$(print_top_level_resume_hint codex codex-test '')" = \
  'Resume this session with: tmux-agents start codex --name codex-test --exact -- resume'
for config in "$tmp/profile" "$HOME/.codex"; do
  mkdir -p "$config"
  printf '%s\n' '[mcp_servers.tmux-agents]' 'command = "tmux-agents"' 'args = ["mcp"]' > "$config/config.toml"
done
cmd="$(python3 - "$B/tmux-agents-start" <<'PYARGV'
import shlex, sys
print(shlex.join(['env', 'TMUX_AGENTS_ID=1', 'TMUX_AGENTS_DEPTH=7', 'TMUX_AGENTS_KIND=foreign',
                  sys.argv[1], 'extra', '--name', 'profile', '--',
                  '--resume', 'thread with spaces']))
PYARGV
)"
pane="$(tmux new-window -d -P -F '#{pane_id}' -c "$tmp" "$cmd; exec cat")"
wait_file "$tmp/$pane.init"
check 'current pane formats profile name' test "$(info "$pane" agent)" = "codex-${tmp##*/}-profile"
check 'profile preserves default name-format environment' test "$(cat "$tmp/$pane.name-format")" = unset
check 'profile has no internal name marker' test "$(cat "$tmp/$pane.name-marker")" = unset
check 'Codex stub marker' bash -c 'tmux capture-pane -p -t "$1" | grep -q "FAKE codex"' _ "$pane"
check 'plain profile with opaque arguments begins idle' test "$(info "$pane" state)" = idle
check 'plain profile has no active clock' test -z "$(info "$pane" turn_start)"
check 'profile has no internal chain marker' test "$(cat "$tmp/$pane.chain-marker")" = unset
wrapper_check 'profile launcher exposes the wrapper command' "$pane"
profile_name="codex-${tmp##*/}-profile"
check 'rename profile from Claude uses target kind' env TMUX_AGENTS_KIND=claude "$B/tmux-rename" "$profile_name" renamed
check 'profile rename uses codex prefix' test "$(pane_name "$pane")" = "codex-${tmp##*/}-renamed"
check 'suggested profile name uses codex prefix' test "$(suggest_name "$pane")" = "codex-${tmp##*/}-1"
check 'restore profile label' "$B/tmux-rename" "$(pane_name "$pane")" profile
# A non-codex-prefixed profile is recognised through the tmux option too.
tmux set-option -g @tmux_agents_codex_homes "extra=$tmp/profile"
check 'option-only profile rename' env TMUX_AGENTS_CODEX_HOMES= "$B/tmux-rename" "$profile_name" option-profile
check 'option-only profile keeps codex prefix' test "$(pane_name "$pane")" = "codex-${tmp##*/}-option-profile"
check 'option-only profile auto-name' test "$(TMUX_AGENTS_CODEX_HOMES='' suggest_name "$pane")" = "codex-${tmp##*/}-1"
# A nonempty environment mapping overrides the option and removes extra.
check 'removed profile rename falls back' env TMUX_AGENTS_CODEX_HOMES="remaining=$tmp/profile" "$B/tmux-rename" "$(pane_name "$pane")" removed-profile
check 'removed profile does not retain codex prefix' test "$(pane_name "$pane")" = "${tmp##*/}-removed-profile"
check 'removed profile auto-name falls back' test "$(TMUX_AGENTS_CODEX_HOMES="remaining=$tmp/profile" suggest_name "$pane")" = "${tmp##*/}-1"
check 'restore configured profile label' "$B/tmux-rename" "$(pane_name "$pane")" profile
tmux set-option -gu @tmux_agents_codex_homes

check 'profile CODEX_HOME' test "$(cat "$tmp/$pane.home")" = "$tmp/profile"
check 'profile independent parent' test -z "$(info "$pane" parent)"
check 'profile independent peers' test -z "$(info "$pane" peers)"
# Replay the stub's policy over an unrelated command process.
"$B/tmux-spawn" codex --from "$profile_name" --exact --name pin-child </dev/null >/dev/null
child="$(find_pane pin-child)"
wait_file "$tmp/$child.init"
python3 - "$B" "$tmp" "$pane" "$profile_name" "$child" <<'PINS'
import json, os, subprocess, sys
from pathlib import Path
bin_dir, root, parent, name, child = sys.argv[1:]
for pane, expected in [(parent, name), (child, "pin-child")]:
    args = (Path(root) / (pane + ".args")).read_bytes().split(b"\0")
    env = dict(os.environ, TMUX_PANE="%0", TMUX="/missing,0,0", TMUX_AGENTS_DEPTH="0", TMUX_AGENTS_ID="",
               TMUX_AGENTS_KIND="claude", CODEX_HOME="/foreign")
    for arg in args:
        if arg.startswith(b"shell_environment_policy.set."):
            key, value = arg.decode().split("=", 1)
            env[key.split(".")[-1]] = json.loads(value)
    mcp = {}
    for i, arg in enumerate(args):
        if arg.startswith(b"mcp_servers.tmux-agents.env."):
            assert args[i-1] == b"-c"
            key, value = arg.decode().split("=", 1)
            mcp[key.split(".")[-1]] = json.loads(value)
    assert mcp == {k: env[k] for k in ("TMUX", "TMUX_PANE", "TMUX_AGENTS_ID")}, mcp
    assert env["TMUX"].split(",")[0] == os.environ["TMUX"].split(",")[0]
    assert env["TMUX_AGENTS_ID"] == (Path(root) / (pane + ".init")).read_text().split()[1]
    assert subprocess.check_output([bin_dir + "/tmux-peers", "--me"], env=env, text=True).strip() == expected
    if pane == parent:
        subprocess.run([bin_dir + "/tmux-spawn", "--plain", "--exact", "--name", "kind-child"],
                       env=env, stdin=subprocess.DEVNULL, check=True)
env["TMUX_AGENTS_MAX_DEPTH"] = "1"
result = subprocess.run([bin_dir + "/tmux-spawn", "codex", "--name", "blocked"],
                        env=env, stdin=subprocess.DEVNULL, capture_output=True, text=True)
assert result.returncode and "depth limit" in result.stderr, result
result = subprocess.run([bin_dir + "/tmux-spawn", "codex", "--from", name],
                        env=env, stdin=subprocess.DEVNULL, capture_output=True, text=True)
assert result.returncode and "pinned pane" in result.stderr, result
# Legacy or stale pins cannot authorize a shallower caller via explicit --from.
del env["TMUX_AGENTS_ID"]
for claim in ({"TMUX_AGENTS_PINNED": "1"}, {"TMUX_AGENTS_ID": "a000000000099"}):
    result = subprocess.run([bin_dir + "/tmux-spawn", "codex", "--from", name],
                            env=dict(env, **claim), stdin=subprocess.DEVNULL, capture_output=True, text=True)
    assert result.returncode and "pinned pane" in result.stderr, result
PINS
kind_child="$(find_pane kind-child)"
wait_file "$tmp/$kind_child.init"
check 'recorded profile wins over foreign kind and home' test "$(cat "$tmp/$kind_child.home")" = "$tmp/profile"
"$B/tmux-dismiss" --from "$profile_name" kind-child >/dev/null
# A daemon started by the profile must not mark a later unwrapped caller as pinned.
tmux set-environment -g CLAUDECODE parent
python3 - "$B" "$tmp" "$pane" "$child" <<'DAEMON'
import json, os, subprocess, sys
from pathlib import Path
bin_dir, root, parent, child = sys.argv[1:]
for pane in (parent, child):
    identity = json.loads((Path(root) / (pane + ".env.daemon")).read_text())
    assert identity == {"TMUX_PANE": pane}, identity
daemon = dict(os.environ)
daemon.update(json.loads((Path(root) / (parent + ".env.daemon")).read_text()))
subprocess.run([bin_dir + "/tmux-spawn", "claude", "--from", "pin-child", "--exact", "--name", "nested"],
               env=daemon, stdin=subprocess.DEVNULL, check=True)
DAEMON
nested="$(find_pane nested)"
wait_file "$tmp/$nested.init"
check 'spawn clears inherited CLAUDECODE' test "$(cat "$tmp/$nested.claudecode")" = unset
check 'nested Claude exports its own ID' test "$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["TMUX_AGENTS_ID"])' "$tmp/$nested.env.daemon")" = "$(pane_agent_id "$nested")"
tmux set-environment -gu CLAUDECODE
"$B/tmux-dismiss" --from pin-child nested >/dev/null
# Reusing a Codex record for Claude must erase its old preference snapshot.
child_id="$(pane_agent_id "$child")"
check 'child has Codex preferences' test -n "$(record_get "$child_id" codex_preferences)"
( here="$B"; TMUX_PANE="$child" build_agent_command claude spawn )
check 'Claude relaunch clears Codex preferences' test -z "$(record_get "$child_id" codex_preferences)"
record_set "$child_id" codex_preferences ""
check 'missing snapshot discards foreign role and args' test "$(TMUX_PANE="$child" TMUX_AGENTS_ID="$child_id" \
  TMUX_AGENTS_CHAIN_WORKER=claude TMUX_AGENTS_CHAIN_WORKER_ARGS=foreign "$B/tmux-agents" chain-config worker --args)" = "$(TMUX_PANE="$child" "$B/tmux-agents" chain-config worker --args)"
record_set "$(pane_agent_id "$child")" depth ""
if TMUX_PANE="$child" TMUX_AGENTS_ID="$child_id" TMUX_AGENTS_DEPTH=0 "$B/tmux-spawn" codex --name missing-depth </dev/null 2>"$tmp/depth-error"; then
  check 'missing depth cannot bypass limit' false
fi
check 'missing depth fails closed for pinned child' grep -Fq 'cannot verify' "$tmp/depth-error"
for claim in TMUX_AGENTS_PINNED=1 TMUX_AGENTS_ID=a000000000099; do
  if env "$claim" TMUX_PANE="$child" TMUX_AGENTS_DEPTH=0 "$B/tmux-spawn" codex --from pin-child --name missing-depth </dev/null 2>"$tmp/depth-error"; then
    check "$claim cannot borrow daemon depth" false
  fi
  check "$claim refuses missing child depth" grep -Fq 'cannot verify' "$tmp/depth-error"
done
"$B/tmux-dismiss" --from "$profile_name" pin-child >/dev/null
python3 - "$tmp/$pane.args" "$pane" <<'PY'
import sys,json
args=open(sys.argv[1],'rb').read().split(b'\0')[:-1]
notify=next(a for a in args if a.startswith(b'notify='))
notify=json.loads(notify.split(b'=',1)[1])
# The report command is one word (a stub) or three (binary, __unit, unit).
i=notify.index('--agent-id')
assert i in (1, 3) and notify[-1]=='--codex-notify' and len(notify)==i+3
assert notify[i+1].startswith('a') and len(notify[i+1])==13
assert not any(b'approvals_reviewer' in a for a in args)
assert any(b'notify=[' in a for a in args)
assert ('shell_environment_policy.set.TMUX_PANE="'+sys.argv[2]+'"').encode() in args
assert sum(a.startswith(b"shell_environment_policy.set.") for a in args) == 4
assert args[-2:]==[b'--resume',b'thread with spaces']
PY
check 'Codex pins, notify, passthrough and default approvals' test "$?" = 0
python3 - "$tmp/$pane.args" "$pane" <<'PYTEST'
import json,subprocess,sys
args=open(sys.argv[1],'rb').read().split(b'\0')[:-1]
notify=json.loads(next(a for a in args if a.startswith(b'notify=')).split(b'=',1)[1])
subprocess.run(notify+[json.dumps({'type':'agent-turn-complete','thread-id':'launcher-first-thread','input-messages':['plain user prompt'],'last-assistant-message':'Finished'})],check=True)
# Rename notices are real delivered turns. A callback from the earlier plain
# prompt must not finish the newer paste; then complete the turn that saw it.
pane=sys.argv[2]
def option(key):
    return subprocess.check_output(['tmux','show','-pqv','-t',pane,'@'+key],text=True).strip()
token=option('last_delivered')
assert token and option('state')=='working'
name=option('agent')
notice=f'[notice from tmux-rename to {name} via tmux-ask · {token}]'
subprocess.run(notify+[json.dumps({'type':'agent-turn-complete','thread-id':'launcher-first-thread',
    'input-messages':[notice],'last-assistant-message':'Noted'})],check=True)
PYTEST
check 'matching rename notify completes launcher turn idle' test "$(info "$pane" state)" = idle
check 'notice turns record worked time' test "$(info "$pane" worked)" -ge 0
check 'matching notify closes notice turn clock' test -z "$(info "$pane" turn_start)"
check 'completed prompt clears attention' test -z "$(info "$pane" attention_since)"
check 'actual launcher notify saves conversation' test "$(record_get "$(info "$pane" agent_id)" id)" = launcher-first-thread
tmux send-keys -t "$pane" exit Enter
resume_name="$(record_get "$(info "$pane" agent_id)" name)"
for ((i=0;i<100;i++)); do
  tmux capture-pane -pJ -S - -t "$pane" | grep -Fq -- "-- resume launcher-first-thread" && break
  sleep .05
done
check 'top-level Codex prints a resume command' bash -c 'tmux capture-pane -pJ -S - -t "$1" | grep -Fq "$2"' _ "$pane" \
  "Resume this session with: tmux-agents start extra --name $resume_name --exact -- resume launcher-first-thread"
TMUX_PANE=%0 "$B/tmux-agents-start" chain --new-window "$tmp" --worker extra
chain="$(tmux display -p '#{pane_id}')"
wait_file "$tmp/$chain.init"
check 'chain does not force agent name-format environment' test "$(cat "$tmp/$chain.name-format")" = unset
check 'chain consumes internal name marker' test "$(cat "$tmp/$chain.name-marker")" = unset
check 'chain window basename' test "$(tmux display -p -t "$chain" '#{window_name}')" = "${tmp##*/}"
check 'chain initial prompt begins working' test "$(info "$chain" state)" = working
check 'chain initial prompt starts clock' test -n "$(info "$chain" turn_start)"
check 'chain consumes its internal work marker' test "$(cat "$tmp/$chain.chain-marker")" = unset
check 'chain starts Claude' bash -c 'tmux capture-pane -p -t "$1" | grep -q "FAKE claude"' _ "$chain"
python3 - "$tmp/$chain.args" <<'PY'
import sys
args=open(sys.argv[1],'rb').read().split(b'\0')[:-1]
prompt=args[-1].decode().lower()
assert 'role snapshot (role, agent, args, source):' in prompt
assert all(role in prompt for role in ['main', 'designer', 'interface', 'worker', 'reviewer', 'runner', 'researcher'])
assert 'extra' in prompt and 'explicit' in prompt and 'default' in prompt
PY
check 'chain initial prompt includes worker' test "$?" = 0
# Invalid roles are rejected before new-window, without changing the source pane.
chain_before="$(tmux list-panes -a -F '#{pane_id} #{@agent_id} #{@tracked}')"
for role in main secondary worker; do
  if TMUX_PANE=%0 "$B/tmux-agents" start chain --new-window "$tmp" "--$role" missing >"$tmp/error" 2>&1; then
    check "unknown $role rejected before launch" false
  fi
  check "invalid $role creates no window or identity" test "$(tmux list-panes -a -F '#{pane_id} #{@agent_id} #{@tracked}')" = "$chain_before"
done
# Argument errors name the offending word, also after --, and keep the window list.
# Called through check.
# shellcheck disable=SC2329
chain_usage() {
  local want="$1"; shift
  ! TMUX_PANE=%0 "$B/tmux-agents" start chain "$@" >"$tmp/error" 2>&1 &&
    grep -Fqx "tmux-agents-start: $want" "$tmp/error" &&
    test "$(tmux list-panes -a -F '#{pane_id} #{@agent_id} #{@tracked}')" = "$chain_before"
}
check 'start chain a b names the extra word' chain_usage "unexpected argument 'b' found" a b
check 'start chain a -- b names the extra word' chain_usage "unexpected argument 'b' found" a -- b
check 'start chain empty --name is refused' chain_usage "invalid value '' for '--name <NAME>': the value must not be empty" --name ''
# Each chain carries its own caller environment, not the tmux server's stale map.
# The second chain snapshots the resolved worker option, even while the
# server advertises a stale role environment.
tmux set -g @tmux_agents_chain_worker claude
tmux set-environment -g TMUX_AGENTS_CHAIN_WORKER stale-worker
tmux set-environment -g TMUX_AGENTS_CODEX_HOMES 'stale=/does/not/exist'
home_a="$tmp/账户甲-home'a\"slash\\one"
home_b="$tmp/账户乙-home'b\"slash\\two"
map_a="extra=$home_a"
map_b="extra=$home_b"
TMUX_PANE=%0 TMUX_AGENTS_CHAIN_MAIN=extra TMUX_AGENTS_CHAIN_SECONDARY=codex TMUX_AGENTS_CHAIN_WORKER=extra TMUX_AGENTS_CODEX_HOMES="$map_a" "$B/tmux-agents" start chain --new-window "$tmp"
chain_a="$(tmux display -p '#{pane_id}')"
wait_file "$tmp/$chain_a.init"
TMUX_PANE=%0 TMUX_AGENTS_CHAIN_MAIN=codex TMUX_AGENTS_CHAIN_SECONDARY=extra TMUX_AGENTS_CODEX_HOMES="$map_b" "$B/tmux-agents" start chain --new-window "$tmp"
chain_b="$(tmux display -p '#{pane_id}')"
wait_file "$tmp/$chain_b.init"
for chain_codex in "$chain_a" "$chain_b"; do
  check 'configured chain Codex stub ready' bash -c 'tmux capture-pane -p -S - -t "$1" | grep -q "FAKE codex"' _ "$chain_codex"
  check 'Codex main starts working' test "$(info "$chain_codex" state)" = working
  check 'Codex main starts clock' test -n "$(info "$chain_codex" turn_start)"
done
check 'profile main retains quoted CODEX_HOME' test "$(cat "$tmp/$chain_a.home")" = "$home_a"
python3 - "$tmp" "$chain_a" "$chain_b" "$map_a" "$map_b" "$B" <<'PYTEST'
import json, os, subprocess, sys
from pathlib import Path
root=Path(sys.argv[1])
for pane, main, secondary, worker, homes in [
    (sys.argv[2], 'extra', 'codex', 'extra', sys.argv[4]),
    (sys.argv[3], 'codex', 'extra', 'claude', sys.argv[5]),
]:
    args=(root/(pane+'.args')).read_bytes().split(b'\0')[:-1]
    env=json.loads((root/(pane+'.env')).read_text())
    expected=dict(TMUX_AGENTS_CHAIN_MAIN=main, TMUX_AGENTS_CHAIN_SECONDARY=secondary,
                  TMUX_AGENTS_CHAIN_WORKER=worker, TMUX_AGENTS_CODEX_HOMES=homes)
    assert env==expected, (env, expected)
    pins={}
    for arg in args:
        if arg.startswith(b'shell_environment_policy.set.'):
            key,value=arg.decode().split('=',1)
            pins[key.removeprefix('shell_environment_policy.set.')]=json.loads(value)
    assert set(pins) == {"TMUX", "TMUX_PANE", "TMUX_AGENTS_ID", "TMUX_AGENTS_CODEX_HOMES"}, pins
    assert pins["TMUX_AGENTS_CODEX_HOMES"] == homes
    daemon = dict(os.environ, TMUX_PANE="%0", TMUX_AGENTS_CHAIN_WORKER="foreign",
                  TMUX_AGENTS_CHAIN_WORKER_ARGS="foreign", TMUX_AGENTS_CODEX_HOMES="foreign=/missing")
    daemon.update(pins)
    actual = subprocess.check_output([sys.argv[6]+"/tmux-agents", "chain-config", "worker"],
                                     env=daemon, text=True).strip()
    assert actual == worker, (actual, worker)
    notify_name = subprocess.check_output([sys.argv[6]+"/tmux-peers", "--me"], env=daemon, text=True).strip()
    spawned = subprocess.check_output([sys.argv[6]+"/tmux-spawn", "--role", "worker", "--exact",
                                       "--name", "policy-worker"], env=daemon, stdin=subprocess.DEVNULL, text=True)
    assert "role=worker agent=" + worker + " " in spawned and "foreign" not in spawned, spawned
    subprocess.run([sys.argv[6]+"/tmux-dismiss", "--from", notify_name, "policy-worker"], env=daemon, check=True)
    assert not any(b'approvals_reviewer' in a for a in args)
    prompt=args[-1].decode().lower()
    assert all(role in prompt for role in ['main', 'designer', 'interface', 'worker', 'reviewer', 'runner', 'researcher'])
    assert 'env' in prompt and ('option' in prompt if worker == 'claude' else 'extra' in prompt)
    notify=json.loads(next(a for a in args if a.startswith(b'notify=')).split(b'=',1)[1])
    assert '--agent-id' in notify[1:4]
    subprocess.run(notify+[json.dumps({'type':'agent-turn-complete', 'thread-id':'chain-'+pane,
                   'input-messages':['ordinary initial chain prompt'], 'last-assistant-message':'Done'})],check=True)
PYTEST
check 'two chains preserve separate env maps, safely encoded pins and actual notify' test "$?" = 0
for chain_codex in "$chain_a" "$chain_b"; do
  check 'Codex main finished prompt ends idle' test "$(info "$chain_codex" state)" = idle
  check 'Codex main completion clears clock' test -z "$(info "$chain_codex" turn_start)"
  check 'Codex main completion has no attention' test -z "$(info "$chain_codex" attention_since)"
  "$B/tmux-agent-report" --from "$(info "$chain_codex" agent)" 'next user task' >/dev/null
  check 'Codex main progress wakes idle' test "$(info "$chain_codex" state)" = working
  check 'Codex main progress starts clock' test -n "$(info "$chain_codex" turn_start)"
  "$B/tmux-agent-report" --pane "$chain_codex" 'waiting for background job' >/dev/null
  "$B/tmux-agent-report" --pane "$chain_codex" --turn-end </dev/null
  check 'Codex main turn ends idle while background job runs' test "$(info "$chain_codex" state)" = idle
  "$B/tmux-agent-report" --pane "$chain_codex" 'background job finished' >/dev/null
  "$B/tmux-agent-report" --pane "$chain_codex" --turn-end </dev/null
  check 'background completion turn ends idle' test "$(info "$chain_codex" state)" = idle
  "$B/tmux-agent-report" --pane "$chain_codex" --turn-end </dev/null
  check 'Codex main completed follow-up returns idle' test "$(info "$chain_codex" state)" = idle
done
check 'chain main has explicit role' test "$(info "$chain_b" role)" = main
tmux send-keys -t "$chain_b" exit Enter
for ((i=0;i<100;i++)); do
  [ -n "$(info "$chain_b" agent_id)$(info "$chain_b" role)" ] || break
  sleep .05
done
check 'exited chain returns without agent identity' test -z "$(info "$chain_b" agent_id)"
check 'exited chain clears role from returned shell' test -z "$(info "$chain_b" role)"
tmux set -gu @tmux_agents_chain_worker
tmux set-environment -gu TMUX_AGENTS_CHAIN_WORKER
tmux set-environment -g TMUX_AGENTS_CODEX_HOMES "$TMUX_AGENTS_CODEX_HOMES"
# A failed encoder must never produce an unpinned launch.
if (here="$B"; TMUX_PANE=$'%\377' build_agent_command codex start) 2>"$tmp/encoder-error"; then
  check 'failed encoder stops launch' false
fi
check 'failed encoder reports cause' grep -Fq 'cannot encode Codex environment' "$tmp/encoder-error"
# Shared builder keeps spawn auto mode and resume semantics.
(
  here="$B"
  resolve_codex_homes codex_homes
  TMUX_PANE="$chain_a" build_agent_command claude spawn session-test
  printf '%s\0' "${agent_command[@]}" > "$tmp/spawn-claude.args"
  TMUX_PANE="$chain_a" build_agent_command codex spawn thread-test resume
  printf '%s\0' "${agent_command[@]}" > "$tmp/spawn-codex.args"
)
python3 - "$tmp" <<'PYTEST'
import sys
from pathlib import Path
root=Path(sys.argv[1])
a=(root/'spawn-claude.args').read_bytes().split(b'\0')[:-1]
b=(root/'spawn-codex.args').read_bytes().split(b'\0')[:-1]
assert a[:3]==[b'claude',b'--permission-mode',b'auto']
assert a[-2:]==[b'--session-id',b'session-test']
assert b[:2]==[b'codex',b'resume']
assert b'approvals_reviewer="auto_review"' in b and b[-1]==b'thread-test'
PYTEST
check 'shared builder preserves spawn auto and resume' test "$?" = 0
# Agent arguments after -- remain opaque, including removed launcher options.
cmd="$(python3 - "$B/tmux-agents-start" <<'PYARGV'
import shlex, sys
print(shlex.join(['env', 'CLAUDECODE=parent', 'TMUX_AGENTS_NAME_FORMAT=exact', sys.argv[1],
                  'codex', '--name', 'literal-label', '--',
                  "quote' and $d; *", '', 'two\nlines', '--split', 'below']))
PYARGV
)"
plain="$(tmux new-window -d -P -F '#{pane_id}' -c "$tmp" "$cmd; exec cat")"
wait_file "$tmp/$plain.init"
check 'plain Codex stub marker' bash -c 'tmux capture-pane -p -t "$1" | grep -q "FAKE codex"' _ "$plain"
check 'plain Codex retains caller exact name setting' test "$(info "$plain" agent)" = literal-label
check 'plain Codex with opaque arguments begins idle' test "$(info "$plain" state)" = idle
check 'plain Codex has no active clock' test -z "$(info "$plain" turn_start)"
python3 - "$tmp/$plain.args" <<'PYTEST'
import sys
args=open(sys.argv[1],'rb').read().split(b'\0')[:-1]
assert args[-5:]==[b"quote' and $d; *",b'',b'two\nlines',b'--split',b'below'],args[-5:]
PYTEST
check 'current-pane argv retains quotes empty newline and opaque --split' test "$?" = 0
before="$(tmux list-panes -a -F '#{pane_id}')"
before_identity="$(info %0 agent_id)"
if TMUX_PANE=%0 TMUX_AGENTS_NAME_FORMAT=exact "$B/tmux-agents-start" claude --name 'invalid name' >"$tmp/error" 2>&1; then
  echo 'FAIL invalid name accepted'; fail=1
fi
check 'invalid name allocates no pane' test "$(tmux list-panes -a -F '#{pane_id}')" = "$before"
check 'invalid name preserves pane identity' test "$(info %0 agent_id)" = "$before_identity"
check 'invalid name leaves no agent state' test -z "$(info %0 agent)$(info %0 tracked)"
for direction in right below; do
  if TMUX_PANE=%0 "$B/tmux-agents-start" codex --split "$direction" >"$tmp/error" 2>&1; then
    echo "FAIL --split $direction accepted"; fail=1
  fi
  check "--split $direction rejected as unknown launcher argument" grep -q "unexpected argument '--split'" "$tmp/error"
done
check 'rejected split allocates no pane' test "$(tmux list-panes -a -F '#{pane_id}')" = "$before"
check 'rejected split leaves no agent state' test -z "$(info %0 agent_id)$(info %0 agent)$(info %0 tracked)"
out=$("$B/tmux-agents-start" --help)
check 'launcher help omits --split' bash -c '[[ $1 != *--split* ]]' _ "$out"
# Unnamed profile launches use the same codex prefix as explicit short names.
expected_auto_name="$(suggest_name "$plain")"
auto_pane="$(tmux new-window -d -P -F '#{pane_id}' -c "$tmp" "'$B/tmux-agents-start' extra; exec cat")"
wait_file "$tmp/$auto_pane.init"
check 'auto profile stub ready' bash -c 'tmux capture-pane -p -t "$1" | grep -q "FAKE codex"' _ "$auto_pane"
check 'auto profile launch uses codex prefix' test "$(pane_name "$auto_pane")" = "$expected_auto_name"
# A real top-level prompt is complete when its turn ends with nothing pending.
printf '%s\n' '{"prompt":"user task"}' | "$B/tmux-agent-report" --pane "$auto_pane" --turn-start
"$B/tmux-agent-report" --pane "$auto_pane" --turn-end </dev/null
check 'launched top-level ends idle' test "$(info "$auto_pane" state)" = idle
check 'launched top-level has no attention marker' test -z "$(info "$auto_pane" attention_since)"
check 'launched top-level completes one turn' test "$(info "$auto_pane" turns)" = 1
exit "$fail"
