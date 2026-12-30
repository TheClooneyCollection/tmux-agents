#!/usr/bin/env bash
# Retry-lock isolation across sockets and receivers, on private per-socket queues.
# RETRY_ISOLATION_BIN may select an old/frozen bin directory for red/green checks.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-retry-isolation.XXXXXX")"
sock_a="tmux-retry-isolation-a-$$"
sock_b="tmux-retry-isolation-b-$$"
. "$here/tests/helpers/cleanup.sh"
# shellcheck disable=SC2329
cleanup() {
  cleanup_test_server "$sock_a" || return
  cleanup_test_server "$sock_b" || return
  rm -rf "$tmp"
}
trap cleanup EXIT
python3 - "${RETRY_ISOLATION_BIN:-$here/bin}" "$tmp" "$sock_a" "$sock_b" <<'PY'
import hashlib
import os
import pathlib
import select
import shlex
import shutil
import signal
import subprocess
import sys
import time

source, temporary, socket_a, socket_b = sys.argv[1:]
root = pathlib.Path(temporary)
# Both legs keep the queue under /tmp/tmux-agents-UID/queue/SOCKET; the private
# sockets keep it separate and cleanup_test_server removes it.
queue = pathlib.Path(f'/tmp/tmux-agents-{os.getuid()}/queue')
bins = root / 'bin'
shutil.copytree(source, bins)
print('source ask sha256=' + hashlib.sha256((pathlib.Path(source)/'tmux-ask').read_bytes()).hexdigest(), flush=True)
tools = root / 'tools'
tools.mkdir()
real_tmux = shutil.which('tmux')
assert real_tmux
# Observe the retry lock from the first tmux call on each side of it. Before
# the lock (no --retry-locked ancestor) a caller reports 'attempt'; inside it
# (a --retry-locked ancestor) 'acquired', with the .retry.lock whose recorded
# PID is an ancestor. The holder then pauses until the release gate opens.
# Both legs take the lock in-process (Rust) or in a Perl helper (bash), so the
# LOCK_NB flag of the flock call is not read here: a retry that blocks is one
# that stays outside the lock while the holder pauses, then gets inside after
# the release.
(tools / 'retry-gate.py').write_text(r'''
import os, pathlib, subprocess, sys
label, phase = os.environ['RETRY_LABEL'], pathlib.Path(os.environ['RETRY_PHASE'])
procs = {}
for line in subprocess.run(['ps', '-axo', 'pid=,ppid=,command='], capture_output=True, text=True).stdout.splitlines():
    fields = line.split(None, 2)
    if len(fields) >= 2:
        procs[int(fields[0])] = (int(fields[1]), fields[2] if len(fields) > 2 else '')
chain, pid = [], os.getppid()
while pid in procs and pid > 1 and pid not in chain:
    chain.append(pid)
    pid = procs[pid][0]
inside = any('--retry-locked' in procs[p][1] for p in chain)
kind = 'acquired' if inside else 'attempt'
try:
    os.close(os.open(phase / (label + '.' + kind), os.O_CREAT | os.O_EXCL | os.O_WRONLY))
except FileExistsError:
    sys.exit(0)
path = ''
for sock in os.environ['RETRY_SOCKETS'].split() if inside else ():
    lock = pathlib.Path(os.environ['RETRY_QUEUE']) / sock / '.retry.lock'
    try:
        if int(lock.read_text().strip() or 0) in chain:
            path = str(lock)
    except (OSError, ValueError):
        pass
with open(os.environ['RETRY_EVENTS'], 'a') as f:
    f.write('\t'.join((label, kind, path, '0')) + '\n')
if inside and os.environ.get('RETRY_HOLD'):
    with open(os.environ['RETRY_RELEASE']) as gate:
        if not gate.readline():
            sys.exit('release gate closed')
''')
# Capture the exact message buffer, without waiting for cat/PTY output timing.
(tools/'tmux').write_text('''#!/bin/sh
if [ -n "${RETRY_EVENTS:-}" ] && [ ! -e "$RETRY_PHASE/$RETRY_LABEL.acquired" ]; then
  "$RETRY_PYTHON" "$RETRY_GATE" || exit 1
fi
if [ "$1" = paste-buffer ]; then
  shift
  previous=""
  for argument in "$@"; do
    if [ "$previous" = -b ]; then
      "$RETRY_REAL_TMUX" show-buffer -b "$argument" >>"$RETRY_CAPTURE"
      break
    fi
    previous="$argument"
  done
  set -- paste-buffer "$@"
fi
exec "$RETRY_REAL_TMUX" "$@"
''')
for p in (tools/'tmux',):
    p.chmod(0o755)
