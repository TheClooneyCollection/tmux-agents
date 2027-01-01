#!/usr/bin/env bash
# Settings precedence, safe cached decoding, and list/chip/preview consumers.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
B="$here/bin"
sock="tmux-settings-$$"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-settings.XXXXXX")"
export HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/config"
mkdir -p "$HOME" "$XDG_CONFIG_HOME"
export XDG_STATE_HOME="$tmp/state"
. "$here/tests/helpers/cleanup.sh"
cleanup() { cleanup_test_server || return; rm -rf "$tmp"; }
trap cleanup EXIT
tmux -L "$sock" -f /dev/null new-session -d -s work -c "$tmp" /bin/cat
tmux -L "$sock" set -g default-shell /bin/sh
tmux -L "$sock" has-session || { echo 'ABORT: test server unavailable'; exit 1; }
S="$(tmux -L "$sock" display-message -p '#{socket_path}')"
case "$S" in ''|*/default) echo 'ABORT: unsafe test socket'; exit 1 ;; esac
export TMUX="$S,1,0" TMUX_PANE=%0
count=0 failures=0
check() { local label="$1"; shift; count=$((count+1)); if "$@"; then echo "ok    $label"; else echo "FAIL  $label"; failures=$((failures+1)); fi; }
contains() { grep -Fq -- "$2" "$1"; }
absent() { ! contains "$@"; }
# Check every public mapping in fresh processes, preserving no prior cache.
while read -r key env default sample; do
  [ "$env" = - ] || unset "$env"
  tmux set -gu "@tmux_agents_$key" 2>/dev/null || true
  value="$(/bin/bash -c '. "$1"; settings_get result "$2" "$3" "$4"; printf %s "$result"' settings "$here/tests/helpers/fixtures.sh" "${env/-/}" "@tmux_agents_$key" "${default/NONE/}")"
  check "$key default" test "$value" = "${default/NONE/}"
  tmux set -g "@tmux_agents_$key" "$sample"
  value="$(/bin/bash -c '. "$1"; settings_get result "$2" "$3" "$4"; printf %s "$result"' settings "$here/tests/helpers/fixtures.sh" "${env/-/}" "@tmux_agents_$key" "${default/NONE/}")"
  check "$key option" test "$value" = "$sample"
  if [ "$env" != - ]; then
    # Expanded by the child shell, Perl, or generated script, not this shell.
    # shellcheck disable=SC2016
    value="$(env "$env=override" /bin/bash -c '. "$1"; settings_get result "$2" "$3" "$4"; printf %s "$result"' settings "$here/tests/helpers/fixtures.sh" "$env" "@tmux_agents_$key" "${default/NONE/}")"
    check "$key environment wins" test "$value" = override
  fi
  tmux set -g "@tmux_agents_$key" ''
  value="$(/bin/bash -c '. "$1"; settings_get result "$2" "$3" "$4"; printf %s "$result"' settings "$here/tests/helpers/fixtures.sh" "${env/-/}" "@tmux_agents_$key" "${default/NONE/}")"
  check "$key empty option falls back" test "$value" = "${default/NONE/}"
  tmux set -gu "@tmux_agents_$key"
done <<'MAP'
chain_main TMUX_AGENTS_CHAIN_MAIN claude codex
chain_secondary TMUX_AGENTS_CHAIN_SECONDARY claude codex
chain_worker TMUX_AGENTS_CHAIN_WORKER codex claude
name_format TMUX_AGENTS_NAME_FORMAT prefixed exact
max_depth TMUX_AGENTS_MAX_DEPTH 2 4
codex_homes TMUX_AGENTS_CODEX_HOMES NONE work=/tmp/home
session_prefix TMUX_AGENTS_PREFIX agents helpers
resume_days TMUX_AGENTS_RESUME_DAYS 7 3
preview_secs TMUX_AGENTS_PREVIEW_SECS 0.5 0.25
blink_secs TMUX_AGENTS_BLINK_SECS 60 120
chip_fps - 10 1
ask_idle_secs TMUX_ASK_IDLE_SECS 8 2
ask_copy_idle_secs TMUX_ASK_COPY_IDLE_SECS 300 0
ask_queue_secs TMUX_ASK_QUEUE_SECS 1800 4
ask_enter_delay TMUX_ASK_ENTER_DELAY 0.5 0.01
connect_highlight TMUX_CONNECT_HIGHLIGHT bg=colour24 bg=colour27
MAP
# Quotes, spaces, shell substitutions and newlines must stay data, not code.
tricky=$'one="two words" literal=$(touch NEVER) slash=\\\nnext\tline'
tmux set -g @tmux_agents_codex_homes "$tricky"
SETTINGS_REAL_TMUX="$(command -v tmux)"
export SETTINGS_REAL_TMUX SETTINGS_CALLS="$tmp/calls"
/bin/bash -c '
  tmux() { [ "$*" != "show-options -g" ] || printf "snapshot\n" >>"$SETTINGS_CALLS"; "$SETTINGS_REAL_TMUX" "$@"; }
  . "$1"
  settings_get first "" @tmux_agents_codex_homes ""
  settings_get second "" @tmux_agents_codex_homes ""
  settings_get third "" @tmux_agents_blink_secs 60
  printf %s "$first" >"$2"
  test "$first" = "$second"
