#!/usr/bin/env bash
# Outside-tmux start creates/reuses project sessions; attach/switch is stubbed.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
sock="tmux-agents-start-outside-$$"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-agents-start-outside.XXXXXX")"
mkdir -p "$tmp/bin" "$tmp/project's space.v1:api"
TEST_TMUX="$(command -v tmux)"
export TEST_TMUX TEST_SOCKET="$sock" TEST_LOG="$tmp" SHELL=/bin/sh
export XDG_STATE_HOME="$tmp/state" TMUX_SPAWN_BIN="$tmp/bin"
printf 'set -g default-shell /bin/sh\n' > "$tmp/tmux.conf"
# Real tmux owns all panes. Only terminal attachment is replaced at the boundary.
cat > "$tmp/bin/tmux" <<'WRAPPER'
#!/bin/sh
case "$1" in
  attach-session|switch-client)
    printf '%s\n' "$*" >> "$TEST_LOG/clients"
    if [ "$1" = attach-session ] && [ -f "$TEST_LOG/nested" ]; then exit 1; fi
    exit 0 ;;
esac
exec "$TEST_TMUX" -L "$TEST_SOCKET" -f "$TEST_LOG/tmux.conf" "$@"
WRAPPER
chmod +x "$tmp/bin/tmux"
export PATH="$tmp/bin:$PATH"
for agent in claude codex; do
  cat > "$tmp/bin/$agent" <<'STUB'
#!/usr/bin/env bash
printf 'FAKE %s\n' "${0##*/}"
printf '%s\0' "$@" > "$TEST_LOG/$TMUX_PANE.args"
printf '%s\n' "${CODEX_HOME:-}" > "$TEST_LOG/$TMUX_PANE.home"
printf '%s\n' "${0##*/}" > "$TEST_LOG/$TMUX_PANE.ready"
exec cat
STUB
  chmod +x "$tmp/bin/$agent"
done
. "$here/tests/helpers/cleanup.sh"
# shellcheck disable=SC2329
cleanup() { cleanup_test_server || return; rm -rf "$tmp"; }
trap cleanup EXIT
python3 - "$here" "$tmp" <<'PY'
import os
from pathlib import Path
import subprocess
import sys
import time

repo, tmp = map(Path, sys.argv[1:])
project = tmp / "project's space.v1:api"
session = "project's space_v1_api"
launcher = str(repo / 'bin/tmux-agents')
env = dict(os.environ)
env.pop('TMUX', None)
env.pop('TMUX_PANE', None)

def tmux(*args):
    return subprocess.check_output(['tmux', *args], text=True).strip()

def start(*args, cwd=project, extra=None):
    result = subprocess.run([launcher, 'start', *args], cwd=cwd,
                            env=dict(env, **(extra or {})), capture_output=True, text=True)
    assert result.returncode == 0, (args, result.stdout, result.stderr)
    return result

def ready(target, kind):
    pane = tmux('display', '-p', '-t', target + ':', '#{pane_id}')
    for _ in range(100):
        path = tmp / (pane + '.ready')
        if path.exists():
            assert path.read_text().strip() == kind
            screen = tmux('capture-pane', '-p', '-S', '-', '-t', pane)
            if 'FAKE ' + kind in screen:
                return pane
        time.sleep(.05)
    raise AssertionError((pane, tmux('capture-pane', '-p', '-S', '-', '-t', pane)))

def args(pane):
    return (tmp / (pane + '.args')).read_bytes().split(b'\0')[:-1]

# No server exists: invalid role selection must not create one.
bad = subprocess.run([launcher, 'start', 'chain', '--main', 'missing-m83-agent'],
                     cwd=project, env=env, capture_output=True, text=True)
assert bad.returncode != 0 and 'unknown main' in bad.stderr, bad
assert subprocess.run(['tmux', 'has-session'], capture_output=True).returncode != 0
start('chain', '--main', 'codex', '--name', 'team window')
first = ready('=' + session, 'codex')
assert tmux('display', '-p', '-t', first, '#{window_name}') == 'team window'
assert tmux('display', '-p', '-t', first, '#{@role}') == 'main'
assert b'start the chain' in args(first)[-1]
assert (tmp / 'clients').read_text().splitlines() == ['attach-session -t =' + session]
assert tmux('list-panes', '-s', '-t', '=' + session, '-F', '#{pane_id}') == first
print('ok    no server: chain creates one project session, starts main and attaches')

# Reuse the same session, keep its existing work and focus the new team window.
start('chain', '--main', 'claude')
second = ready('=' + session, 'claude')
assert first != second
assert set(tmux('list-panes', '-s', '-t', '=' + session, '-F', '#{pane_id}').splitlines()) == {first, second}
print('ok    existing project session is reused with a fresh focused window')

# Plain launches preserve opaque arguments and configured profile homes.
opaque = ["quote' $value; *", '', 'two\nlines']
start('extra', '--name', 'plain', '--exact', '--', *opaque,
      extra={'TMUX_AGENTS_CODEX_HOMES': 'extra=' + str(tmp / 'profile')})
plain = ready('=' + session, 'codex')
assert args(plain)[-3:] == [a.encode() for a in opaque]
assert (tmp / (plain + '.home')).read_text().strip() == str(tmp / 'profile')
assert tmux('display', '-p', '-t', plain, '#{@agent}') == 'plain'
print('ok    plain/profile start preserves name, home and exact argv')

# Role launches still expand names and apply role defaults in the new pane.
role_project = tmp / 'role-project'
role_project.mkdir()
start('main', cwd=role_project, extra={'TMUX_AGENTS_CHAIN_MAIN': 'claude',
                     'TMUX_AGENTS_CHAIN_MAIN_ARGS': '--name {name}'})
role = ready('=role-project', 'claude')
assert args(role)[-2:] == [b'--name', b'role-project-main']
assert tmux('display', '-p', '-t', role, '#{@role}') == 'main'
print('ok    role start preserves configured args and name expansion')

# A nested caller without TMUX cannot attach; switch its client instead.
(tmp / 'nested').touch()
start('codex', cwd=Path('/'))
ready('=root', 'codex')
assert (tmp / 'clients').read_text().splitlines()[-2:] == [
    'attach-session -t =root', 'switch-client -t =root']
print('ok    root directory names session root; failed attachment switches client')
PY