runner = root/'run-retry'
runner.write_text('''#!/bin/sh
"$RETRY_BIN/tmux-ask" --retry --to "$1"
rc=$?
printf '%s\tdone\t%s\t0\n' "$RETRY_LABEL" "$rc" >"$RETRY_EVENTS"
exit "$rc"
''')
runner.chmod(0o755)
env = dict(os.environ, XDG_STATE_HOME=str(root/'state'), TMUX_ASK_IDLE_SECS='0',
           TMUX_ASK_ENTER_DELAY='0', TMUX_ASK_COPY_IDLE_SECS='0')
for key in ('TMUX', 'TMUX_PANE', 'TMUX_ASK_IDENTITY_LOCKED', 'PERL5OPT', 'PERL5LIB'):
    env.pop(key, None)

def tmux(sock, *args):
    return subprocess.check_output([real_tmux, '-L', sock, *args], env=env, text=True).strip()

sockets = {}
for sock in (socket_a, socket_b):
    tmux(sock, '-f', '/dev/null', 'new-session', '-d', '-s', 'work', '-c', str(root), 'cat')
    tmux(sock, 'has-session')
    path = tmux(sock, 'display-message', '-p', '#{socket_path}')
    assert path and not path.endswith('/default'), 'unsafe test socket'
    sockets[sock] = path
    tmux(sock, 'set', '-g', 'default-shell', '/bin/sh')
    tmux(sock, 'set', '-p', '-t', '%0', '@agent', 'main')
    tmux(sock, 'set', '-p', '-t', '%0', '@agent_id', 'a000000000001')
    for index, name in ((2, 'one'), (3, 'two')):
        pane = tmux(sock, 'new-window', '-d', '-t', 'work', '-P', '-F', '#{pane_id}', 'cat')
        assert pane == '%' + str(index-1)
        tmux(sock, 'set', '-p', '-t', pane, '@agent', name)
        tmux(sock, 'set', '-p', '-t', pane, '@agent_id', f'a{index:012x}')
    (queue/sock).mkdir(parents=True, exist_ok=True)

failed = 0
checks = 0
processes = []
def check(label, condition):
    global failed, checks
    checks += 1
    failed += not bool(condition)
    print(('ok    ' if condition else 'FAIL  ') + label, flush=True)

def staged(sock, receiver, marker, epoch):
    pane = '%1' if receiver == 'one' else '%2'
    aid = 'a000000000002' if receiver == 'one' else 'a000000000003'
    body = queue/sock/f'{epoch}-000001-{pane[1:]}.undelivered'
    # Mix old queue metadata with new token-bearing messages across retries.
    token = f'm{epoch:012x}' if 'contender' in marker else ''
    suffix = ' · '+token if token else ''
    body.write_text('[notice from main to '+receiver+' via tmux-ask'+suffix+']\n'+marker+'\n[end of notice from main to '+receiver+']')
    compatibility = f'message_id={token}\n' if token else 'request_id=r0123456789ab\n'
    body.with_suffix('.meta').write_text(f'from_id=a000000000001\nto_id={aid}\nfrom_name=main\nto_name={receiver}\nto_pane={pane}\nkind=notice\nqueued_at={epoch}\n'+compatibility)
    return body

