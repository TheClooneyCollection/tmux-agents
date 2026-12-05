#!/usr/bin/env bash
# Chain target selection, stdout, validation and rename ordering, private socket.
set -eu
here="$(cd "$(dirname "$0")/.." && pwd)"
sock="tmux-agents-chain-target-$$"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-agents-chain-target.XXXXXX")"
real_tmux="$(command -v tmux)"
mkdir -p "$tmp/bin" "$tmp/project's space"
unset TMUX TMUX_PANE CLAUDECODE TMUX_AGENTS_KIND TMUX_AGENTS_PINNED TMUX_AGENTS_DEPTH
unset TMUX_AGENTS_CHAIN_MAIN TMUX_AGENTS_CHAIN_SECONDARY TMUX_AGENTS_CHAIN_WORKER
unset TMUX_AGENTS_NAME_FORMAT TMUX_START_NAME_EXACT TMUX_START_CHAIN_WORK
export XDG_STATE_HOME="$tmp/state" TMUX_SPAWN_BIN="$tmp/bin" TEST_LOG="$tmp"
export TEST_TMUX="$real_tmux" TEST_SOCKET="$sock" TEST_LAUNCHER="$here/bin/tmux-agents-start"
# All commands, including children with TMUX unset, are confined to this socket.
cat > "$tmp/bin/tmux" <<'WRAPPER'
#!/bin/sh
exec "$TEST_TMUX" -L "$TEST_SOCKET" "$@"
WRAPPER
chmod +x "$tmp/bin/tmux"
export PATH="$tmp/bin:$PATH"
for agent in claude codex; do
  cat > "$tmp/bin/$agent" <<'STUB'
#!/usr/bin/env bash
set -eu
printf 'FAKE %s\n' "${0##*/}"
tmux show-options -w -v -t "$TMUX_PANE" automatic-rename > "$TEST_LOG/$TMUX_PANE.auto"
tmux show-options -w -v -t "$TMUX_PANE" allow-rename > "$TEST_LOG/$TMUX_PANE.allow"
printf '%s\0' "$@" > "$TEST_LOG/$TMUX_PANE.args"
printf '%s\n' "$PWD" > "$TEST_LOG/$TMUX_PANE.cwd"
if [ ! -f "$TEST_LOG/$TMUX_PANE.current" ]; then
printf '\033]2;chain-title-race\007\033kchain-rename-race\033\\'
# Force the kind banner into history before declaring readiness.
i=0
while [ "$i" -lt 100 ]; do echo "scroll-output-$i"; i=$((i+1)); done
printf 'FAKE READY\n'
fi
printf '%s\n' "${0##*/}" > "$TEST_LOG/$TMUX_PANE.ready"
if [ -f "$TEST_LOG/$TMUX_PANE.current" ]; then
  while IFS= read -r line; do
    [ "$line" != finish ] || exit 23
    if [ "$line" = nested ]; then
      status=0
      /bin/bash "$TEST_LAUNCHER" chain || status=$?
      printf '%s\n' "$status" > "$TEST_LOG/$TMUX_PANE.nested"
    fi
  done
else
  exec cat
fi
STUB
  chmod +x "$tmp/bin/$agent"
done
tmux -L "$sock" -f /dev/null new-session -d -s source -x 180 -y 50 -c "$tmp" cat
tmux -L "$sock" has-session || { echo 'ABORT: test server not up'; exit 1; }
S="$(tmux -L "$sock" display -p '#{socket_path}')"
case "$S" in ''|*/default) echo 'ABORT: unsafe socket'; tmux -L "$sock" kill-server; exit 1 ;; esac
export TMUX="$S,1,0"
. "$here/tests/helpers/cleanup.sh"
# shellcheck disable=SC2329
cleanup() {
  local status=$? pane
  if [ "$status" -ne 0 ]; then
    tmux list-panes -a -F '#{pane_id} #{pane_height} #{history_size} #{@agent}' > "$tmp/panes.log" 2>&1 || true
    for pane in $(tmux list-panes -a -F '#{pane_id}'); do
      tmux capture-pane -p -S - -t "$pane" > "$tmp/$pane.screen" 2>&1 || true
      tmux show-options -p -t "$pane" > "$tmp/$pane.options" 2>&1 || true
    done
  fi
  cleanup_test_server || return
  if [ "$status" -eq 0 ]; then rm -rf "$tmp"
  else echo "Retained failure diagnostics: $tmp" >&2; fi
}
trap cleanup EXIT
tmux set -g default-shell /bin/sh
tmux set -g automatic-rename on
tmux set -g allow-rename on
tmux new-session -d -s destination -c "$tmp" cat
tmux new-window -d -t destination:2 -c "$tmp" cat
python3 - "$here" "$tmp" "$S" <<'PY'
import os
from pathlib import Path
import re
import shlex
import subprocess
import sys
import time

