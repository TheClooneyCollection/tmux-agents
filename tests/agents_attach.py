"""Snapshots and end-to-end attach against an echo stub."""
import fcntl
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

# The relay harness the deleted run suite shared.
BIN = Path(__file__).resolve().parents[1] / 'bin'
CLI = BIN / 'tmux-agents'
RUST = os.environ.get('TMUX_AGENTS_IMPL') == 'rust'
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


class Relay:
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


# The Rust leg runs these cases on the binary's run unit in cargo
# (ta-term inject/tests.rs: repaint_resumes_split_sequences,
# sync_defers_admission_and_disconnect_drops_owner,
# exit_drain_keeps_hidden_cursor, frames_take_admitted_owner_keys_only).
# Only the bash leg loads the Python module, so deleting bin/ drops this class.
@unittest.skipIf(RUST, 'cargo runs the Rust Snapshot cases')
class Snapshot(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        run = runpy.run_path(str(BIN / 'tmux-agents-run'))
        cls.terminal, cls.streams = staticmethod(run['Terminal']), staticmethod(run['Streams'])

    def test_resume(self):
        for data, tail in [(b'\033[2mabc\033[22m\r\n\xe4', b'\xb8\xad'),
                           (b'12345678', b'9'), (b'x\033[2;', b'3Hy')]:
            source = self.terminal(8, 4)
            source.observe(data)
            client = self.terminal(8, 4)
            client.observe(source.repaint())
            for t in (source, client):
                t.observe(tail)
            self.assertEqual(client.grid, source.grid)
            self.assertEqual((client.x, client.y), (source.x, source.y))

    def test_sync_and_disconnect(self):
        streams = self.streams()
        terminal = self.terminal()
        terminal.sync_until = 12
        a, b = socket.socketpair()
        with a, b:
            streams.add(a, True)
            self.assertEqual(streams.prepare([], [], terminal, 11, True), 12)
            streams.broadcast(b'once')
            terminal.observe(b'once')
            streams.prepare([], [], terminal, 12, True)
            streams.broadcast(b'live')
            self.assertEqual(b.recv(4096), terminal.repaint() + b'live')
            b.close()
            streams.service([a], [], None, None)
            self.assertIsNone(streams.owner)
            self.assertFalse(streams.pending)

    def test_exit_drain_and_hidden_cursor(self):
        streams = self.streams()
        terminal = self.terminal()
        terminal.observe(b'\033[?25l')
        a, b = socket.socketpair()
        with a, b:
            streams.add(a, False)
            streams.prepare([], [], terminal, 0, True)
            streams.drain()
            self.assertIn(b'\033[?25l', b.recv(4096))
            self.assertFalse(streams.pending[a])
        terminal.observe(b'\033[?25h')
        self.assertIn(b'\033[?25h', terminal.repaint())

    def test_frames(self):
        streams = self.streams()
        a, b = socket.socketpair()
        with a, b:
            streams.add(a, False)
            streams.prepare([], [], self.terminal(), 0, True)
            b.sendall(b'\0\0\0\1x')
            self.assertFalse(streams.service([a], [], None, None))
            streams.add(a, True)
            b.sendall(b'\0\0\0\1z')
            self.assertFalse(streams.service([a], [], None, None))
            streams.prepare([], [], self.terminal(), 0, True)
            self.assertEqual(streams.service([a], [], None, None), b'z')
            b.sendall(b'\0\0\0')
            self.assertFalse(streams.service([a], [], None, None))
            b.sendall(b'\1x\0\0\0\1y')
            self.assertEqual(streams.service([a], [], None, None), b'xy')


class Attach(unittest.TestCase):
    start = Relay.start
    until = Relay.until

    def attach(self, cols=None):
        fd, slave = pty.openpty()
        self.addCleanup(os.close, fd)
        self.addCleanup(os.close, slave)
        args = [CLI, 'attach', 'desk']
        if cols:
            args.append('--input')
            self.size(slave, cols)
        proc = subprocess.Popen(args, stdin=slave, stdout=slave)
        def stop():
            if proc.poll() is None:
                proc.terminate()
                proc.wait(4)
        self.addCleanup(stop)
        self.assertIn(b'desk', self.until(fd, b'\033[22m'))
        return proc, fd, slave

    def size(self, slave, cols):
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 24, cols, 0, 0))

    def test_headless_query_with_non_tty_owner(self):
        stub = """
import os, tty
tty.setraw(0)
os.write(1, b'ready')
os.read(0, 1)
os.write(1, b'\\033[6n')
os.write(1, b'answer=' + os.read(0, 32))
"""
        env = dict(os.environ, TMUX_AGENTS_NAME='headless')
        wrapper = subprocess.Popen([CLI, 'run', sys.executable, '-c', stub],
                                   stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env)
        self.addCleanup(wrapper.communicate, timeout=4)
        self.addCleanup(wrapper.terminate)
        self.until(wrapper.stdout.fileno(), b'ready')
        client = subprocess.Popen([CLI, 'attach', '--input', 'headless'],
                                  stdin=subprocess.DEVNULL, stdout=subprocess.PIPE)
        self.addCleanup(client.communicate, timeout=4)
        self.addCleanup(client.terminate)
        self.until(client.stdout.fileno(), b'ready')
        os.write(wrapper.stdin.fileno(), b'x')
        self.until(client.stdout.fileno(), b'answer=\033[1;6R')
        self.assertEqual(wrapper.wait(4), 0)
        self.assertEqual(client.wait(4), 0)

    def test_detach_prefix_and_reset(self):
        _, local, outer, _, _ = self.start('desk')
        self.size(outer, 80)
        client, fd, _ = self.attach(90)
        self.until(local, b'90')
        os.write(fd, b'prefix\035ignored')
        reset = self.until(fd, b'\033[?1049l')
        for mode in (1004, 1000, 1002, 1003, 1006, 1):
            self.assertIn(f'\033[?{mode}l'.encode(), reset)
        self.assertIn(b'\033[<u', reset)
        self.assertEqual(client.wait(4), 0)
        # The echo and SIGWINCH report can arrive in either order or together.
        output = self.until(local, b'prefix', b'80')
        self.assertNotIn(b'ignored', output)

    def test_watch(self):
        wrapper, local, _, _, _ = self.start('desk')
        watch, fd, _ = self.attach()
        os.write(fd, b'forbidden')
        os.write(local, b'live')
        self.assertNotIn(b'forbidden', self.until(fd, b'live'))
        self.until(local, b'live')
        os.write(fd, b'\035')
        self.assertEqual(watch.wait(4), 0)
        self.assertIsNone(wrapper.poll())
        second, _, _ = self.attach()
        wrapper.terminate()
        self.assertEqual(wrapper.wait(4), 23)
        self.assertEqual(second.wait(4), 0)

    def test_control(self):
        _, local, outer, _, _ = self.start('desk')
        self.size(outer, 80)
        first, a, slave = self.attach(91)
        self.until(local, b'91')
        second, b, other = self.attach(92)
        self.until(local, b'92')
        self.size(slave, 93)
        first.send_signal(signal.SIGWINCH)
        os.write(a, b'forbidden')
        self.size(other, 94)
        second.send_signal(signal.SIGWINCH)
        self.until(local, b'94')
        os.write(b, b'newest')
        live = self.until(a, b'newest')
        self.assertNotIn(b'93', live)
        self.assertNotIn(b'forbidden', live)
        second.kill()
        second.wait(4)
        self.until(local, b'80')
        os.write(local, b'alive')
        self.until(local, b'alive')
        self.until(a, b'alive')

    def test_input_serialization(self):
        _, local, outer, _, _ = self.start('desk')
        self.size(outer, 80)
        _, _, _, _, env = self.start('sender', 'desk')
        proc, fd, _ = self.attach(99)
        typed = time.monotonic()
        os.write(fd, b'human')
        self.until(fd, b'human')
        subprocess.check_call([BIN / 'tmux-ask', '--from', 'sender', 'desk', 'hello'], env=env)
        self.until(fd, b'\033[201~')
        self.assertGreaterEqual(time.monotonic() - typed, .5)
        os.write(fd, b'key')
        self.assertIn(b'\rkey', self.until(fd, b'key'))
        self.until(local, b'key')
        proc.terminate()
        self.until(local, b'80')


if __name__ == '__main__':
    unittest.main()
