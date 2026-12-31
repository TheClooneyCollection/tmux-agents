#!/usr/bin/env bash
# CI and individual suite entry points isolate caller identity and runtime overrides.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/hermetic-env.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/runner/ci" "$tmp/runner/tests/helpers"
cp "$here/ci/suites.sh" "$tmp/runner/ci/"
cp "$here/tests/helpers/environment.sh" "$here/tests/helpers/run.sh" "$tmp/runner/tests/helpers/"
mkdir -p "$tmp/runner/bin" "$tmp/installed"
for cmd in tmux-ask tmux-agent-report tmux-agents; do
  cp "$here/bin/$cmd" "$tmp/runner/bin/"
  printf '#!/bin/sh\nexit 99\n' > "$tmp/installed/$cmd"
  chmod +x "$tmp/installed/$cmd"
done
export HERMETIC_ROOT HERMETIC_FOREIGN
HERMETIC_ROOT="$(cd "$tmp/runner" && pwd)" HERMETIC_FOREIGN="$tmp/foreign"
mkdir -p "$HERMETIC_FOREIGN"
printf '0 probe.sh\n' > "$tmp/runner/ci/shards.txt"
cat > "$tmp/runner/tests/probe.sh" <<'PROBE'
set -euo pipefail
while IFS= read -r name; do
  # environment.sh sets this after the reset.
  [ "$name" != TMUX_AGENTS_RS ] || continue
  if [ "${!name+x}" = x ]; then echo "FAIL: inherited $name" >&2; exit 1; fi
done < "$HERMETIC_NAMES"
[ "$HERMETIC_UNRELATED" = preserved ]
[ "$TMUX_TMPDIR" != "$HERMETIC_FOREIGN" ] && [ -d "$TMUX_TMPDIR" ] || exit 1
[ "$(command -v tmux)" = "$TMUX_TMPDIR/tmux" ]
for cmd in tmux-ask tmux-agent-report tmux-agents; do
  [ "$(command -v "$cmd")" = "$HERMETIC_ROOT/bin/$cmd" ]
done
reject_socket() {
  local status=0
  "$@" 2>"$TMUX_TMPDIR/error" || status=$?
  [ "$status" = 125 ] && grep -q 'ABORT: non-private' "$TMUX_TMPDIR/error"
}
reject_socket env TMUX="$HERMETIC_FOREIGN/missing,1,0" "$TMUX_TMPDIR/tmux" -V
reject_socket tmux -S "$HERMETIC_FOREIGN/missing" has-session
reject_socket env TMUX_TMPDIR="$HERMETIC_FOREIGN" tmux -L missing has-session
# Exercise alternate physical spellings and a symlinked allowlist command.
# -V checks the wrapper without contacting a server even on regression.
alias_root="$TMUX_TMPDIR/alias"
ln -s "$TMUX_TMPDIR" "$alias_root"
ln -s "$TMUX_TMPDIR/tmux" "$TMUX_TMPDIR/allowed"
env TMUX_TMPDIR="$alias_root" TMUX="$alias_root/tmux-123/test,1,0" "$TMUX_TMPDIR/allowed" -V
"$TMUX_TMPDIR/tmux" -S "$alias_root/tmux-123/test" -V
reject_socket env TMUX="$HERMETIC_FOREIGN/tmux-123/default,1,0" "$TMUX_TMPDIR/tmux" -V
reject_socket tmux -S "$TMUX_TMPDIR/tmux-123/../default" -V
[ "$SHARD" = 0/4 ]
[ "$TMUX_CI_LOGS_DIR" = "$HERMETIC_LOGS" ]
[ "$TMUX_LIST_BUDGET_MS" = 1234 ]
[ "$TMUX_LIST_BUDGET_SKIP_TIME" = "$HERMETIC_SKIP_TIME" ]
# Intentional suite overrides survive into commands run by that suite.
export TMUX_AGENTS_DEPTH=1 TMUX_SPAWN_BIN=/test/stubs TMUX_ASK_ENTER_DELAY=0
/bin/bash -c '[ "$TMUX_AGENTS_DEPTH" = 1 ] && [ "$TMUX_SPAWN_BIN" = /test/stubs ] && [ "$TMUX_ASK_ENTER_DELAY" = 0 ]'
[ "$(cat)" = '' ]
echo 'ok isolated caller environment and suite overrides'
PROBE
# Cover every concrete variable consumed by the commands, plus dynamic roles
# and future names so the reset cannot silently become an incomplete allowlist.
python3 - "$here/rust/crates" > "$tmp/names" <<'PYTEST'
import pathlib
import re
import sys
names = {'TMUX', 'TMUX_PANE', 'CLAUDECODE', 'CODEX_THREAD_ID', 'CODEX_HOME', 'CLAUDE_CONFIG_DIR', 'TMUX_AGENTS_NAME'}
for path in pathlib.Path(sys.argv[1]).rglob('*.rs'):
    if path.is_file():
        names.update(re.findall(r'\bTMUX_(?:AGENTS|SPAWN|ASK|START|CONNECT|MAIN_SEQUENCE|CHAIN)_[A-Z0-9_]+\b', path.read_text()))