repo, tmp, socket = sys.argv[1:]
root = Path(tmp)
project = root / "project's space"
launcher = str(Path(repo) / 'bin/tmux-agents-start')
env = dict(os.environ, TMUX_PANE='%0')

def tmux(*args):
    return subprocess.check_output(['tmux', *args], text=True).strip()

def field(pane, name):
    return tmux('display', '-p', '-t', pane, '#{' + name + '}')

def windows():
    return tmux('list-windows', '-a', '-F', '#{session_id}:#{window_id}:#{window_index}')

def active(session):
    return tmux('list-windows', '-t', session, '-F', '#{window_id}:#{window_active}')

def selected(session):
    return next(line.split(':')[0] for line in active(session).splitlines() if line.endswith(':1'))

def ready(pane, kind):
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        marker = root / (pane + '.ready')
        history = tmux('capture-pane', '-p', '-S', '-', '-t', pane)
        if (marker.exists() and marker.read_text().strip() == kind
                and 'FAKE READY' in history
                and field(pane, 'pane_title') == 'chain-title-race'):
            # Negative control: the previous viewport predicate misses this
            # fully initialized stub after deterministic output scrolling.
            assert 'FAKE ' + kind in history, (pane, history)
            screen = tmux('capture-pane', '-p', '-t', pane)
            assert 'FAKE ' + kind not in screen, (pane, screen)
            return
        time.sleep(.025)
    raise AssertionError(('stub not ready', pane, history))

def launch(args, *, name, cwd=project, kind='claude', environment=env, target=None):
    source_before, dest_before = selected('source'), selected('destination')
    # /bin/bash is intentionally explicit: macOS ships Bash 3.2, whose nounset
    # semantics differ for the empty role-options array.
    result = subprocess.run(['/bin/bash', launcher, 'chain', *map(str, args)],
                            env=environment, cwd=cwd, capture_output=True)
    assert result.returncode == 0, (args, result.returncode, result.stderr)
    assert re.fullmatch(rb'%[0-9]+\n', result.stdout), (args, result.stdout)
    assert result.stderr == b'', (args, result.stderr)
    pane = result.stdout.decode().strip()
    ready(pane, kind)
    assert (root / (pane + '.auto')).read_text().strip() == 'off'
    assert (root / (pane + '.allow')).read_text().strip() == 'off'
    assert field(pane, 'window_name') == name, (pane, field(pane, 'window_name'), name)
    actual_cwd = (root / (pane + '.cwd')).read_text().strip()
    assert Path(actual_cwd).resolve() == Path(cwd).resolve(), (actual_cwd, str(cwd))
    assert field(pane, '@agent') != name, 'window name leaked into agent identity'
    assert field(pane, '@agent').startswith(kind + '-'), field(pane, '@agent')
    if target:
        assert field(pane, 'session_name') == target
        assert selected('source') == source_before
        assert selected('destination') == dest_before
    else:
        assert field(pane, 'session_name') == 'source'
        assert selected('source') == field(pane, 'window_id')
    print('ok   ', args or ['default chain'])
    return pane

# Chain help succeeds before it needs a caller pane or server connection.
for help_flag in ('--help', '-h'):
    help_env = dict(env, TMUX='/nonexistent/tmux-chain-help-socket,1,0')
    help_env.pop('TMUX_PANE', None)
    result = subprocess.run(['/bin/bash', launcher, 'chain', help_flag],
                            env=help_env, capture_output=True)
    assert result.returncode == 0, (help_flag, result.stderr)
    assert b'start chain' in result.stdout and result.stderr == b''
    print('ok    chain help', help_flag)

