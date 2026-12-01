#!/usr/bin/env bash
# Mission CRUD, literal records, project scope, validation and lock exclusion.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-mission.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT
export XDG_STATE_HOME="$tmp/state"
mkdir -p "$tmp/project/sub" "$tmp/stubs"
# These commands must never run during filesystem-only mission operations.
for name in tmux codex claude; do
  cat > "$tmp/stubs/$name" <<'STUB'
#!/bin/sh
printf 'unexpected process: %s %s\n' "$0" "$*" >> "$MISSION_CALLS"
exit 1
STUB
  chmod +x "$tmp/stubs/$name"
done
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
check 'status transition recorded with author' grep -q $'\ttester\tprogress\tstatus: design -> plan-ready$' "$dir/M1.log"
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
check 'decision records usual status entry' grep -qx $'400\ttester\tprogress\tstatus: needs-decision -> active' "$dir/M1.log"
for status in active design plan-ready ready-to-push 'done'; do
  mission set M1 --status "$status"
  before=$(wc -l < "$dir/M1.log")
  check "decision on $status prints no transition" test -z "$(mission log M1 "Keep $status" --kind decision)"
  check "decision preserves $status" grep -qx "status=$status" "$dir/M1.mission"
  check "decision on $status adds only decision entry" test "$(wc -l < "$dir/M1.log")" -eq "$((before + 1))"
done
mission set M1 --status needs-decision
for kind in progress handoff 'done'; do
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
cat > "$tmp/stubs/mv" <<'STUB'
#!/bin/sh
exit 1
STUB
chmod +x "$tmp/stubs/mv"
cp "$dir/M1.log" "$tmp/log-before"
cp "$dir/M1.mission" "$tmp/record-before"
check 'failed log publication rejected' reject log M1 'must not appear'
check 'failed log leaves log unchanged' cmp -s "$dir/M1.log" "$tmp/log-before"
check 'failed set publication rejected' reject set M1 --status active
check 'failed set leaves log unchanged' cmp -s "$dir/M1.log" "$tmp/log-before"
check 'failed publication leaves record unchanged' cmp -s "$dir/M1.mission" "$tmp/record-before"
rm "$tmp/stubs/mv"
# Deterministic contention: release the holder only when the writer polls.
export MISSION_LOCK="$dir/.lock" MISSION_POLLS="$tmp/polls"
cat > "$tmp/stubs/sleep" <<'STUB'
#!/bin/sh
printf 'poll\n' >> "$MISSION_POLLS"
rmdir "$MISSION_LOCK"
STUB
chmod +x "$tmp/stubs/sleep"
mkdir "$dir/.lock"
check 'writer retries then acquires released lock' test "$(mission add Contended)" = M16
check 'contention reached retry boundary' test -s "$MISSION_POLLS"
check 'retried writer releases lock' test ! -d "$dir/.lock"
rm "$tmp/stubs/sleep"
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
check 'outside doc stored relative to repo' grep -Fqx 'doc=../outside.md' "$dir/M17.mission"
check 'outside doc retains repo root for containment checks' grep -Fqx 'doc-root=repo:../outside.md' "$dir/M17.mission"
mission log M1 'Which design?' --kind decision-request
check 'decision request logged' grep -q $'\tdecision-request\tWhich design?$' "$dir/M1.log"
check 'no real agent or tmux invocation'  test ! -e "$MISSION_CALLS"
[ ! -f "$MISSION_CALLS" ] || cat "$MISSION_CALLS"
exit "$fail"