def scenario(label, second_socket):
    phase = root/label
    phase.mkdir()
    event_path = phase/'events'
    release = phase/'release'
    os.mkfifo(event_path)
    os.mkfifo(release)
    event_fd = os.open(event_path, os.O_RDWR | os.O_NONBLOCK)
    buffered = bytearray()
    held = True
    logs = []
    first = staged(socket_a, 'one', label+'-holder-message', 1000000000)
    second_receiver = 'one' if second_socket != socket_a else 'two'
    second = staged(second_socket, second_receiver, label+'-contender-message', 1000000001)
    def start(who, sock, receiver, hold):
        runenv = dict(env, TMUX=sockets[sock]+',1,0', TMUX_PANE='%0',
                      PATH=str(tools)+':'+env['PATH'], RETRY_REAL_TMUX=real_tmux,
                      RETRY_BIN=str(bins), RETRY_LABEL=who, RETRY_HOLD='1' if hold else '',
                      RETRY_EVENTS=str(event_path), RETRY_RELEASE=str(release),
                      RETRY_CAPTURE=str(phase/(who+'.capture')), RETRY_PHASE=str(phase),
                      RETRY_PYTHON=sys.executable, RETRY_GATE=str(tools/'retry-gate.py'),
                      RETRY_QUEUE=str(queue), RETRY_SOCKETS=socket_a+' '+socket_b)
        log = open(phase/(who+'.log'), 'w')
        logs.append(log)
        p = subprocess.Popen([str(runner), receiver], env=runenv, stdout=log, stderr=subprocess.STDOUT, start_new_session=True)
        processes.append(p)
        return p
    def event(timeout=30):
        deadline = time.monotonic()+timeout
        while b'\n' not in buffered:
            remaining = deadline-time.monotonic()
            if remaining <= 0 or not select.select([event_fd], [], [], remaining)[0]:
                raise RuntimeError(label+' timed out waiting for an explicit lock/process event')
            buffered.extend(os.read(event_fd, 65536))
        line, _, rest = buffered.partition(b'\n')
        buffered[:] = rest
        fields = line.decode().split('\t')
        print('event '+label+' '+line.decode(), flush=True)
        return fields
    def unlock():
        nonlocal held
        if held:
            with open(release, 'w') as f:
                f.write('release\n')
            held = False
    try:
        holder = start('holder', socket_a, 'one', True)
        while True:
            e = event()
            if e[0:2] == ['holder','acquired']:
                holder_path = e[2]
                break
            if e[1] == 'done':
                raise RuntimeError('holder exited before acquiring retry lock')
        contender = start('contender', second_socket, second_receiver, False)
        while True:
            e = event()
            if e[0:2] == ['contender','attempt']:
                break
            if e[1] == 'done':
                raise RuntimeError('contender exited before attempting retry lock')
        def contender_until(kinds, timeout=30):
            while True:
                e = event(timeout)
                if e[0] == 'contender' and e[1] in kinds:
                    return e
        if second_socket != socket_a:
            # A shared lock would hold the contender out until the deadline.
            try:
                e = contender_until(('acquired', 'done'))
            except RuntimeError:
                e = None
            separate = e is not None and e[1] == 'acquired' and e[2] not in ('', holder_path)
            check('cross socket uses distinct retry locks', separate)
            if not separate:
                check('cross socket contender can finish while holder stays locked', False)
                unlock()
            else:
                e = contender_until(('done',))
                capture = phase/'contender.capture'
                check('cross socket contender can finish while holder stays locked',
                      e[2] == '0' and not second.exists() and capture.exists()
                      and label+'-contender-message' in capture.read_text())
                unlock()
        else:
            # The contender is at the lock while the holder pauses inside it.
            # Judge it before the release, as the flock flags once showed: a
            # blocking retry stays quiet, a busy one gets inside or ends first.
            # Cargo checks the Rust LOCK_NB and wait directly (cmd/ask/pending.rs).
            try:
                early = contender_until(('acquired', 'done'), timeout=1)
            except RuntimeError:
                early = None
            blocking = early is None
            if not blocking and early[1] == 'done':
                # Observe the CLI exit while the holder still owns the lock.
                busy_success = early[2] == '0' and second.exists()
            unlock()
            e = early or contender_until(('acquired', 'done'))
            check('same socket shares its retry lock', blocking and e[1] == 'acquired' and e[2] == holder_path)
            check('same socket competing retry blocks instead of dropping work', blocking)
            if not blocking and early[1] == 'done':
                check('busy retry cannot return success with exact source undelivered', not busy_success)
        rc1 = holder.wait(timeout=30)
        rc2 = contender.wait(timeout=30)
        check(label+' holder completed retry', rc1 == 0 and not first.exists())
        capture = phase/'contender.capture'
        check(label+' contender delivered its exact identity',
              rc2 == 0 and not second.exists() and capture.exists()
              and label+'-contender-message' in capture.read_text())
        check(label+' contender consumed matching metadata', not second.with_suffix('.meta').exists())
    finally:
        if held:
            # Never block cleanup opening a gate if its holder already died.
            if 'holder' in locals() and holder.poll() is None:
                os.killpg(holder.pid, signal.SIGTERM)
        for log in logs:
            log.close()
        os.close(event_fd)
        for path in phase.glob('*.log'):
            print(path.name+': '+path.read_text().strip(), flush=True)

try:
    scenario('cross', socket_b)
    scenario('same', socket_a)
finally:
    for process in processes:
        if process.poll() is None:
            os.killpg(process.pid, signal.SIGTERM)
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                os.killpg(process.pid, signal.SIGKILL)
                process.wait()
print(f'{checks-failed}/{checks} passed', flush=True)
sys.exit(1 if failed else 0)
PY