# No role flags exercises empty role-options under Bash 3.2.
first = launch(['--new-window'], name=project.name)
assert field(first, '@agent') == 'claude-project-s-space-main', field(first, '@agent')
launch(['--name', "window's label", '--target', 'destination'],
       name="window's label", target='destination')
# The initial destination has 0 and 2 occupied; next free index is 1.
assert tmux('display', '-p', '-t', 'destination:1', '#{window_name}') == "window's label"
launch(['--target', 'destination:7', '--main', 'codex', project,
        '--name', 'explicit index', '--secondary', 'claude', '--worker', 'codex'],
       name='explicit index', kind='codex', target='destination')
assert tmux('display', '-p', '-t', 'destination:7', '#{window_name}') == 'explicit index'
# DIR also works after all role flags; --name is allowed without a target.
launch(['--worker', 'claude', '--main', 'claude', '--secondary', 'codex',
        '--name', 'focused custom', project], name='focused custom')
launch(['--new-window', '/'], name='root', cwd=Path('/'))
outside = dict(env)
outside.pop('TMUX', None)
outside.pop('TMUX_PANE', None)
launch(['--target', 'destination:8', project], name=project.name,
       environment=outside, target='destination')
# These calls must exercise TMUX itself, not the wrapper's forced -L.
# The unset-TMUX case above keeps its wrapper to avoid the user's server.
assert socket and Path(socket).name != 'default' and Path(socket).is_socket(), socket
real_path = os.pathsep.join(part for part in outside['PATH'].split(os.pathsep)
                            if part != str(root / 'bin'))
for socket_env in (socket, socket + ',1,0'):
    no_pane = dict(outside, TMUX=socket_env, PATH=real_path)
    launch(['--target', 'destination', project], name=project.name,
           environment=no_pane, target='destination')

# Every rejection must be diagnosed on stderr and leave all windows intact.
bad = [
    ['--target'], ['--target', ''], ['--target', '--name'],
    ['--name'], ['--name', ''], ['--name', '--target'],
    ['--target', 'no-such-session'], ['--target', 'destination:7'],
    ['--target', 'destination:nope'], ['--target', ':9'],
    [str(root / 'missing')], [project, project], ['--unknown'],
]
for role in ('main', 'secondary', 'worker'):
    bad += [['--target', 'destination', '--' + role, 'missing-agent-xyz'],
            ['--' + role], ['--' + role, '']]
for args in bad:
    before = windows()
    source_before, dest_before = selected('source'), selected('destination')
    result = subprocess.run(['/bin/bash', launcher, 'chain', *map(str, args)],
                            env=env, cwd=project, capture_output=True)
    assert result.returncode != 0, ('accepted invalid args', args)
    assert result.stdout == b'', (args, result.stdout)
    assert result.stderr.strip(), ('no diagnostic', args)
    assert windows() == before, ('created window on failure', args)
    assert selected('source') == source_before and selected('destination') == dest_before
    print('ok    rejects', args)
# Current-pane launches run through a real shell and retain its terminal.
def wait_for(predicate):
    deadline = time.monotonic() + 12
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(.025)
    raise AssertionError('timed out waiting for shell/stub')

def send(pane, command):
    tmux('send-keys', '-t', pane, '-l', command)
    tmux('send-keys', '-t', pane, 'Enter')

current = tmux('new-window', '-P', '-F', '#{pane_id}', '-t', 'source:',
               '-n', 'keep this window', '-c', str(root))
