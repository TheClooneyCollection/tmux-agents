"""Use a terminal query as an output barrier before signalling wait-for."""
import json
import os
import time
import re
import subprocess
import sys
import tty
import unittest
from unittest import mock

if sys.argv[1] == 'stub':
    tty.setraw(0)
    os.write(1, bytes.fromhex(sys.argv[3]) + b'\033[6n')
    while not os.read(0, 32).endswith(b'R'):
        pass
    subprocess.check_call(['tmux', '-L', sys.argv[2], 'wait-for', '-S', 'painted'])
    os.read(0, 1)
    sys.exit()

class HistoryRow(str):
    def text(self):
        return str(self)


class Replay:
    def __init__(self, cols=80, rows=24):
        self.args = [os.environ['TMUX_AGENTS_RS'], 'term-replay', str(cols), str(rows)]

    def query(self, *args):
        return json.loads(subprocess.check_output([*self.args, *args]))

    def update(self, *args):
        self.args.extend(args)
        self.x, self.y, self.sync_until, grid, history, answer = self.query()
        self.grid = [list(map(tuple, row)) for row in grid]
        self.history = list(map(HistoryRow, history))
        return answer.encode()

    def resize(self, cols, rows):
        self.update('resize', str(cols), str(rows))

    def observe(self, data):
        return self.update('observe', str(time.monotonic()), data.hex())

    def screen(self, history=False, join=False):
        return self.query('screen', str(int(history)), str(int(join)))

    def prompt(self, glyph, expected=''):
        return self.query('prompt', glyph, expected)

    def ready(self, kind):
        return self.query('ready', kind)

    def trust_dialog(self, kind):
        return self.query('trust', kind)


if os.environ.get('TMUX_AGENTS_IMPL') == 'rust':
    Terminal: "type[Replay] | type[PythonTerminal]" = Replay
else:
    from tmux_terminal import Terminal as PythonTerminal
    Terminal = PythonTerminal

SOCKET = sys.argv.pop()
CASES = [
    '❯ \033[2mghost\033[22m\r\033[2C',
    ' › \033[38;2;2;0;2mtyped',
    'Accessing workspace:\r\nYes, I trust this folder\r\n❯ ',
    '01\r\n02\r\n03\r\n04\r\n05\r\n06\r\n07',
    'a\033[2;5r\033[?6h\033[4;1Hb\033D\033[H\033Mc\033[?6l',
    'first\r\nsecond\r\nthird\033[2;1H\033[Lx\033[M\033[S\033[T',
    'ab\033[s\033[3;4Hxy\033[uz',
    'ab\033[?47hxx\033[?47lz',
    'ab\033[?1047hxx\033[?1047lz',
    '12345678901234567890\bX',
    '12345678901234567890\033[DX',
    'normal\033[?1049hALT\033[1;1H!\033[?1049l.',
    'normal\033[?1049hALT',
    'abc\0337\033[4;7HZ\0338d\033[Ew\033[F\tq\br',
    'abcdefghijklmnopqrstu\033[1G!\033[2d\033[2Gz',
    '1234567890123456789中e\u0301',
    '123456789012345678中',
    'a中b\033[2GX', 'a中b\033[3GX',
    'abcde\033[2G\033[2@X\033[P\033[X',
    'abc\033Edef\033[2G\033[K\033[1Jx',
    'a\033]2;ignored\007b\033Pignored\033\\c\033[?25l',
    '\033[?7l1234567890123456789012',
    '\033[2mA\033[38:2::10:20:30mB\033[0mC',
]


def tmux(*args):
    return subprocess.check_output(['tmux', '-L', SOCKET, *args], timeout=5).decode()


def capture():
    text = tmux('capture-pane', '-pet', 'oracle')
    dim = False
    result = []
    for line in text.split('\n')[:-1]:
        row = []
        for token in re.findall(r'\033\[[0-9;:]*m|.', line):
            if token.startswith('\033'):
                codes = iter(token[2:-1].split(';'))
                for code in codes:
                    if code in ('38', '48', '58'):
                        for _ in range(3 if next(codes) == '2' else 1):
                            next(codes)
                        continue
                    if code in ('', '0', '22', '2'):
                        dim = code == '2'
            else:
                row.append((token, dim))
        result.append(row)
    return result


