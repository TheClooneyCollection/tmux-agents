"""Stub-only integration through the public entry points."""
import fcntl
import json
import os
from pathlib import Path
import pty
import runpy
import select
import signal
import socket
import struct
import subprocess
import sys
import termios
import time
import unittest
from unittest import mock

import tmux_agents_core as core

BIN = Path(core.__file__).parent
CLI = BIN / 'tmux-agents'
RUN = runpy.run_path(str(BIN / 'tmux-agents-run'))
Terminal = RUN['Terminal']
STUB = """
import os, select, signal, sys, tty
tty.setraw(0)
signal.signal(signal.SIGTERM, lambda *_: sys.exit(23))
# A SIGWINCH arriving just before a blocking read can leave its Python
# handler pending until the next keystroke. Queue it alongside input.
events, writer = os.pipe()
os.set_blocking(writer, False)
signal.set_wakeup_fd(writer)
signal.signal(signal.SIGWINCH, lambda *_: None)
print('\\033[?2004h' + os.environ['TMUX_AGENTS_NAME'], os.environ['TMUX_AGENTS_SOCK'], flush=True)
while True:
    ready = select.select([events, 0], [], [])[0]
    if events in ready:
        os.read(events, 4096)
        print(os.get_terminal_size().columns, flush=True)
    if 0 not in ready:
        continue
    data = os.read(0, 4096)
    if not data:
        break
    os.write(1, data)
"""


