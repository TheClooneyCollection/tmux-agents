#!/usr/bin/env bash
# Orientation is read-only; handoff and note bodies are opt-in, peers use live state.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
sock="tmux-status-$$"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-status.XXXXXX")"
. "$here/tests/helpers/cleanup.sh"
# Invoked by EXIT trap.
# shellcheck disable=SC2329
cleanup() { cleanup_test_server || return; rm -rf "$tmp"; }
trap cleanup EXIT
export XDG_STATE_HOME="$tmp/state" TMUX_AGENTS_ID=a000000000001
# Isolate every inherited chain row and account mapping from the calling agent.
for key in $(env | sed -n 's/^\(TMUX_AGENTS_CHAIN_[A-Z_]*\)=.*/\1/p'); do unset "$key"; done
unset TMUX_AGENTS_CODEX_HOMES
export HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/config"
mkdir -p "$HOME"
mkdir -p "$tmp/bin" "$tmp/project"
for agent in claude codex; do
  printf '#!/bin/sh\necho stub-agent\nexec cat\n' > "$tmp/bin/$agent"
  chmod +x "$tmp/bin/$agent"
done
export TMUX_SPAWN_BIN="$tmp/bin"
git -C "$tmp/project" init -q
printf 'HANDOFF.md\n' > "$tmp/project/.git/info/exclude"
printf 'PRIVATE HANDOFF BODY\n' > "$tmp/project/HANDOFF.md"
tmux -L "$sock" -f /dev/null new-session -d -s work -c "$tmp/project" "$tmp/bin/claude"
tmux -L "$sock" set -g default-shell /bin/sh
tmux -L "$sock" has-session || exit 1
S="$(tmux -L "$sock" display -p '#{socket_path}')"
case "$S" in ''|*/default) echo 'unsafe socket'; exit 1 ;; esac
export TMUX="$S,1,0" TMUX_PANE=%0
wait_marker() {
  local pane="$1" attempt
  for ((attempt=0; attempt<100; attempt++)); do
    tmux capture-pane -p -t "$pane" > "$tmp/screen"
    if grep -q stub-agent "$tmp/screen"; then return 0; fi
    sleep 0.05
  done
  echo "stub marker missing in $pane" >&2; cat "$tmp/screen" >&2; return 1
}
wait_marker %0
tmux set-option -p -t %0 @agent claude-project-main
tmux set-option -p -t %0 @agent_id a000000000001
tmux set-option -p -t %0 @tracked 1
tmux set-option -p -t %0 @state idle
tmux split-window -d -t %0 "$tmp/bin/codex"
wait_marker %1
tmux set-option -p -t %1 @agent codex-project-secondary
tmux set-option -p -t %1 @agent_id a000000000002
tmux set-option -p -t %1 @parent %0
tmux set-option -p -t %1 @tracked 1
tmux set-option -p -t %1 @state working
tmux set-option -p -t %1 @state_since 123
tmux set-option -p -t %0 @peers '%1 %999'
tmux set-option -p -t %1 @peers %0
cd "$tmp/project"
run() { "$here/bin/tmux-agents" status "$@"; }
mission() { "$here/bin/tmux-agents" mission "$@" --from claude-project-main; }
mission add 'My mission' > /dev/null
mission log M1 'old log'
mission log M1 'recent log 1'
mission log M1 'recent log 2'
mission log M1 'recent log 3'
mission add 'Completed mission' --status 'done' > /dev/null
mkdir -p "$XDG_STATE_HOME/tmux-agents/$sock/sessions"
printf 'kind=codex-profile\n' > "$XDG_STATE_HOME/tmux-agents/$sock/sessions/a000000000002"
notes_dir="$XDG_STATE_HOME/tmux-agents/$sock/notes/a000000000001"
mkdir -p "$notes_dir"
printf '0\n' > "$notes_dir/.cursor"
printf '1\n' > "$notes_dir/.sequence"
printf '{"id":1,"at":%s,"from_name":"worker","message_id":"maabb","text":"PRIVATE NOTE BODY"}\n' "$(date +%s)" > "$notes_dir/00000000000000000001-maabb.json"
# Read-only includes filesystem content and tmux options, including stale peers.
find "$XDG_STATE_HOME" -type f -exec cksum {} \; | sort > "$tmp/before"
tmux show-options -p -t %0 > "$tmp/options-before"
run > "$tmp/out"
grep -q 'WARNING: launch hooks not verified' "$tmp/out"
grep -q 'tmux-agents start' "$tmp/out"
grep -q '^you: claude-project-main (%0) role=main parent=- depth=0' "$tmp/out"
grep -q 'waiting on codex-project-secondary' "$tmp/out"
grep -q '^roles:' "$tmp/out"
grep -q 'My mission' "$tmp/out"
grep -q 'recent log 1' "$tmp/out"
if grep -Eq 'old log|Completed mission|PRIVATE' "$tmp/out"; then cat "$tmp/out"; exit 1; fi
grep -q 'notes: 1 unread; worker (1)' "$tmp/out"
grep -q 'HANDOFF.md: present, untracked, ignored (1 lines)' "$tmp/out"
find "$XDG_STATE_HOME" -type f -exec cksum {} \; | sort > "$tmp/after"
cmp "$tmp/before" "$tmp/after"
tmux show-options -p -t %0 > "$tmp/options-after"
cmp "$tmp/options-before" "$tmp/options-after"
"$here/bin/tmux-agents" resume > "$tmp/resume"
cmp "$tmp/out" "$tmp/resume"
# Grouped sessions repeat shared panes in list-panes; status still renders each once.
mkdir -p "$tmp/grouped"
cat > "$tmp/grouped/tmux" <<'SH'
#!/bin/sh
if [ "$1" = list-panes ] && [ "$2" = -a ]; then
  "$STATUS_REAL_TMUX" "$@" | awk '{print; print}'