sibling = tmux('split-window', '-d', '-P', '-F', '#{pane_id}', '-t', current, 'cat')
(root / (current + '.current')).touch()
# Stable configured options (the stub suppresses terminal title output here).
tmux('set-option', '-w', '-t', current, 'automatic-rename', 'off')
tmux('set-option', '-w', '-t', current, 'allow-rename', 'on')
identity = (field(current, 'window_id'), field(current, 'window_name'), windows())
status_file = root / 'current.status'
returned = root / 'returned.cwd'
for directory in (project, Path('/')):
    for file in (root / (current + '.ready'), status_file):
        file.unlink(missing_ok=True)
    base = 'codex-' + (directory.name.replace("'", '-').replace(' ', '-') or '-') + '-main'
    names = tmux('list-panes', '-a', '-F', '#{@agent}').splitlines()
    expected, suffix = base, 1
    while expected in names:
        suffix += 1
        expected = base + '-' + str(suffix)
    command = shlex.join(['/bin/bash', launcher, 'chain', str(directory), '--main', 'codex'])
    send(current, command + '; echo $? > ' + shlex.quote(str(status_file)) +
         '; pwd > ' + shlex.quote(str(returned)))
    wait_for(lambda: (root / (current + '.ready')).exists())
    assert (field(current, 'window_id'), field(current, 'window_name'), windows()) == identity
    assert field(current, '@role') == 'main'
    assert field(current, '@tracked') == '1' and field(current, '@state') == 'working'
    assert field(current, '@agent') == expected, (field(current, '@agent'), expected)
    assert (root / (current + '.cwd')).read_text().strip() == str(directory)
    assert (root / (current + '.auto')).read_text().strip() == 'off'
    assert (root / (current + '.allow')).read_text().strip() == 'on'
    # A nested same-tty command must refuse an occupied identity before mutation.
    occupied = tmux('show-options', '-p', '-t', current)
    nested = root / (current + '.nested')
    nested.unlink(missing_ok=True)
    send(current, 'nested')
    wait_for(nested.exists)
    assert nested.read_text().strip() != '0'
    assert tmux('show-options', '-p', '-t', current) == occupied
    assert selected('source') == identity[0] and field(current, 'pane_active') == '1'
    assert not any(line.strip() == current for line in
                   tmux('capture-pane', '-p', '-S', '-', '-t', current).splitlines())
    # A separate process with this pane ID has no terminal and cannot impersonate it.
    refused = subprocess.run(['/bin/bash', launcher, 'chain'], env=dict(env, TMUX_PANE=current),
                             capture_output=True)
    assert refused.returncode and b'--new-window' in refused.stderr
    assert tmux('show-options', '-p', '-t', current) == occupied
    send(current, 'finish')
    wait_for(status_file.exists)
    assert status_file.read_text().strip() == '23'
    wait_for(returned.exists)
    assert returned.read_text().strip() == str(root)
    assert not field(current, '@agent_id') and field(current, '@resume_shell') == '1'
    print('ok    current pane directory, identity, status and returned shell', directory)

# Refusal on an actual own tty includes generic/named and partial identity.
for key, value in (('@agent', 'generic-main'), ('@tracked', '0'), ('@agent_id', 'partial'),
                   ('@state', 'idle'), ('@shell', '1'), ('@peers', sibling)):
    tmux('set-option', '-p', '-t', current, key, value)
    before = tmux('show-options', '-p', '-t', current)
    status_file.unlink()
    send(current, shlex.join(['/bin/bash', launcher, 'chain']) +
         '; echo $? > ' + shlex.quote(str(status_file)))
    wait_for(status_file.exists)
    assert status_file.read_text().strip() != '0', key
    assert tmux('show-options', '-p', '-t', current) == before, key
    assert windows() == identity[2]
    tmux('set-option', '-pu', '-t', current, key)
    print('ok    own tty refuses occupied state', key)
# A clean unlabelled pane still needs terminal stdin AND stdout.
for redirection in (' </dev/null', ' >' + shlex.quote(str(root / 'redirected'))):
    status_file.unlink()
    before = tmux('show-options', '-p', '-t', current)
    send(current, shlex.join(['/bin/bash', launcher, 'chain']) + redirection +
         '; echo $? > ' + shlex.quote(str(status_file)))
    wait_for(status_file.exists)
    assert status_file.read_text().strip() != '0'
    assert tmux('show-options', '-p', '-t', current) == before
# Wrong TMUX_PANE and FROM_PANE cannot grant terminal ownership.
status_file.unlink()
send(current, shlex.join(['env', 'TMUX_PANE=' + sibling, 'FROM_PANE=' + current,
                          '/bin/bash', launcher, 'chain']) +
     '; echo $? > ' + shlex.quote(str(status_file)))
wait_for(status_file.exists)
assert status_file.read_text().strip() != '0'
print('PASS: chain placement, terminal ownership, names, stdout and rename ordering')
PY