class Relay(unittest.TestCase):
    def start(self, name, peers='', stub=None):
        master, slave = pty.openpty()
        self.addCleanup(os.close, master)
        self.addCleanup(os.close, slave)
        env = dict(os.environ, TMUX_AGENTS_NAME=name, TMUX_AGENTS_MCP_PEERS=peers,
                   TMUX_ASK_ENTER_DELAY='0.15', TMUX_ASK_IDLE_SECS='0.5')
        child = subprocess.Popen([CLI, 'run', *([stub] if stub else []), sys.executable, '-c', STUB],
                                 stdin=slave, stdout=slave, env=env)
        def stop():
            if child.poll() is None:
                child.terminate()
                child.wait(4)
        self.addCleanup(stop)
        ready = self.until(master, b'\n')
        self.assertIn(name.encode(), ready)
        sock = Path(ready.split()[1].decode())
        self.assertTrue(sock.is_socket())
        self.assertEqual(sock.parent.stat().st_mode & 0o777, 0o700)
        env['TMUX_AGENTS_SOCK'] = str(sock)
        return child, master, slave, sock, env

    def until(self, master, *tokens):
        buf = b''
        while missing := [token for token in tokens if token not in buf]:
            if not select.select([master], [], [], 5)[0]:
                self.fail(f'timeout waiting for {missing!r}, received {buf!r}')
            data = os.read(master, 8192)
            if not data:
                self.fail(f'EOF waiting for {missing!r}, received {buf!r}')
            buf += data
        return buf

    def test_until_reports_missing_resize(self):
        with mock.patch.object(select, 'select', side_effect=[([0], [], []), ([], [], [])]), \
                mock.patch.object(os, 'read', return_value=b'prefix'):
            with self.assertRaisesRegex(AssertionError, "80.*prefix"):
                self.until(0, b'prefix', b'80')

    def test_pane_discovery(self):
        tmux = ['tmux', '-L', f'run-test-{os.getpid()}']
        subprocess.check_call([*tmux, '-f', '/dev/null', 'new-session', '-d', 'cat'])
        self.addCleanup(subprocess.run, [*tmux, 'kill-server'])
        subprocess.check_call([*tmux, 'has-session'])
        path = subprocess.check_output([*tmux, 'display-message', '-p', '#{socket_path}']).decode().strip()
        self.assertTrue(path and not path.endswith('/default'))
        subprocess.check_call([*tmux, 'set', '-g', 'default-shell', '/bin/sh'])
        subprocess.check_call([*tmux, 'set', '-p', '-t', '%0', '@agent', 'host'])
        subprocess.check_call([*tmux, 'set', '-p', '-t', '%0', '@agent_id', 'a000000000001'])
        with mock.patch.dict(os.environ, TMUX=path+',1,0', TMUX_PANE='%0'):
            def starts_discovery():
                if os.environ.get('TMUX_AGENTS_IMPL') == 'rust':
                    # Rust peers traces the wrapper-peers call, in process or not.
                    path = core.state_root() / 'discovery.trace'
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_text('')
                    subprocess.run([BIN / 'tmux-peers', '--from', 'host'], capture_output=True,
                                   check=True, env=dict(os.environ, TMUX_AGENTS_RUST_TRACE=str(path)))
                    return any(line.startswith('core.wrapper-peers\t')
                               for line in path.read_text().splitlines())
                trace = subprocess.run(['/bin/bash', '-x', BIN / 'tmux-peers', '--from', 'host'],
                                       capture_output=True, check=True)
                return b'agents_core wrapper-peers' in trace.stderr

            self.assertFalse(starts_discovery())
            child, _, _, sock, _ = self.start('wrapped', 'host')
            self.assertTrue(starts_discovery())
            for cmd in ([CLI, '--list'], [BIN / 'tmux-peers', '--from', 'host', '--ids']):
                with self.subTest(cmd=cmd):
                    output = subprocess.check_output(cmd)
                    self.assertIn(b'wrapped', output)
                    self.assertIn(sock.stem.encode(), output)

            child.terminate()
            child.wait(4)
            record = core.read_record(core.state_root() / 'registry' / (sock.stem + '.json'))
            self.assertFalse(record['alive'])
            self.assertTrue(record['address'].startswith('unix:'))
            self.assertFalse(starts_discovery())

    def test_direct_peers(self):
        *_, first = self.start('first')
        *_, second = self.start('second', 'first')
        for env, peer in ((first, 'second'), (second, 'first')):
            self.assertIn(peer.encode(), subprocess.check_output([BIN / 'tmux-peers'], env=env))

    def test_connection_hint(self):
        self.start('alone')
        *_, env = self.start('other')
        for cmd in ([CLI, 'status'], [BIN / 'tmux-peek']):
            with self.subTest(cmd=cmd):
                result = subprocess.run([*cmd, 'alone'], env=env, capture_output=True)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(b'TMUX_AGENTS_MCP_PEERS', result.stderr)

    def test_peek_blank_rows(self):
        _, fd, *_ = self.start('blank')
        *_, env = self.start('reader', 'blank')
        data = '\r\nfirst\r\nlast\r\n  \r\n⠀\r\n'.encode()
        os.write(fd, data)
        self.until(fd, data)
        self.assertEqual(subprocess.check_output([BIN / 'tmux-peek', 'blank', '2'], env=env),
                         b'first\nlast\n')

    def test_ordinary_output(self):
        for line in ('* Loading data...', '· Loading data…'):
            with self.subTest(line=line):
                terminal = Terminal()
                terminal.observe(line.encode(), False)
                self.assertFalse(terminal.working('claude'))

    def test_spinner(self):
        for kind, marker in [('claude', '✻ Thinking… (3s · ↓ 28 tokens)'),
                             ('codex', '• Working (3s • esc to interrupt)')]:
            with self.subTest(kind=kind):
                stub = core.state_root() / kind
                stub.parent.mkdir(parents=True, exist_ok=True)
                stub.write_text('#!/bin/sh\nexec "$@"\n')
                stub.chmod(0o700)
                _, fd, _, sock, _ = self.start(kind, stub=stub)
                record = core.state_root() / 'registry' / (sock.stem + '.json')
                for state, line in [('working', marker), ('idle', 'ready')]:
                    data = ('\033[2J\033[H' + line).encode()
                    os.write(fd, data)
                    self.until(fd, data)
                    deadline = time.monotonic() + 2
                    while core.read_record(record)['state'] != state and time.monotonic() < deadline:
                        time.sleep(0.02)
                    self.assertEqual(core.read_record(record)['state'], state)

    def test_relay(self):
        child, fd, slave, sock, _ = self.start('receiver')
        record = core.state_root() / 'registry' / (sock.stem + '.json')
        self.assertEqual(core.read_record(record)['pid'], child.pid)
        self.assertIn(b'receiver', subprocess.check_output([CLI, 'list']))
        self.assertIn(b'receiver', subprocess.check_output([CLI, 'board', '--json']))
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 24, 101, 0, 0))
        child.send_signal(signal.SIGWINCH)
        self.until(fd, b'101')
        _, _, _, _, sender = self.start('sender', 'receiver')
        self.assertIn(b'receiver', subprocess.check_output(
            [BIN / 'tmux-peek', '--from', 'sender', 'receiver', '2'], env=sender))
        self.assertIn(b'receiver', subprocess.check_output([CLI, 'status', 'receiver'], env=sender))
        self.assertIn(b'you: sender', subprocess.check_output([CLI, 'status'], env=sender))
        self.assertNotEqual(subprocess.run([BIN / 'tmux-peek', '--from', 'receiver', 'receiver'],
                                           env=sender, capture_output=True).returncode, 0)
        typed = time.monotonic()
        os.write(fd, b'\x01human')
        self.until(fd, b'\x01human')
        mid = subprocess.check_output([BIN / 'tmux-ask', '--from', 'sender', 'receiver', 'hello'],
                                      env=sender).split()[1].decode()
        box = core.state_root() / 'mailbox' / sock.stem
        self.assertIn(b'hello', (box / 'new' / (mid + '.msg')).read_bytes())
        paste = self.until(fd, b'\033[201~')
        self.assertGreaterEqual(time.monotonic() - typed, 0.5)
        self.assertIn(b'\033[200~[request from sender', paste)
        os.write(fd, b'key')
        self.assertIn(b'\rkey', self.until(fd, b'key'))
        self.assertTrue((box / 'cur' / (mid + '.msg')).exists())
        call = dict(jsonrpc='2.0', id=1, method='tools/call',
                    params=dict(name='send', arguments={'from': 'sender', 'to': 'receiver',
                                                       'kind': 'reply', 'text': 'via MCP'}))
        result = subprocess.check_output([CLI, 'mcp'], input=json.dumps(call).encode(), env=sender)
        self.assertFalse(json.loads(result)['result']['isError'], result)
        self.assertIn(b'via MCP', self.until(fd, b'\r'))
        subprocess.check_call([BIN / 'tmux-ask', '--note', 'receiver', 'note-body'], env=sender)
        self.assertIn(b'note-body', self.until(fd, b'\r'))
        subprocess.check_call([BIN / 'tmux-ask', '--reply', 'receiver', 'reply-body'], env=sender)
        self.assertIn(b'reply-body', self.until(fd, b'\r'))
        child.terminate()
        self.assertEqual(child.wait(5), 23)
        self.assertFalse(sock.exists())
        self.assertFalse(core.read_record(record)['alive'])

    def test_recovery(self):
        child, _, _, sock, _ = self.start('recover')
        child.kill()
        child.wait(5)
        self.assertTrue(sock.exists())
        self.assertNotIn(b'recover', subprocess.check_output([CLI, 'list']))
        self.assertFalse(sock.exists())
        self.assertEqual(self.start('recover')[3], sock)

    def test_no_client(self):
        query = "import os, tty; tty.setraw(0); os.write(1, b'abc\\033[6n'); os.write(1, os.read(0, 16))"
        result = subprocess.check_output([CLI, 'run', sys.executable, '-c', query],
                                         stdin=subprocess.DEVNULL, timeout=5)
        self.assertEqual(result, b'abc\033[6n\033[1;4R')

    def test_restore(self):
        with mock.patch.object(termios, 'tcsetattr') as restore:
            RUN['restore_tty'](['saved'])
            restore.assert_called_once_with(0, termios.TCSADRAIN, ['saved'])

    def test_sync(self):
        t = Terminal()
        snapshots = RUN['Snapshots']()
        with socket.socket() as conn, mock.patch.object(time, 'monotonic', return_value=10):
            snapshots.clients[conn] = (13, b'P')
            t.observe(b'\033[?2026hpart')
            outputs = []
            self.assertEqual(snapshots.prepare([], outputs, t, 10, 'stub'), 11)
            self.assertEqual(outputs, [])
            t.observe(b'ial\033[?2026l')
            snapshots.prepare([], outputs, t, 10, 'stub')
            self.assertEqual(outputs, [conn])
            self.assertEqual(bytes(snapshots.clients[conn][1]), b'partial\n')

    def test_prompt_hint(self):
        snapshots = RUN['Snapshots']()
        with socket.socket() as conn:
            snapshots.clients[conn] = (13, b'S')
            snapshots.prepare([], [], Terminal(), 10, 'claude', waiting_prompt=True)
            self.assertIn(b'Waiting for an empty prompt.', bytes(snapshots.clients[conn][1]))

    def test_startup(self):
        stub = core.state_root() / 'claude'
        stub.parent.mkdir(parents=True, exist_ok=True)
        stub.write_text('#!/bin/sh\nexec "$@"\n')
        stub.chmod(0o700)
        code = r"""
import os, tty
tty.setraw(0)
os.write(1, 'Accessing workspace:\r\nYes, I trust this folder\r\n❯ '.encode())
if os.read(0, 1) != b'!':
    os._exit(31)
os.write(1, '\033[2J\033[H❯ \033[2mghost\r\033[2C'.encode())
data = os.read(0, 4096)
os.write(1, b'\033[2J\033[Hbusy')
while data.count(b'\r') < 2:
    data += os.read(0, 4096)
os.write(1, data)
"""
        env = dict(os.environ, TMUX_AGENTS_NAME='startup', TMUX_ASK_IDLE_SECS='0',
                   TMUX_ASK_ENTER_DELAY='0.15')
        child = subprocess.Popen([CLI, 'run', stub, sys.executable, '-c', code],
                                 stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env)
        self.addCleanup(child.kill)
        self.until(child.stdout.fileno(), '❯ '.encode())
        _, _, _, _, sender = self.start('starter', 'startup')
        subprocess.check_call([BIN / 'tmux-ask', 'startup', 'queued'], env=sender)
        subprocess.check_call([BIN / 'tmux-ask', 'startup', 'second'], env=sender)
        self.assertIn(b'trust', subprocess.check_output([BIN / 'tmux-peek', 'startup'], env=sender))
        output = child.communicate(b'!', timeout=5)[0]
        self.assertIn(b'queued', output)
        self.assertIn(b'second', output)

    def test_grandchild(self):
        read, write = os.pipe()
        self.addCleanup(os.close, write)
        self.addCleanup(os.close, read)
        code = f"""
import os, signal
signal.signal(signal.SIGHUP, signal.SIG_IGN)
if not os.fork():
    os.read({read}, 1)
os._exit(17)
"""
        result = subprocess.run([CLI, 'run', sys.executable, '-c', code], pass_fds=(read,),
                                stdin=subprocess.DEVNULL, timeout=5)
        self.assertEqual(result.returncode, 17)

    def test_query_during_paste(self):
        code = r"""
import os, tty
tty.setraw(0)
os.write(1, b'\033[?2004hREADY\n')
buf = b''
while not buf.endswith(b'\033[201~'):
    buf += os.read(0, 4096)
os.write(1, b'\033[6n')
data = b''
while not data.endswith(b'R'):
    data += os.read(0, 32)
os.write(1, data)
"""
        env = dict(os.environ, TMUX_AGENTS_NAME='query')
        child = subprocess.Popen([CLI, 'run', sys.executable, '-c', code],
                                 stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, env=env)
        self.addCleanup(child.stdout.close)
        self.addCleanup(child.kill)
        self.until(child.stdout.fileno(), b'READY')
        _, _, _, _, sender = self.start('questioner', 'query')
        subprocess.check_call([BIN / 'tmux-ask', 'query', 'body'], env=sender)
        self.assertEqual(child.communicate(timeout=5)[0], b'\033[6n\r\033[2;6R')

    def test_frame_controls(self):
        terminal = Terminal()
        unsafe = 'one\033[201~\r\x03\t行\n\x1f'
        clean = 'one[201~\t行\n'.encode()
        self.assertEqual(terminal.frame(unsafe), clean)
        terminal.paste = True
        self.assertEqual(terminal.frame(unsafe), b'\033[200~' + clean + b'\033[201~')

    def test_foreign_pid(self):
        registry = core.state_root() / 'registry'
        with core.locked(registry / '.lock'):
            agent = core.registrations(registry, {}, 'foreign')
            with mock.patch.object(os, 'kill', side_effect=PermissionError):
                self.assertNotIn(agent, core.registrations(registry, {}))
            new = core.registrations(registry, {}, 'foreign')
            self.assertEqual(agent['agent_id'], new['agent_id'])

    def test_queued_after_wake_failure(self):
        registry = core.state_root() / 'registry'
        with socket.socket(socket.AF_UNIX) as listener, core.locked(registry / '.lock'):
            dest = core.registrations(registry, {}, 'sleeping', listener=listener)
        # Closing the listener leaves the socket path and a live PID.
        self.addCleanup(Path(dest['address'][5:]).unlink, missing_ok=True)
        _, _, _, _, env = self.start('writer', 'sleeping')
        result = subprocess.run([BIN / 'tmux-ask', 'sleeping', 'queued-body'],
                                env=env, capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn('queued', result.stderr)
        mid = result.stdout.split()[1]
        box = core.state_root() / 'mailbox' / dest['agent_id']
        self.assertIn('queued-body', (box / 'new' / (mid + '.msg')).read_text())

    def test_signaled_child(self):
        code = 'import os, signal; os.kill(os.getpid(), signal.SIGKILL)'
        result = subprocess.run([CLI, 'run', sys.executable, '-c', code],
                                stdin=subprocess.DEVNULL, timeout=5)
        self.assertEqual(result.returncode, 128 + signal.SIGKILL)

    def test_unsafe_directory(self):
        base = core.state_root() / 'unsafe'
        directory = base / 'run'
        directory.mkdir(parents=True)
        directory.chmod(0o755)
        with mock.patch.object(core, 'Path', return_value=base):
            with self.assertRaisesRegex(PermissionError, 'unsafe socket directory'):
                core.socket_dir()

    def test_wrong_peer(self):
        path = core.socket_dir() / ('test-' + str(os.getpid()) + '.sock')
        with socket.socket(socket.AF_UNIX) as listener:
            listener.bind(str(path))
            self.addCleanup(path.unlink)
            listener.listen()
            with mock.patch.object(core, 'same_user', return_value=False):
                with self.assertRaisesRegex(PermissionError, 'wrong socket owner'):
                    core.wake('unix:' + str(path))

    def test_queries(self):
        terminal = Terminal()
        self.assertEqual(terminal.observe(b'\033[?200', False), b'')
        self.assertEqual(terminal.observe(b'4h\033[6n\033[c\033[?u', False),
                         b'\033[1;1R\033[?1;2c\033[?0u')
        self.assertTrue(terminal.paste)
        self.assertEqual(terminal.observe(b'\033[?2004l\033[6n', True), b'')
        self.assertEqual(terminal.frame('abc'), b'abc')
        self.assertEqual(terminal.observe(b'\033]10;?\007\033]11;?\007', False).count(b'rgb:'), 2)


if __name__ == '__main__':
    unittest.main()