else
  exec "$STATUS_REAL_TMUX" "$@"
fi
SH
chmod +x "$tmp/grouped/tmux"
STATUS_REAL_TMUX="$(command -v tmux)"
export STATUS_REAL_TMUX
if ! PATH="$tmp/grouped:$PATH" run --from claude-project-main > "$tmp/grouped-out" 2> "$tmp/err"; then
  cat "$tmp/grouped-out" "$tmp/err"; exit 1
fi
grep -q '^missions:' "$tmp/grouped-out"
grep -q 'My mission' "$tmp/grouped-out"
grep -q 'notes: 1 unread; worker (1)' "$tmp/grouped-out"
[ "$(grep -c '^codex-project-secondary' "$tmp/grouped-out")" = 1 ]
cmp "$tmp/out" "$tmp/grouped-out"
PATH="$tmp/grouped:$PATH" run --from claude-project-main codex-project-secondary > "$tmp/grouped-peer"
grep -q '^peer: codex-project-secondary' "$tmp/grouped-peer"
run --handoff --missions full > "$tmp/out"
grep -q 'PRIVATE HANDOFF BODY' "$tmp/out"
grep -q 'Completed mission' "$tmp/out"
run codex-project-secondary > "$tmp/out"
grep -q 'role=interface parent=%0 depth=1' "$tmp/out"
tmux set-option -p -t %1 @role reviewer
run codex-project-secondary > "$tmp/out"
grep -q 'role=reviewer' "$tmp/out"
grep -q 'kind=codex-profile' "$tmp/out"
run --notes > "$tmp/out"
grep -q 'PRIVATE NOTE BODY' "$tmp/out"
run > "$tmp/out"
if grep -q 'notes:' "$tmp/out"; then exit 1; fi
if TMUX_AGENTS_ID='' run > "$tmp/out" 2> "$tmp/err"; then exit 1; fi
TMUX_AGENTS_ID='' run --from claude-project-main > "$tmp/out"
[ "$("$here/bin/tmux-peers" --me)" = claude-project-main ]
if TMUX_AGENTS_ID='' "$here/bin/tmux-peers" --me > "$tmp/out" 2> "$tmp/err"; then exit 1; fi
if run unknown > "$tmp/out" 2> "$tmp/err"; then exit 1; fi
if run --missions invalid > "$tmp/out" 2> "$tmp/err"; then exit 1; fi
# Track handoff deliberately to verify the warning while preserving opt-in body.
git add -f HANDOFF.md
run > "$tmp/out"
grep -q 'HANDOFF.md: WARNING: tracked' "$tmp/out"
if grep -q PRIVATE "$tmp/out"; then exit 1; fi
"$here/bin/tmux-agent-report" --from claude-project-main --needs-you 'Await answer' > "$tmp/report" 2> "$tmp/warning"
grep -q 'WARNING: launch hooks not verified' "$tmp/warning"
[ "$(tmux show-option -pqv -t %0 @state)" = needs_you ]
# Legacy pane names are literal, even when they contain awk escape sequences.
caller='claude-project-\name'
peer='codex-project-\target'
tmux set-option -p -t %0 @agent "$caller"
tmux set-option -p -t %1 @agent "$peer"
"$here/bin/tmux-agents" mission add Literal --from "$caller" > /dev/null
"$here/bin/tmux-agents" mission log M3 'literal owner log' --from "$caller"
run --from "$caller" > "$tmp/out"
grep -Fq "you: $caller" "$tmp/out"
grep -q 'literal owner log' "$tmp/out"
run --from "$caller" "$peer" > "$tmp/out"
grep -Fq "peer: $peer" "$tmp/out"
# A live chain reports frozen future rows separately from historical launches.
. "$here/bin/lib.sh"
. "$here/bin/tmux-agents-chain-profile.sh"
tmux set -p -t %0 @role main
record_set a000000000001 pane %0
record_set a000000000002 pane %1
record_set a000000000002 parent a000000000001
record_set a000000000001 kind codex
record_set a000000000002 kind codex-profile
record_set a000000000001 cli_args "$(printf '%s\0' --model old-main | perl -MMIME::Base64 -0777 -ne 'print encode_base64($_,"")')"
record_set a000000000001 cli_args_known 1
record_set a000000000001 chain_launch_profile original
record_set a000000000001 chain_launch_revision launchA
record_set a000000000002 cli_args_known 1
record_set a000000000002 chain_launch_profile original
record_set a000000000002 chain_launch_revision launchA
chain_profile_name=future chain_profile_revision=revisionB chain_profile_codex_homes=''
for role in "${CHAIN_ROLES[@]}"; do
  printf -v "chain_$role" %s claude
  printf -v "chain_${role}_args" %s '--model future'
  printf -v "chain_${role}_source" %s profile:future
