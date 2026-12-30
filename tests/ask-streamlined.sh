#!/usr/bin/env bash
# Summary archives, nameless replies, mission logs and literal Codex argv.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"; B="$here/bin"
. "$here/tests/helpers/environment.sh"
sock="ask-streamlined-$$"; tmp="$(mktemp -d "${TMPDIR:-/tmp}/ask-streamlined.XXXXXX")"
export XDG_STATE_HOME="$tmp/state" TMUX_ASK_ENTER_DELAY=0 TMUX_AGENTS_NOTES_DIGEST_SECS=0
. "$here/tests/helpers/cleanup.sh"
cleanup() { cleanup_test_server || return; rm -rf "$tmp"; }
trap cleanup EXIT
fail() { echo "FAIL: $*" >&2; exit 1; }
reject() { if "$@" >"$tmp/error" 2>&1; then fail "unexpected success: $*"; fi; }
mkdir -p "$tmp/bin"
cat > "$tmp/bin/claude" <<'STUB'
#!/bin/sh
printf 'STUB READY\n'
exec cat
STUB
cp "$tmp/bin/claude" "$tmp/bin/codex"
chmod +x "$tmp/bin/claude" "$tmp/bin/codex"
export PATH="$tmp/bin:$PATH" TMUX_SPAWN_BIN="$tmp/bin"
tmux -L "$sock" -f /dev/null new-session -d cat
tmux -L "$sock" has-session || fail 'no test server'
S="$(tmux -L "$sock" display -p '#{socket_path}')"
case "$S" in ''|*/default) fail 'unsafe socket' ;; esac
export TMUX="$S,1,0"
tmux set-option -g default-shell /bin/sh
tmux new-window -d "$tmp/bin/claude"
tmux new-window -d "$tmp/bin/codex"
for p in %1 %2; do
  ready=0
  for ((attempt=0; attempt<100; attempt++)); do
    if tmux capture-pane -p -t "$p" | grep -q 'STUB READY'; then ready=1; break; fi
    sleep .02
  done
  [ "$ready" = 1 ] || fail "stub not ready: $p"
done
tmux set -p -t %0 @agent sender
tmux set -p -t %1 @agent receiver
tmux set -p -t %2 @agent other
tmux set -p -t %0 @peers '%1 %2'
tmux set -p -t %1 @peers '%0 %2'
tmux set -p -t %2 @peers '%0 %1'
. "$here/tests/helpers/fixtures.sh"
ensure_agent_ids "$tmp/empty"
ask() { "$B/tmux-ask" --from sender "$@"; }
reply() { "$B/tmux-ask" --from receiver --reply "$@"; }
# Open inherited pipes must not serialize unrelated sends or spawns.
python3 - "$B" "$tmp" <<'PYTEST'
import os
import subprocess
import sys