for prefix in ('TMUX_AGENTS_', 'TMUX_SPAWN_', 'TMUX_ASK_', 'TMUX_START_',
               'TMUX_CONNECT_', 'TMUX_MAIN_SEQUENCE_', 'TMUX_CHAIN_'):
    names.add(prefix + 'FUTURE_OVERRIDE')
for role in ('MAIN', 'INTERFACE', 'SECONDARY', 'WORKER', 'DESIGNER', 'REVIEWER', 'RUNNER', 'RESEARCHER'):
    for prefix in ('TMUX_AGENTS_CHAIN_', 'TMUX_SPAWN_CHAIN_'):
        for suffix in ('', '_ARGS', '_ARGS_PRESENT'):
            names.add(prefix + role + suffix)
print('\n'.join(sorted(names)))
PYTEST
poison=("TMUX_TMPDIR=$HERMETIC_FOREIGN" "PATH=$tmp/installed:$PATH")
while IFS= read -r name; do poison+=("$name=inherited"); done < "$tmp/names"
poison+=(TMUX_AGENTS_DEPTH=2 TMUX_AGENTS_KIND=codex TMUX_AGENTS_PINNED=1
  TMUX_PANE=%999999 'TMUX=/nonexistent/hermetic-test,1,0'
  $'TMUX_AGENTS_CHAIN_WORKER_ARGS=line one\nline two')
export HERMETIC_NAMES="$tmp/names" HERMETIC_UNRELATED=preserved
export SHARD=0/4 TMUX_LIST_BUDGET_MS=1234 TMUX_LIST_BUDGET_SKIP_TIME=0
export HERMETIC_LOGS="$tmp/logs" TMUX_CI_LOGS_DIR="$tmp/logs"
# Probe the reset through the suite runner and the single-suite wrapper.
HERMETIC_SKIP_TIME=1 env "${poison[@]}" /bin/bash "$tmp/runner/ci/suites.sh" > "$tmp/out"
grep -q '1 passed; 0 failed' "$tmp/out"
HERMETIC_SKIP_TIME=0 env "${poison[@]}" /bin/bash "$tmp/runner/tests/helpers/run.sh" "$tmp/runner/tests/probe.sh"
# The original depth-2 failure, with only stub agents on a private test server.
env "${poison[@]}" /bin/bash "$here/tests/helpers/run.sh" "$here/tests/ask-streamlined.sh" > "$tmp/ask.log" 2>&1 || {
  cat "$tmp/ask.log"; exit 1;
}
echo 'ok suite runner, individual wrapper and depth-2 ask-streamlined regression'