done
chain_profile_publish a000000000001 "$(_chain_profile_encode)"
run --from "$caller" > "$tmp/named"
grep -q '^chain: root=a000000000001 active=future revision=revisionB' "$tmp/named"
grep -q '^future roles:' "$tmp/named"
grep -q $'^worker\tclaude\t--model future\tprofile:future' "$tmp/named"
grep -Fq "$(printf '%%0\t%s\tmain\tcodex\t["--model","old-main"]\toriginal\tlaunchA' "$caller")" "$tmp/named"
grep -Fq "$(printf '%%1\t%s\treviewer\tcodex-profile\t-\toriginal\tlaunchA' "$peer")" "$tmp/named"
run --from "$caller" "$peer" > "$tmp/named-peer"
grep -q '^chain:' "$tmp/named-peer"
grep -Fq "$(printf '%%1\t%s\treviewer\tcodex-profile\t-\toriginal\tlaunchA' "$peer")" "$tmp/named-peer"
if grep -q $'^%0\t' "$tmp/named-peer"; then exit 1; fi
record_set a000000000002 cli_args_known ''
run --from "$caller" > "$tmp/named"
grep -Fq "$(printf '%%1\t%s\treviewer\tcodex-profile\tunknown' "$peer")" "$tmp/named"
# Actual argv comes from the launchers NUL/base64 format, including boundaries.
record_set a000000000002 cli_args "$(printf '%s\0' --flag 'two words' '' $'tab\tvalue' '雪 café' | perl -MMIME::Base64 -0777 -ne 'print encode_base64($_,"")')"
run --from "$caller" "$peer" > "$tmp/argv"
grep -Fq '["--flag","two words","","tab\tvalue","雪 café"]' "$tmp/argv"
record_set a000000000002 cli_args malformed
run --from "$caller" "$peer" > "$tmp/argv"
grep -Fq "$(printf '%%1\t%s\treviewer\tcodex-profile\tunknown' "$peer")" "$tmp/argv"
# Closed histories exceeding ARG_MAX cannot prevent live queries or status.
perl -e '
  my $dir=$ARGV[0];
  for (1..4000) {my $id=sprintf "ab%011x",$_; open(my $out,">","$dir/$id") or die $!;
    print {$out} "agent_id=$id\nclosed=1\nkind=codex\ncli_args=",("x" x 1024),"\n"; close $out}
' "$(sessions_dir)"
# A large unrelated field on a live record is streamed too, never exported.
perl -e 'open(my $out,">>",$ARGV[0]) or die $!; print {$out} "old_notes=",("x" x 1500000),"\n"' "$(sessions_dir)/a000000000001"
run --from "$caller" > "$tmp/large-history"
grep -q '^chain: root=a000000000001 active=future' "$tmp/large-history"
[ "$("$here/bin/tmux-agents" chain-config worker --from "$caller")" = claude ]
# A peer connection cannot make an unrelated pane a member.
record_set a000000000002 parent a000000000099
run --from "$caller" > "$tmp/named"
if grep -q $'^%1\t' "$tmp/named"; then exit 1; fi
# Query uses the same stable-ID checks after a pane identity is replaced.
tmux set -p -t %0 @agent_id a000000000099
run --from "$caller" > "$tmp/replaced"
if grep -q '^chain:' "$tmp/replaced"; then exit 1; fi
echo 'ok status read-only snapshot, roles, logs, notes, handoff and alias'
