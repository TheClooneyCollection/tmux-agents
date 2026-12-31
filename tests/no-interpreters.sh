#!/usr/bin/env bash
# Exercise runtime commands on a private server. Fixture setup and cleanup
# may use interpreters, so arm the tripwires only for the command phase.
set -eu
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
. "$here/tests/helpers/spawn-names.sh"
export HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/config"
mkdir -p "$HOME"
# Absolute shells cannot be shimmed. Production Rust may name one only at the
# window launchers below; a new site is a hop the guards above cannot see.
python3 - "$here/rust/crates" <<'PY'
import collections, pathlib, re, sys
allowed = collections.Counter({
    'cli/src/cmd/start/launch/window.rs': 1,
    'cli/src/cmd/main_sequence/open.rs': 2,
    'cli/src/cmd/main_sequence/launch.rs': 1,
})
found = collections.Counter()
root = pathlib.Path(sys.argv[1])
for path in root.glob('*/src/**/*.rs'):
    if path.name == 'tests.rs' or 'tests' in path.relative_to(root).parts[2:-1]:
        continue
    code = path.read_text().split('#[cfg(test)]', 1)[0]
    hits = re.findall(r'"(?:/usr)?/bin/(?:sh|bash|dash|zsh|env)"|Command::new\("(?:sh|bash|env)"\)', code)
    if hits: found[str(path.relative_to(root))] += len(hits)
assert found == allowed, ('absolute shell spawn sites changed', dict(found))
PY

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
# sh and bash by name: Bash in sh or POSIX mode skips BASH_ENV below.
for tool in python3 perl awk sh bash; do ln -s check "$tmp/bin/$tool"; done
# env -i (or unsetting a guard) drops every guard, so the hop itself trips.
real_env="$(command -v env)"
cat >"$tmp/bin/env" <<SHIM
#!/bin/sh
unset_next=
for arg do
  if [ -n "\$unset_next" ]; then
    case \$arg in PATH|BASH_ENV|TRIP_LOG) echo "env -u \$arg hop: \$*" >>"\$TRIP_LOG"; exit 94 ;; esac
    unset_next=; continue
  fi
  case \$arg in
    -|-i*|-[!-]*i*|--ignore-environment) echo "env -i hop: \$*" >>"\$TRIP_LOG"; exit 94 ;;
    -u) unset_next=1 ;;
    -*|*=*) ;;
    *) break ;;
  esac
done
exec "$real_env" "\$@"
SHIM
chmod +x "$tmp/bin/env"

# PATH cannot catch /bin/bash. BASH_ENV catches noninteractive Bash with
# inherited environment, including absolute paths; the env, sh and bash shims
# and the source scan above cover env -i and sh mode. Agent stubs and tmux's
# run-shell use /bin/sh, so need no Bash exemption.
cat >"$tmp/bash-env" <<'HOOK'
echo "bash: $0 ($BASH_COMMAND)" >>"$TRIP_LOG"
exit 93
HOOK
(
  trap - EXIT
  export TRIP_LOG="$tmp/trips" BASH_ENV="$tmp/bash-env" PATH="$tmp/bin:$PATH"
  for key in TRIP_LOG BASH_ENV PATH HOME XDG_CONFIG_HOME; do tmux setenv -g "$key" "${!key}"; done
  for tool in python3 perl awk sh bash /bin/bash; do
    if "$tool" -c : || [ ! -s "$TRIP_LOG" ]; then echo "inactive guard: $tool"; exit 1; fi
    : >"$TRIP_LOG"
  done
  for hop in '-i' '-' '--ignore-environment' '-iv' '-u BASH_ENV' '-u PATH'; do
    # shellcheck disable=SC2086
    if env $hop /bin/bash -c : || [ ! -s "$TRIP_LOG" ]; then echo "inactive guard: env $hop"; exit 1; fi
    : >"$TRIP_LOG"
  done
  env FOO=1 true
  [ ! -s "$TRIP_LOG" ]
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
