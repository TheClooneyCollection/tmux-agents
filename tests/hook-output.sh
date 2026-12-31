#!/usr/bin/env bash
# Installed background hooks discard stdout/stderr, even when a command fails.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
. "$root/tests/helpers/environment.sh"
sock="tmux-hook-output-$$"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-hook-output.XXXXXX")"
export XDG_STATE_HOME="$tmp/state"
. "$root/tests/helpers/cleanup.sh"
# shellcheck disable=SC2329
cleanup() { cleanup_test_server || return; rm -rf "$tmp"; }
trap cleanup EXIT
mkdir -p "$tmp/bin"
# No agents are launched: every hook executable is replaced by a noisy stub.
for name in tmux-agent-report tmux-peers tmux-agents tmux-ask tmux-agents-project-sync; do
  cat > "$tmp/bin/$name" <<'STUB'
#!/bin/sh
printf '%s\n' "${0##*/}" >> "$HOOK_LOG"
printf 'hook stdout\n'
printf 'hook stderr\n' >&2
exit "$HOOK_STATUS"
STUB
  chmod +x "$tmp/bin/$name"
done
tmux -L "$sock" -f /dev/null new-session -d -s hooks cat
tmux -L "$sock" has-session
socket="$(tmux -L "$sock" display -p '#{socket_path}')"
case "$socket" in ''|*/default) echo 'unsafe test socket' >&2; exit 1 ;; esac
export TMUX="$socket,1,0"
tmux set -g default-shell /bin/sh
# Install the shipped hooks without starting interactive UI or status commands.
sed -n '/^set-hook /p' "$root/tmux/tmux-agents.conf" | sed "s|\$TMUX_AGENTS_BIN|$tmp/bin|g" > "$tmp/hooks.conf"
tmux source-file "$tmp/hooks.conf"
# Install project hooks through the same function used by the launchers.
TMUX_AGENTS_STUB_DIR="$tmp/bin" TMUX_MAIN_SEQUENCE_SESSION=hooks \
  "$TMUX_AGENTS_RS" __unit fixture project-hooks "$(tmux display -p -t hooks '#{session_id}')" "$tmp/read" "$tmp/write"
{
  tmux show-hooks -g
  tmux show-hooks -gw
  tmux show-hooks -t hooks
  tmux show-hooks -w -t hooks
} > "$tmp/installed"
python3 - "$tmp" <<'PY'
import os
import re
from pathlib import Path
import shlex
import subprocess
import sys

root = Path(sys.argv[1])
hooks = []
for line in (root / 'installed').read_text().splitlines():
    words = shlex.split(line)
    if 'run-shell' in words:
        index = words.index('run-shell')
        assert words[index + 1] == '-b', line
        hooks.append((words[0], re.sub(r'#\{[^}]+\}', 'test-target', words[index + 2])))
assert len(hooks) == 12, hooks
for name, command in hooks:
    for status in (0, 23):
        log = root / 'calls'
        log.write_text('')
        env = dict(os.environ, HOOK_LOG=str(log), HOOK_STATUS=str(status))
        result = subprocess.run(['/bin/sh', '-c', command], env=env, capture_output=True)
        assert not result.stdout and not result.stderr, (name, status, result.stdout, result.stderr)
        calls = log.read_text().splitlines()
        assert calls, (name, 'hook did not run')
        if name.split('[')[0] in ('pane-died', 'pane-exited', 'after-kill-pane', 'window-unlinked') and '[42]' in name:
            first = 'tmux-agent-report' if name.startswith('pane-died') else 'tmux-agents'
            assert calls == [first, 'tmux-peers'], (name, status, calls)
        assert result.returncode == status, (name, status, result.returncode)
    print(f'ok    {name}: silent on success/failure; command sequence preserved')
PY
