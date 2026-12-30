#!/usr/bin/env bash
# Exercise runtime commands on a private server. Fixture setup and cleanup
# may use interpreters, so arm the tripwires only for the command phase.
set -eu
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
. "$here/tests/helpers/spawn-names.sh"
export HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/config"
mkdir -p "$HOME"
cat >"$tmp/bin/check" <<'SHIM'
#!/bin/sh
pid=$PPID
while [ "$pid" -gt 1 ]; do
  row=$(ps -p "$pid" -o ppid=,comm=) || break
  read -r pid exe <<ROW
$row
ROW
  case ${exe##*/} in
    tmux-*) echo "$0 under $exe" >>"$TRIP_LOG"; exit 91 ;;
  esac
done
# Nothing else should need these tools during the monitored phase either.
echo "$0 (no surviving command ancestor)" >>"$TRIP_LOG"
exit 92
SHIM
chmod +x "$tmp/bin/check"
for tool in python3 perl awk; do ln -s check "$tmp/bin/$tool"; done

# PATH cannot catch /bin/bash. BASH_ENV catches noninteractive Bash with
# inherited environment, including absolute paths, but not env -i or sh mode.
# Both agent stubs and tmux's run-shell use /bin/sh, so need no Bash exemption.
cat >"$tmp/bash-env" <<'HOOK'
echo "bash: $0 ($BASH_COMMAND)" >>"$TRIP_LOG"
exit 93
HOOK
(
  trap - EXIT
  export TRIP_LOG="$tmp/trips" BASH_ENV="$tmp/bash-env" PATH="$tmp/bin:$PATH"
  for key in TRIP_LOG BASH_ENV PATH HOME XDG_CONFIG_HOME; do tmux setenv -g "$key" "${!key}"; done
  for tool in python3 perl awk /bin/bash; do
    if "$tool" -c : || [ ! -s "$TRIP_LOG" ]; then echo "inactive guard: $tool"; exit 1; fi
    : >"$TRIP_LOG"
  done
  trap 'cat "$TRIP_LOG" >&2' EXIT
  spawn codex --name child --exact
  child="$(tmux list-panes -a -f '#{==:#{@agent},child}' -F '#{pane_id}')"
  ready "$child" codex
  top="$(tmux new-window -dP -F '#{pane_id}' "$B/tmux-agents start claude --name top --exact")"
  ready "$top" claude
  "$B/tmux-agents" --list >"$tmp/list"
  "$B/tmux-agents" board --current-all >"$tmp/board"
  "$B/tmux-agents" status --from main >"$tmp/status"
  "$B/tmux-agents" mission list --from main
  "$B/tmux-agent-report" --from main checking
  "$B/tmux-ask" --from main child proof
  "$B/tmux-peek" --from main child 100 >"$tmp/peek"
  grep -q 'STUB READY codex' "$tmp/peek"
  "$B/tmux-ask" --from main --note child reminder
  TMUX_PANE="$child" "$B/tmux-notes" --from child >"$tmp/notes"
  grep -q reminder "$tmp/notes"
  "$B/tmux-rename" --from main child renamed --exact
  [ ! -s "$TRIP_LOG" ]
)
echo 'ok: runtime commands used no monitored interpreters'
