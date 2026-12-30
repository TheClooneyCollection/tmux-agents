#!/usr/bin/env bash
# Outside-tmux start creates/reuses project sessions; terminal attachment is stubbed.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
sock="tmux-agents-start-outside-$$"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-agents-start-outside.XXXXXX")"
mkdir -p "$tmp/bin" "$tmp/project's space.v1:api"
TEST_TMUX="$(command -v tmux)"
export TEST_TMUX TEST_SOCKET="$sock" TEST_LOG="$tmp" SHELL=/bin/sh
export HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/config"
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
printf '%s\n' "${CLAUDECODE-unset}" "${TMUX_AGENTS_PINNED-unset}" "${TMUX_AGENTS_ID-unset}" "${TMUX_AGENTS_DEPTH-unset}" "${TMUX_AGENTS_KIND-unset}" > "$TEST_LOG/$TMUX_PANE.identity"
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
import pty
import shlex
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
missing = subprocess.run([launcher, 'start', 'chain', '--target', 'missing'],
                         cwd=project, env=env, capture_output=True, text=True)
assert missing.returncode != 0 and 'no tmux server running' in missing.stderr, missing
# Save a complete profile without starting a server; its first launch must
# return only a pane ID with no connection warning on stderr.
profile = tmp / 'cold.tsv'
profile.write_text(''.join(role + '\tcodex\t\n' for role in
                          ('main', 'designer', 'interface', 'worker', 'reviewer', 'runner', 'researcher')))
subprocess.run([launcher, 'chain-profile', 'save', 'cold', str(profile)], env=env,
               check=True, capture_output=True)
assert subprocess.run(['tmux', 'has-session'], capture_output=True).returncode != 0
first_result = start('chain', '--profile', 'cold', '--name', 'team window')
first = ready('=' + session, 'codex')
assert tmux('display', '-p', '-t', first, '#{window_name}') == 'team window'
assert tmux('display', '-p', '-t', first, '#{@role}') == 'main'
assert b'start the chain' in args(first)[-1]
assert first_result.stdout == first + '\n'
assert first_result.stderr == '', first_result.stderr
assert not (tmp / 'clients').exists()
assert tmux('list-panes', '-s', '-t', '=' + session, '-F', '#{pane_id}') == first
print('ok    no server: chain creates one project session, starts main and prints pane ID without attaching')

# Reuse the same session, keep its existing work and focus the new team window.
second_result = start('chain', '--main', 'claude', extra={
    'CLAUDECODE': 'parent-claude', 'TMUX_AGENTS_ID': 'a000000000001', 'TMUX_AGENTS_PINNED': 'parent-pin',
    'TMUX_AGENTS_DEPTH': 'parent-depth', 'TMUX_AGENTS_KIND': 'parent-kind'})
second = ready('=' + session, 'claude')
assert first != second
assert second_result.stdout == second + '\n'
assert (tmp / (second + '.identity')).read_text().splitlines() == ['unset', 'unset', tmux('display', '-p', '-t', second, '#{@agent_id}'), '0', 'claude']
assert tmux('display', '-p', '-t', second, '#{window_active}') == '1'
command = tmux('display', '-p', '-t', second, '#{pane_start_command}')
words = shlex.split(command)
if len(words) == 1:
    words = shlex.split(words[0])
for marker in ("CLAUDECODE", "TMUX_AGENTS_ID", "TMUX_AGENTS_PINNED", "TMUX_AGENTS_DEPTH", "TMUX_AGENTS_KIND"):
    assert any(pair == ("-u", marker) for pair in zip(words, words[1:])), command
assert not any(value in command for value in ['parent-claude', 'parent-pin', 'parent-depth', 'parent-kind'])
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

# Terminal attachment requires both stdin and stdout to be terminals.
def terminal_start(stdin_tty, stdout_tty, expected=0):
    master, slave = pty.openpty()
    try:
        result = subprocess.run([launcher, 'start', 'codex'], cwd='/', env=env,
                                stdin=slave if stdin_tty else subprocess.DEVNULL,
                                stdout=slave if stdout_tty else subprocess.PIPE,
                                stderr=subprocess.PIPE, text=True)
        assert result.returncode == expected, result
        if not stdout_tty and expected == 0:
            assert result.stdout == tmux('display', '-p', '-t', '=root:', '#{pane_id}') + '\n'
    finally:
        os.close(slave)
        os.close(master)
    ready('=root', 'codex')

terminal_start(True, False)
terminal_start(False, True)
assert not (tmp / 'clients').exists()
terminal_start(True, True)
assert (tmp / 'clients').read_text().splitlines() == ['attach-session -t =root']
(tmp / 'nested').touch()
terminal_start(True, True, expected=1)
assert (tmp / 'clients').read_text().splitlines() == ['attach-session -t =root'] * 2
print('ok    root session: attach only with both ttys; failure never switches another client')

# Parent rollback must find the actual wrapper-routed socket namespace when
# TMUX is absent.
# Fail only publication's live root recheck, in either implementation, through
# a tmux stub ahead of the socket wrapper on PATH.
failing = tmp / 'failing-tmux'
failing.mkdir()
(failing / 'tmux').write_text(
    '#!/bin/bash\n'
    'case "$*" in\n'
    "  *'#{pane_id}\t#{@agent_id}\t#{@agent}\t#{@role}\t#{@parent}\t#{pane_dead}\t#{@shell}'*) exit 1 ;;\n"
    'esac\n'
    f'exec {shlex.quote(str(tmp / "bin/tmux"))} "$@"\n')
(failing / 'tmux').chmod(0o755)
failed_env = dict(env, PATH=str(failing) + os.pathsep + env['PATH'])
state = tmp / 'state'
sentinel = state / 'tmux-agents/default/sessions/a000000000000'
sentinel.parent.mkdir(parents=True, exist_ok=True)
sentinel.write_text('unrelated namespace record\n')
for placement in ('outside', 'target'):
    windows_before = tmux('list-windows', '-a', '-F', '#{window_id}')
    # Registration happens before publication. Rollback removes session records
    # immediately, while the next registry snapshot prunes stale pane IDs.
    records_before = {str(p): p.read_bytes() for p in state.rglob('sessions/a*') if p.is_file()}
    command = [str(repo / 'bin/tmux-agents-start'), 'chain', str(project), '--profile', 'cold']
    if placement == 'target':
        command += ['--target', session]
    result = subprocess.run(command, env=failed_env, cwd=project, capture_output=True, text=True)
    assert result.returncode != 0 and not result.stdout, result
    assert 'could not publish' in result.stderr, result.stderr
    assert tmux('list-windows', '-a', '-F', '#{window_id}') == windows_before
    actual_records = {str(p): p.read_bytes() for p in state.rglob('sessions/a*') if p.is_file()}
    assert actual_records == records_before, (placement, set(actual_records) - set(records_before))
    registry = state / 'tmux-agents' / env['TEST_SOCKET'] / 'registry'
    # The Rust leg prunes with the binary's core unit; the bash leg has no build.
    if os.environ.get('TMUX_AGENTS_IMPL') == 'rust':
        prune = [os.environ['TMUX_AGENTS_RS'], 'core']
    else:
        prune = ['python3', '-S', str(repo / 'bin/tmux_agents_core.py')]
    subprocess.run([*prune, 'json', str(registry)], env=env, stdout=subprocess.DEVNULL, check=True)
    live = set(tmux('list-panes', '-a', '-F', '#{@agent_id}').splitlines())
    assert {p.stem for p in registry.glob('a*.json')} <= live
    print('ok    parent rollback uses actual named socket namespace', placement)

PY