' settings "$here/tests/helpers/fixtures.sh" "$tmp/decoded"
printf %s "$tricky" >"$tmp/expected"
check 'quoted values decoded as data' cmp -s "$tmp/expected" "$tmp/decoded"
check 'multiple reads use one option snapshot' test "$(wc -l <"$tmp/calls" | tr -d ' ')" = 1
tmux set -gu @tmux_agents_codex_homes
# Consumers: changing options must affect real rendered output.
tmux set -p -t %0 @agent main
child="$(tmux new-window -d -t work -c "$tmp" -P -F '#{pane_id}' /bin/cat)"
tmux set -p -t "$child" @agent child
tmux set -p -t "$child" @parent %0
tmux set -p -t "$child" @tracked 1; tmux set -p -t "$child" @state needs_you
tmux set -p -t "$child" @attention_since "$(( $(date +%s) - 120 ))"
tmux set -g @tmux_agents_blink_secs 999
"$B/tmux-agents" --chip >"$tmp/chip"
check 'chip reads blink option' absent "$tmp/chip" ',blink'
TMUX_AGENTS_BLINK_SECS=0 "$B/tmux-agents" --chip >"$tmp/chip"
check 'chip environment overrides option' contains "$tmp/chip" ',blink'
tmux set -gu @tmux_agents_blink_secs
"$B/tmux-agents" --chip >"$tmp/chip"
check 'chip retains default blink threshold' contains "$tmp/chip" ',blink'
records="$XDG_STATE_HOME/tmux-agents/${S##*/}/sessions"
mkdir -p "$records"
. "$here/tests/helpers/fixtures.sh"
ensure_agent_ids "$tmp/queue"
main_id="$(pane_agent_id %0)"
record() { printf 'agent_id=a000000000001\nname=saved\nkind=codex\nid=saved-id\ndir=%s\nparent=%s\nclosed=%s\n' "$tmp" "$main_id" "$(( $(date +%s)-172800 ))" >"$records/a000000000001"; }
record
tmux set -g @tmux_agents_resume_days 1
"$B/tmux-agents" --list >"$tmp/list"
check 'list applies option retention' test ! -e "$records/a000000000001"
record
TMUX_AGENTS_RESUME_DAYS=3 "$B/tmux-agents" --list >"$tmp/list"
check 'list retention env override' contains "$tmp/list" 'saved'
tmux set -gu @tmux_agents_resume_days
"$B/tmux-agents" --list >"$tmp/list"
check 'list retention default remains seven days' contains "$tmp/list" 'saved'
tmux set -g @tmux_agents_session_prefix helpers
value="$(/bin/bash -c '. "$1"; agents_session_for "$HOME"' settings "$here/tests/helpers/fixtures.sh")"
check 'session helper reads prefix option' test "$value" = helpers-home
value="$(TMUX_AGENTS_PREFIX=override /bin/bash -c '. "$1"; agents_session_for "$HOME"' settings "$here/tests/helpers/fixtures.sh")"
check 'session helper prefix env override' test "$value" = override-home
mkdir "$tmp/é proj"
value="$(LC_ALL=en_US.UTF-8 /bin/bash -c '. "$1"; agents_session_for "$2"' settings "$here/tests/helpers/fixtures.sh" "$tmp/é proj")"
check 'session helper replaces non-ASCII bytes one by one' test "$value" = helpers----proj
tmux set -gu @tmux_agents_session_prefix
# The chip command is the binary's agents unit.
chip_cmd="$(cd "${TMUX_AGENTS_RS%/*}" && pwd -P)/${TMUX_AGENTS_RS##*/} __unit agents"
tmux set -g @tmux_agents_chip_fps 1
"$B/tmux-agents" --chip-layout on
value="$(tmux show -gv 'status-format[0]')"
check 'one FPS option selects command-rendered chip' test "$value" = "#($chip_cmd --chip)"
"$B/tmux-agents" --chip-layout off
# The preview loop against a stand-in for fzf's --listen port: it answers one
# POST, refuses the next (which ends the loop) and prints the seconds between
# them, the preview's pause. Only lower bounds are checked, so a slow host
# cannot fail them; each expected pause is longer than the value it overrides.
mkdir "$tmp/preview"
export TMUX_AGENTS_PREVIEW_DIR="$tmp/preview"
preview_gap() {
  local port gap
  exec 3< <(python3 -c '
import socket, sys, time
s = socket.socket(); s.bind(("127.0.0.1", 0)); s.listen()
print(s.getsockname()[1], flush=True)
times = []
for status in (b"200 OK", b"400 Bad Request"):
    c, _ = s.accept(); times.append(time.monotonic())
    c.sendall(b"HTTP/1.1 " + status + b"\r\n\r\n"); c.shutdown(socket.SHUT_WR)
    while c.recv(4096): pass
    c.close()
print("%.3f" % (times[1] - times[0]))
')
  read -r port <&3
  FZF_PORT="$port" "$B/tmux-agents" --preview-loop
  read -r gap <&3
  exec 3<&-
  printf '%s\n' "$gap"
}
fails() { ! "$@" 2>/dev/null; }
at_least() { awk -v a="$1" -v b="$2" 'BEGIN { exit !(a + 0 >= b + 0) }'; }
tmux set -g @tmux_agents_preview_secs 0.75
check 'preview interval option' at_least "$(preview_gap)" 0.75
check 'preview interval env override' at_least "$(TMUX_AGENTS_PREVIEW_SECS=1 preview_gap)" 1
tmux set -g @tmux_agents_preview_secs bad
check 'unreadable preview interval fails' fails "$B/tmux-agents" --preview-loop
printf '%s checks; failures=%s\n' "$count" "$failures"
[ "$failures" = 0 ]