bin_dir, tmp = sys.argv[1:]
ask = [bin_dir + "/tmux-ask", "--from", "sender"]
reader, writer = os.pipe()
try:
    def run(args, **kwargs):
        return subprocess.run(args, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                              timeout=10, **kwargs)

    # Exactly the incident: an empty recipient variable leaves one body argument.
    for body in ("the recipient variable was empty", "line one\nline two", "x" * 300, "unknown-recipient", "%999999"):
        result = run(ask + [body], stdin=reader)
        assert result.returncode != 0 and b"missing recipient" in result.stderr, result
    result = run(ask + ["receiver", "positional with idle stdin"], stdin=reader)
    assert result.returncode == 0, result
    result = run(ask + ["receiver", "positional conflict"], input=b"second source")
    assert result.returncode != 0 and b"stdin conflicts" in result.stderr, result

    # A producer sends a prefix but never EOF. No partial message is published.
    hung = subprocess.Popen(ask + ["receiver"], stdin=subprocess.PIPE,
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    hung.stdin.write(b"unfinished-body-m55")
    hung.stdin.flush()
    result = run(ask + ["receiver", "concurrent ask completes"], input=b"")
    assert result.returncode == 0, result
    result = run([bin_dir + "/tmux-spawn", "codex", "--from", "sender",
                  "--name", "stdin-concurrent", "concurrent spawn completes"], input=b"")
    assert result.returncode == 0, result
    # Keep the writer open while waiting, unlike communicate() which closes it.
    hung.wait(timeout=5)
    assert hung.returncode != 0 and b"stdin timed out" in hung.stderr.read()
    hung.stdin.close()
    result = run(ask + ["receiver"], stdin=reader)
    assert result.returncode != 0 and b"stdin timed out" in result.stderr, result
    result = run([bin_dir + "/tmux-spawn", "codex", "--from", "sender"], stdin=reader)
    assert result.returncode != 0 and b"stdin timed out" in result.stderr, result
finally:
    os.close(reader)
    os.close(writer)

# Test contention on our own file, never the user's shared identity lock.
lock_path = tmp + "/test.identity.lock"
holder = subprocess.Popen(["/bin/bash", "-c",
    '. "$1/../tests/helpers/fixtures.sh"; exec 9>>"$2"; identity_lock_fd "$2" exclusive 9; printf "ready\n"; read -r release',
    "holder", bin_dir, lock_path], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
try:
    assert holder.stdout.readline() == b"ready\n"
    result = run(["/bin/bash", "-c",
        '. "$1/../tests/helpers/fixtures.sh"; exec 9>>"$2"; identity_lock_fd "$2" shared 9',
        "contender", bin_dir, lock_path], input=b"")
    assert result.returncode != 0 and b"lock timeout" in result.stderr, result
    assert lock_path.encode() in result.stderr, result
finally:
    holder.communicate(b"release\n", timeout=5)
result = run(["/bin/bash", "-c",
    '. "$1/../tests/helpers/fixtures.sh"; exec 9>>"$2"; identity_lock_fd "$2" shared 9',
    "after-release", bin_dir, lock_path], input=b"")
assert result.returncode == 0, result
PYTEST
tmux set -pu -t %1 @last_requester
# A lone reply argument without stdin explains both unambiguous forms.
reject reply 'one positional body' </dev/null
grep -Fq -- '--reply -- "text" or --reply NAME "text"' "$tmp/error" || fail 'ambiguous reply guidance'
# Retired owed state cannot supply a requester after the last request is absent.
tmux set -p -t %1 @owed_to "$(pane_agent_id %0)"
reject reply -- 'no requester'
tmux set -pu -t %1 @owed_to
grep -q 'no remembered requester' "$tmp/error" || fail 'missing requester error'
# Actual delivered requests remember the latest sender, including top-level agents.
ask receiver 'first request'
"$B/tmux-ask" --from other receiver 'second request'
tmux copy-mode -t %2
reply -- 'nameless positional reply'
Q="$XDG_STATE_HOME/tmux-agents/$sock/mailbox"
find_message() {
  local f
  for f in "$Q"/*/new/*.msg; do
    [ -f "$f" ] || continue
    if grep -Fq -- "$1" "$f"; then
      [ -f "${f%.msg}.meta" ] || fail 'missing metadata'
      printf '%s\n' "$f"; return 0
    fi
  done
  fail "missing queued body: $1"
}
f="$(find_message 'nameless positional reply')"
grep -q '^to_name=other$' "${f%.msg}.meta" || fail 'reply did not choose latest requester'
printf '%s' 'nameless stdin reply' | reply
f="$(find_message 'nameless stdin reply')"
grep -q '^kind=reply$' "${f%.msg}.meta" || fail 'stdin reply kind'
# Renaming the requester keeps stable identity routing.
tmux set -p -t %2 @agent renamed
reply -- 'reply after rename'
f="$(find_message 'reply after rename')"
grep -q '^to_name=renamed$' "${f%.msg}.meta" || fail 'reply did not follow rename'
# Named replies remain available when the remembered requester differs.
tmux copy-mode -t %0
reply sender 'explicit named reply'
f="$(find_message 'explicit named reply')"
grep -q '^to_name=sender$' "${f%.msg}.meta" || fail 'named reply target'
# Notices do not replace the requester; connection authorization still applies.
ask --notice receiver 'notice does not replace requester'
reply -- 'reply after notice'
f="$(find_message 'reply after notice')"
grep -q '^to_name=renamed$' "${f%.msg}.meta" || fail 'notice changed requester'
tmux set -p -t %1 @peers %0
reject reply -- 'not connected'
grep -q 'not connected' "$tmp/error" || fail 'reply bypassed peer guard'
reply --any -- 'authorized unrelated reply'
f="$(find_message 'authorized unrelated reply')"
grep -q '^to_name=renamed$' "${f%.msg}.meta" || fail 'any reply target'
tmux kill-pane -t %2
reject reply -- 'closed requester'
grep -q 'unavailable' "$tmp/error" || fail 'closed requester error'
# Summary delivery contains only the short text and archive pointer.
tmux copy-mode -t %1
body=$'retained detail one\nretained detail two'
ask --summary 'short positional summary' receiver "$body"
f="$(find_message 'short positional summary')"
if grep -q 'retained detail' "$f"; then fail 'full body leaked into summary'; fi
id="$(sed -n 's/^Read the full message here: tmux-read //p' "$f")"
[ "$("$B/tmux-read" "$id")" = "$body" ] || fail 'positional archive differs'
printf '%s\n\n' "$body" >"$tmp/stdin-body"
ask --summary 'short stdin summary' receiver <"$tmp/stdin-body"
f="$(find_message 'short stdin summary')"
id="$(sed -n 's/^Read the full message here: tmux-read //p' "$f")"
[ "$("$B/tmux-read" "$id")" = "$body" ] || fail 'stdin archive differs'
cmp "$tmp/stdin-body" "$(messages_dir)/$id.txt" || fail 'stdin trailing newlines lost'
ask --notice --summary 'notice summary' receiver "$body"
f="$(find_message 'notice summary')"
grep -q '^kind=notice$' "${f%.msg}.meta" || fail 'summary notice kind'
reply --summary 'reply summary' sender "$body"
f="$(find_message 'reply summary')"
grep -q '^kind=reply$' "${f%.msg}.meta" || fail 'summary reply kind'
reject ask receiver --summary
grep -q -- '--summary needs text' "$tmp/error" || fail 'missing summary error'
reject ask receiver --summary '' "$body"
reject ask receiver --summary short --summary duplicate "$body"
grep -q 'only be used once' "$tmp/error" || fail 'duplicate summary error'
reject ask receiver --summary short --message-file "$tmp/missing" "$body"
grep -q 'cannot also take positional text' "$tmp/error" || fail 'file conflict error'
reject ask receiver --summary short </dev/null
grep -q 'empty message' "$tmp/error" || fail 'empty body error'
# One quoted multi-line positional argument keeps shell syntax literal. Verify
# the checked-in rules accept the exact argv prefix without running an agent.
export PATH="$B:$PATH"
python3 - "$here" "$tmp" <<'PY'
import pathlib, shlex, sys
root, tmp = map(pathlib.Path, sys.argv[1:])
body = '\n'.join(f"line {n}: 'single' \"double\" `touch NEVER` $(touch NEVER) $HOME \\literal" for n in range(100))
argv = ['tmux-ask', '--from', 'sender', 'receiver', body]
rules = []
def prefix_rule(**rule):
    rules.append(rule)
exec((root / 'integrations/codex/tmux-agents.rules').read_text(), {'prefix_rule': prefix_rule})
assert any(r['decision'] == 'allow' and argv[:len(r['pattern'])] == r['pattern'] for r in rules)
(tmp / 'long-body').write_text(body)
(tmp / 'send-long.sh').write_text(shlex.join(argv) + '\n')
PY
/bin/bash "$tmp/send-long.sh"
f="$(find_message 'line 99:')"
python3 - "$tmp/long-body" "$f" <<'PY'
import pathlib, sys
body, received = (pathlib.Path(p).read_text() for p in sys.argv[1:])
assert received.split('\n', 1)[1].split('\n\n(You are ', 1)[0] == body
PY
[ ! -e NEVER ] || fail 'literal shell text executed'
# Local mission log failures do not publish a note/report.
mission="$("$B/tmux-agents-mission" add --from sender 'Messaging flow')"
# Plain positional, stdin and file requests use the mission-send label and log progress.
ask --mission "$mission" receiver 'mission plain request'
f="$(find_message 'mission plain request')"
grep -Fq "[$mission Messaging flow] mission plain request" "$f" || fail 'request mission label'
grep -q '^kind=request$' "${f%.msg}.meta" || fail 'mission request kind'
printf 'mission stdin line one\nline two' | ask --mission "$mission" receiver
f="$(find_message 'mission stdin line one')"
grep -Fq "[$mission Messaging flow] mission stdin line one" "$f" || fail 'stdin mission label'
grep -qx 'line two' "$f" || fail 'stdin newline lost'
printf 'mission file body\nfile second line' >"$tmp/mission-body"
ask --mission "$mission" --message-file "$tmp/mission-body" receiver
f="$(find_message 'mission file body')"
grep -Fxq "[$mission Messaging flow] mission file body" "$f" || fail 'file mission label'
grep -Fxq 'file second line' "$f" || fail 'file mission newline lost'
grep -q '^kind=request$' "${f%.msg}.meta" || fail 'file mission request kind'
for tagged in "[$mission custom] mission existing label" "[$mission] mission ID only"; do
  ask --mission "$mission" receiver "$tagged"
  f="$(find_message "$tagged")"
  grep -Fxq "$tagged" "$f" || fail 'mission label duplicated'
done
ask --mission "$mission" receiver "[${mission}0 other] mission different ID"
f="$(find_message 'mission different ID')"
grep -Fq "[$mission Messaging flow] [${mission}0 other]" "$f" || fail 'different ID skipped prefix'
reply --mission "$mission" sender 'mission plain reply'
f="$(find_message 'mission plain reply')"
grep -Fq "[$mission Messaging flow] mission plain reply" "$f" || fail 'reply mission label'
grep -q '^kind=reply$' "${f%.msg}.meta" || fail 'mission reply kind'
ask --notice --mission "$mission" receiver 'mission plain notice'
f="$(find_message 'mission plain notice')"
grep -Fq "[$mission Messaging flow] mission plain notice" "$f" || fail 'notice mission label'
"$B/tmux-agents-mission" show --from sender --log 20 "$mission" >"$tmp/mission"
grep -Fq $'sender\trequest\t'"[$mission Messaging flow] mission plain request" "$tmp/mission" || fail 'request mission log'
grep -Fq 'mission stdin line one' "$tmp/mission" || fail 'stdin mission log'
grep -Fq $'receiver\treport\t'"[$mission Messaging flow] mission plain reply" "$tmp/mission" || fail 'reply mission log'
reject ask --mission M999 receiver 'unknown mission plain request'
grep -q 'unknown mission ID' "$tmp/error" || fail 'unknown mission error'
if (find_message 'unknown mission plain request') > /dev/null 2>&1; then fail 'unknown mission published'; fi
mkdir "$(mission_directory)/.lock"
reject ask --mission "$mission" receiver 'locked plain request'
rmdir "$(mission_directory)/.lock"
grep -q "cannot log mission '$mission'; message was not saved" "$tmp/error" || fail 'locked request error'
if (find_message 'locked plain request') > /dev/null 2>&1; then fail 'locked mission published'; fi
ask --note --mission "$mission" receiver $'progress line one\nline two'
"$B/tmux-agents-mission" show --from sender "$mission" >"$tmp/mission"
grep -q $'sender\tnote\tprogress line one' "$tmp/mission" || fail 'local note log'
ask --note --mission "$mission" --summary 'mission summary' receiver "$body"
"$B/tmux-notes" --from receiver --keep-unread >"$tmp/notes"
grep -q 'mission summary' "$tmp/notes" || fail 'summary note missing'
if grep -q 'retained detail' "$tmp/notes"; then fail 'note leaked full body'; fi
# Mission requests and replies can link summaries without becoming quiet notes.
ask --mission "$mission" --summary 'mission request report' receiver "$body"
f="$(find_message 'mission request report')"
id="$(sed -n 's/^Read the full message here: tmux-read //p' "$f")"
[ "$("$B/tmux-read" "$id")" = "$body" ] || fail 'mission request report body'
printf '%s' "$body" > "$tmp/report-file"
ask --mission "$mission" --summary 'mission file report' --message-file "$tmp/report-file" receiver
f="$(find_message 'mission file report')"
id="$(sed -n 's/^Read the full message here: tmux-read //p' "$f")"
[ "$("$B/tmux-read" "$id")" = "$body" ] || fail 'mission file report body'
ask --mission "$mission" --message-file "$tmp/report-file" receiver 'legacy mission report'
python3 - "$(mission_directory)/$mission.log" <<'PYREPORT'
import json, sys
from pathlib import Path
entries=[line.split('\t',3) for line in Path(sys.argv[1]).read_text().splitlines()]
reports=[json.loads(e[3]) for e in entries if e[2] in ('report','request','note') and e[3].startswith('{')]
assert {r['summary'] for r in reports}=={'mission summary','mission request report','mission file report','legacy mission report'},reports
assert all(r['expires']-r['time']==604800 and r['source']=='report' for r in reports),reports
assert not any(e[2]=='progress' and 'mission request report' in e[3] for e in entries),entries
PYREPORT
report='A full mission report longer than the sixty characters shown in the activity chip.'
"$B/tmux-agent-report" --from sender --mission "$mission" "$report"
"$B/tmux-agents-mission" show --from sender "$mission" >"$tmp/mission"
grep -Fq "$report" "$tmp/mission" || fail 'report log truncated'
[ "$(tmux show-option -pqv -t %0 @activity)" = "${report:0:60}" ] || fail 'report chip changed'
archives_before="$(find "$(messages_dir)" -type f -print | sort)"
reject ask --note --mission M999 --summary 'invalid mission summary' receiver 'invalid mission note'
grep -q "cannot read mission 'M999'; message was not saved" "$tmp/error" || fail 'mission preflight error'
[ "$archives_before" = "$(find "$(messages_dir)" -type f -print | sort)" ] || fail 'invalid mission retained attachment'
mission_before="$("$B/tmux-agents-mission" show --from sender "$mission")"
mkdir "$(mission_directory)/.lock"
reject ask --note --mission "$mission" --summary 'locked mission summary' receiver 'locked mission note'
rmdir "$(mission_directory)/.lock"
grep -q "cannot log mission '$mission'; note was not saved" "$tmp/error" || fail 'locked mission error'
[ "$archives_before" = "$(find "$(messages_dir)" -type f -print | sort)" ] || fail 'failed mission retained attachment'
[ "$mission_before" = "$("$B/tmux-agents-mission" show --from sender "$mission")" ] || fail 'failed mission changed log'
reject "$B/tmux-agent-report" --from sender --mission M999 'invalid mission report'
[ "$(tmux show-option -pqv -t %0 @activity)" = "${report:0:60}" ] || fail 'invalid mission changed report'
"$B/tmux-notes" --from receiver --keep-unread >"$tmp/notes"
if grep -Eq 'invalid mission|locked mission' "$tmp/notes"; then fail 'invalid mission published note'; fi
reject "$B/tmux-agent-report" --from sender --mission "$mission" --turn-end
# Membership auto-logs each action once, with explicit overrides and quiet hooks.
auto_mission="$("$B/tmux-agents-mission" add --from sender 'Automatic logging')"
tmux set -p -t %0 @mission "$auto_mission"
tmux set -p -t %1 @mission "$auto_mission"
ask receiver $'auto request first\nprivate second line'
reply sender $'auto reply first\nprivate second line'
ask --note receiver $'auto note first\nprivate second line'
ask --note --summary $'auto retained note\nprivate summary line' receiver "$body"
reply --summary '自动 retained reply' sender "$body"
"$B/tmux-agent-report" --from sender $'auto report first\nprivate second line'
long_line="$(python3 -c 'print("字"*300)')"
"$B/tmux-agent-report" --from sender "$long_line"
ask --note receiver "$long_line"
ask --note --mission "$mission" receiver 'explicit mission wins'
"$B/tmux-agent-report" --from sender --mission "$mission" 'explicit report wins'
# Turn and permission hooks must leave the mission log byte-for-byte unchanged.
cp "$(mission_directory)/$auto_mission.log" "$tmp/before-hooks"
"$B/tmux-agent-report" --pane %0 --turn-start
"$B/tmux-agent-report" --pane %0 --turn-end
"$B/tmux-agent-report" --pane %0 --perm on
"$B/tmux-agent-report" --pane %0 --perm off
cmp "$tmp/before-hooks" "$(mission_directory)/$auto_mission.log" || fail 'hooks logged'
python3 - "$(mission_directory)/$auto_mission.log" "$(mission_directory)/$mission.log" <<'PYAUTO'
import json, sys
from pathlib import Path
entries=[line.split('\t',3) for line in Path(sys.argv[1]).read_text().splitlines()]
assert len(entries)==8,entries
assert [e[2] for e in entries]==['request','report','note','note','report','report','report','note'],entries
assert [e[3] for e in entries[:3]]==['auto request first','auto reply first','auto note first'],entries
assert entries[5][3]=='auto report first',entries
assert entries[6][3]==entries[7][3]=='字'*240,entries
for entry,summary in zip(entries[3:5],['auto retained note','自动 retained reply']):
    data=json.loads(entry[3]); assert data['summary']==summary and data['report'].startswith('m'),data
other=Path(sys.argv[2]).read_text()
assert other.count('explicit mission wins')==other.count('explicit report wins')==1,other
PYAUTO
# Mission notifications deliver notes/notices without duplicating source entries.
notify_mission="$("$B/tmux-agents-mission" add --from sender 'Notify once')"
tmux set -p -t %0 @mission "$notify_mission"
"$B/tmux-agents-mission" set --from sender "$notify_mission" --status active --notify receiver
"$B/tmux-agents-mission" set --from sender "$notify_mission" --status plan-ready --notify receiver --notice
"$B/tmux-agents-mission" 'done' --from sender "$notify_mission" 'Finished once' --notify receiver
python3 - "$(mission_directory)/$notify_mission.log" <<'PYNOTIFY'
import sys
from pathlib import Path
entries=[line.split('\t',3) for line in Path(sys.argv[1]).read_text().splitlines()]
assert [e[2] for e in entries]==['status','status','done'],entries
PYNOTIFY
"$B/tmux-notes" --from receiver --all >"$tmp/notification-notes"
grep -Fq "$notify_mission status: design -> active" "$tmp/notification-notes" || fail 'status notification missing'
grep -Fq "$notify_mission done: Finished once" "$tmp/notification-notes" || fail 'done notification missing'
# An inherited logging failure must not block the activity chip or work state.
tmux set -p -t %0 @mission "$auto_mission"
cp "$(mission_directory)/$auto_mission.log" "$tmp/before-failed-report"
mkdir "$(mission_directory)/.lock"
"$B/tmux-agent-report" --from sender 'Report despite busy mission' >"$tmp/report-out" 2>"$tmp/report-error"
rmdir "$(mission_directory)/.lock"
grep -Fq 'continuing report' "$tmp/report-error" || fail 'missing inherited failure warning'
[ "$(tmux show-option -pqv -t %0 @activity)" = 'Report despite busy mission' ] || fail 'busy mission blocked chip'
[ "$(tmux show-option -pqv -t %0 @state)" = working ] || fail 'busy mission blocked work state'
cmp "$tmp/before-failed-report" "$(mission_directory)/$auto_mission.log" || fail 'failed logging changed mission'
tmux set -p -t %0 @mission M999
"$B/tmux-agent-report" --from sender 'Report despite missing mission' >"$tmp/report-out" 2>"$tmp/report-error"
grep -Fq 'continuing report' "$tmp/report-error" || fail 'missing stale mission warning'
[ "$(tmux show-option -pqv -t %0 @activity)" = 'Report despite missing mission' ] || fail 'stale mission blocked chip'
tmux set -pu -t %0 @mission
tmux set -pu -t %1 @mission
cp "$(mission_directory)/$auto_mission.log" "$tmp/untagged"
ask --note receiver "[$auto_mission] label alone is not membership"
"$B/tmux-agent-report" --from sender 'untagged main report'
cmp "$tmp/untagged" "$(mission_directory)/$auto_mission.log" || fail 'untagged agent logged'
# Reusing a cleared pane must not inherit the previous agent's requester.
clear_agent %1
[ -z "$(tmux show-option -pqv -t %1 @last_requester)" ] || fail 'cleared pane retained requester'
printf 'PASS: summaries, nameless replies, literal positional body and local mission logs\n'
