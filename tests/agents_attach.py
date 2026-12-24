"""Snapshots and end-to-end attach against the run suite's echo stub."""
import fcntl
import os
import pty
import signal
import socket
import struct
import subprocess
import sys
import termios
import time
import unittest

import agents_run as harness


class Snapshot(unittest.TestCase):
    def test_resume(self):
        for data, tail in [(b'\033[2mabc\033[22m\r\n\xe4', b'\xb8\xad'),
                           (b'12345678', b'9'), (b'x\033[2;', b'3Hy')]:
            source = harness.Terminal(8, 4)
            source.observe(data)
            client = harness.Terminal(8, 4)
            client.observe(source.repaint())
            for t in (source, client):
                t.observe(tail)
            self.assertEqual(client.grid, source.grid)
            self.assertEqual((client.x, client.y), (source.x, source.y))

    def test_sync_and_disconnect(self):
        streams = harness.RUN['Streams']()
        terminal = harness.Terminal()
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
        streams = harness.RUN['Streams']()
        terminal = harness.Terminal()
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
        streams = harness.RUN['Streams']()
        a, b = socket.socketpair()
        with a, b:
            streams.add(a, False)
            streams.prepare([], [], harness.Terminal(), 0, True)
            b.sendall(b'\0\0\0\1x')
            self.assertFalse(streams.service([a], [], None, None))
            streams.add(a, True)
            b.sendall(b'\0\0\0\1z')
            self.assertFalse(streams.service([a], [], None, None))
            streams.prepare([], [], harness.Terminal(), 0, True)
            self.assertEqual(streams.service([a], [], None, None), b'z')
            b.sendall(b'\0\0\0')
            self.assertFalse(streams.service([a], [], None, None))
            b.sendall(b'\1x\0\0\0\1y')
            self.assertEqual(streams.service([a], [], None, None), b'xy')


class Attach(unittest.TestCase):
    start = harness.Relay.start
    until = harness.Relay.until

    def attach(self, cols=None):
        fd, slave = pty.openpty()
        self.addCleanup(os.close, fd)
        self.addCleanup(os.close, slave)
        args = [harness.CLI, 'attach', 'desk']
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
        wrapper = subprocess.Popen([harness.CLI, 'run', sys.executable, '-c', stub],
                                   stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env)
        self.addCleanup(wrapper.communicate, timeout=4)
        self.addCleanup(wrapper.terminate)
        self.until(wrapper.stdout.fileno(), b'ready')
        client = subprocess.Popen([harness.CLI, 'attach', '--input', 'headless'],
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
        subprocess.check_call([harness.BIN / 'tmux-ask', '--from', 'sender', 'desk', 'hello'], env=env)
        self.until(fd, b'\033[201~')
        self.assertGreaterEqual(time.monotonic() - typed, .5)
        os.write(fd, b'key')
        self.assertIn(b'\rkey', self.until(fd, b'key'))
        self.until(local, b'key')
        proc.terminate()
        self.until(local, b'80')


if __name__ == '__main__':
    unittest.main()
