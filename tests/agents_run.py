"""Stub-only integration through the public entry points."""
import fcntl
import json
import os
from pathlib import Path
import pty
import runpy
import select
import signal
import struct
import subprocess
import sys
import termios
import unittest

import tmux_agents_core as core

BIN = Path(core.__file__).parent
CLI = BIN / 'tmux-agents'
Terminal = runpy.run_path(str(BIN / 'tmux-agents-run'))['Terminal']
STUB = """
import os, signal, sys, tty
tty.setraw(0)
signal.signal(signal.SIGTERM, lambda *_: sys.exit(23))
signal.signal(signal.SIGWINCH, lambda *_: print(os.get_terminal_size().columns, flush=True))
print('\\033[?2004h' + os.environ['TMUX_AGENTS_NAME'], os.environ['TMUX_AGENTS_SOCK'], flush=True)
while True:
    data = os.read(0, 4096)
    if not data:
        break
    os.write(1, data)
"""


class Relay(unittest.TestCase):
    def start(self, name, peers=''):
        master, slave = pty.openpty()
        self.addCleanup(os.close, master)
        self.addCleanup(os.close, slave)
        env = dict(os.environ, TMUX_AGENTS_NAME=name, TMUX_AGENTS_MCP_PEERS=peers,
                   TMUX_ASK_ENTER_DELAY='0.15', TMUX_ASK_IDLE_SECS='0.5')
        child = subprocess.Popen([CLI, 'run', sys.executable, '-c', STUB],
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

    def until(self, master, token):
        buf = b''
        while token not in buf:
            self.assertTrue(select.select([master], [], [], 5)[0], buf)
            data = os.read(master, 8192)
            self.assertTrue(data, buf)
            buf += data
        return buf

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
        os.write(fd, b'\x01human')
        self.until(fd, b'\x01human')
        mid = subprocess.check_output([BIN / 'tmux-ask', '--from', 'sender', 'receiver', 'hello'],
                                      env=sender).split()[1].decode()
        box = core.state_root() / 'mailbox' / sock.stem
        self.assertIn(b'hello', (box / 'new' / (mid + '.msg')).read_bytes())
        paste = self.until(fd, b'\033[201~')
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
        query = "import os, tty; tty.setraw(0); os.write(1, b'\\033[6n'); os.write(1, os.read(0, 16))"
        result = subprocess.check_output([CLI, 'run', sys.executable, '-c', query],
                                         stdin=subprocess.DEVNULL, timeout=5)
        self.assertEqual(result, b'\033[6n\033[1;1R')

    def test_queries(self):
        terminal = Terminal()
        self.assertEqual(terminal.observe(b'\033[?200', False), b'')
        self.assertEqual(terminal.observe(b'4h\033[6n\033[c\033[?u', False),
                         b'\033[1;1R\033[?1;2c\033[?0u')
        self.assertTrue(terminal.paste)
        self.assertEqual(terminal.observe(b'\033[?2004l\033[6n', True), b'')
        self.assertEqual(terminal.frame('abc'), b'abc')
        self.assertEqual(terminal.observe(b'\033]10;?\007\033]11;?\007', False).count(b'rgb:'), 2)


unittest.main()