class Screen(unittest.TestCase):
    def test_oracle(self):
        for case in CASES:
            with self.subTest(stream=case):
                data = case.encode()
                tmux('new-session', '-d', '-x', '20', '-y', '6', '-s', 'oracle',
                     sys.executable, os.path.abspath(__file__), 'stub', SOCKET, data.hex())
                try:
                    tmux('wait-for', 'painted')
                    cursor = tmux('display', '-pt', 'oracle', '#{cursor_x},#{cursor_y}').strip()
                    expected = capture()
                finally:
                    tmux('kill-session', '-t', 'oracle')
                for split in range(len(data)+1):
                    t = Terminal(20, 6)
                    t.observe(data[:split])
                    t.observe(data[split:])
                    rows = []
                    for row in t.grid:
                        cells = [(ch, dim) for c, dim in row for ch in c]
                        while cells and cells[-1] == (' ', False):
                            cells.pop()
                        rows.append(cells)
                    self.assertEqual(rows, expected, split)
                    self.assertEqual(f'{t.x},{t.y}', cursor, split)

    def test_prompt(self):
        t = Terminal()
        t.observe(CASES[0].encode())
        self.assertTrue(t.ready('claude'))
        t.observe(b'\033[22mtyped\r\033[2C')
        self.assertFalse(t.ready('claude'))
        t.observe(b'\033[5C')
        self.assertTrue(t.prompt('❯', 'typed'))
        t = Terminal()
        t.observe(CASES[2].encode())
        self.assertFalse(t.ready('claude'))
        t.observe('\r\n\u00a0›\u00a0\033[2mexample\r\033[3C'.encode())
        self.assertTrue(t.ready('codex'))

    def test_codex_trust(self):
        t = Terminal(20, 8)
        t.observe(b'Folder access\r\nTrust this folder?\r\n1. Trust and continue\r\n'
                  b'2. Back to Agent Command Center')
        self.assertTrue(t.trust_dialog('codex'))
        self.assertFalse(t.ready('codex'))
        t.observe('\r\n› '.encode())
        self.assertFalse(t.trust_dialog('codex'))
        self.assertTrue(t.ready('codex'))

    def test_history(self):
        t = Terminal(4, 2)
        t.observe(b'abcdef\r\ng')
        self.assertEqual(t.screen(True, True), 'abcdef\ng')
        t.observe(b'x\r\n'*510)
        self.assertEqual(len(t.history), 500)
        t.resize(7, 3)
        t.observe(b'\033[2J\033[Hredrawn')
        self.assertEqual(t.screen(), 'redrawn')

    def test_delete_vs_scroll(self):
        t = Terminal(8, 3)
        t.observe(b'gone\r\nkept\r\nlast\033[H\033[M')
        self.assertEqual(t.screen(True), 'kept\nlast')
        t.observe(b'\033[S')
        self.assertEqual(t.history[0].text().strip(), 'kept')

    def test_shrink(self):
        t = Terminal(8, 4)
        t.observe(b'one\r\ntwo\r\nthree\r\nfour')
        t.resize(8, 2)
        self.assertEqual((t.y, t.screen()), (1, 'three\nfour'))
        self.assertEqual(t.screen(True), 'one\ntwo\nthree\nfour')
        t.observe(b'\033[?1049h\033[Halt\r\nnext')
        t.resize(8, 1)
        self.assertEqual(t.screen(True), 'next')
        t.observe(b'\033[?1049l')
        self.assertEqual(t.screen(), 'four')
        self.assertEqual(t.screen(True), 'one\ntwo\nthree\nfour')

    def test_sync_rearm(self):
        t = Terminal()
        with mock.patch('time.monotonic', return_value=10) as clock:
            t.observe(b'\033[?2026h')
            clock.return_value = 10.5
            t.observe(b'\033[?2026h')
            self.assertEqual(t.sync_until, 11)
            clock.return_value = 12
            t.observe(b'\033[?2026h')
            self.assertEqual(t.sync_until, 13)

    def test_save_mode(self):
        # tmux 3.5a ignores standalone DEC 1048. Check VT semantics directly.
        t = Terminal()
        t.observe(b'ab\033[?1048h\033[3;4Hxy\033[?1048lz')
        self.assertEqual(t.screen(), 'abz\n\n   xy')

    def test_discard(self):
        t = Terminal()
        for intro in b'PX^_':
            self.assertEqual(t.observe(b'\033'+bytes([intro])+b'\033[6n\033\\'), b'')
        t.observe(b'\033[>2m\033[2 q\033[?2J\033[58;5;2mX')
        self.assertEqual(t.grid[0][0], ('X', False))


unittest.main()
