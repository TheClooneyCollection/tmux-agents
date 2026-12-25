"""Incremental VT subset for direct agents. x == width denotes pending wrap."""
from __future__ import annotations
import codecs
from typing import Optional
from collections import deque
import re
import time
import unicodedata

SPACE = (' ', False)
PAD = ('', False)


class Row(list[tuple[str, bool]]):
    wrapped = False

    def clear_at(self, x: int) -> None:
        if 0 <= x < len(self):
            if self[x] == PAD and x:
                self[x-1] = SPACE
            if x+1 < len(self) and self[x+1] == PAD:
                self[x+1] = SPACE
            self[x] = SPACE

    def erase(self, start: int, end: int) -> None:
        if end > start:
            self.clear_at(start)
            self.clear_at(end-1)
            self[start:end] = [SPACE] * (end-start)
            if end == len(self):
                self.wrapped = False

    def text(self) -> str:
        return ''.join(c for c, _ in self)


def width(c: str) -> int:
    if unicodedata.combining(c) or unicodedata.category(c) in ('Mn', 'Me', 'Cf'):
        return 0
    return 2 if unicodedata.east_asian_width(c) in 'WF' else 1


class Terminal:
    main_cursor: tuple[int, int, bool, bool]

    def __init__(self, cols: int = 80, rows: int = 24) -> None:
        self.decoder = codecs.getincrementaldecoder('utf8')('replace')
        self.state = self.buf = ''
        self.cols, self.rows = cols, rows
        self.history: deque[Row] = deque(maxlen=500)
        self.grid = [self.blank() for _ in range(rows)]
        self.main: Optional[list[Row]] = None
        self.x = self.y = self.top = 0
        self.bottom = rows-1
        self.saved = (0, 0, False, False)
        self.dim = self.origin = self.paste = False
        self.cursor_visible = True
        self.wrap = True
        self.sync_until: float = 0

    def blank(self) -> Row:
        return Row([SPACE] * self.cols)

    def resize(self, cols: int, rows: int) -> None:
        if not cols or not rows or (cols, rows) == (self.cols, self.rows):
            return
        self.cols, self.rows = cols, rows
        for grid in [self.grid] + ([self.main] if self.main is not None else []):
            # Discard space below the cursor first, then scroll just enough
            # to keep its row visible. Only the primary screen owns history.
            y = self.y if grid is self.grid else self.main_cursor[1]
            shift = max(0, y + 1 - rows)
            if grid is self.main or self.main is None:
                self.history.extend(grid[:shift])
            if grid is self.grid:
                self.y -= shift
            else:
                x, _, dim, origin = self.main_cursor
                self.main_cursor = x, y-shift, dim, origin
            del grid[:shift]
            del grid[rows:]
            grid.extend(self.blank() for _ in range(rows-len(grid)))
            for line in grid:
                if len(line) > cols and line[cols] == PAD:
                    line.clear_at(cols)
                del line[cols:]
                line.extend([SPACE] * (cols-len(line)))
        self.top, self.bottom = 0, rows-1
        self.move(self.x, self.y)

    def move(self, x: int, y: int) -> None:
        self.x = max(0, min(self.cols-1, x))
        lo, hi = (self.top, self.bottom) if self.origin else (0, self.rows-1)
        self.y = max(lo, min(hi, y))

    def scroll(self, start: int, n: int, down: bool = False, *, history: bool = False) -> None:
        for _ in range(min(n, self.bottom-start+1)):
            if down:
                self.grid.pop(self.bottom)
                self.grid.insert(start, self.blank())
            else:
                old = self.grid.pop(start)
                if history and not start and self.main is None:
                    self.history.append(old)
                self.grid.insert(self.bottom, self.blank())

    def index(self, reverse: bool = False) -> None:
        if self.y == (self.top if reverse else self.bottom):
            self.scroll(self.top, 1, reverse, history=True)
        else:
            self.y = min(self.rows-1, max(0, self.y + (-1 if reverse else 1)))

    def put(self, c: str) -> None:
        size = width(c)
        if not size:
            line = self.grid[self.y]
            x = self.x-1
            if x >= 0 and line[x] == PAD:
                x -= 1
            if x >= 0 and len(line[x][0]) < 32:
                line[x] = (line[x][0]+c, line[x][1])
            return
        if size > self.cols:
            return
        if self.x + size > self.cols:
            if not self.wrap:
                return
            self.grid[self.y].wrapped = True
            self.x = 0
            self.index()
        line = self.grid[self.y]
        line.clear_at(self.x)
        if size == 2:
            line.clear_at(self.x+1)
            line[self.x+1] = PAD
        line[self.x] = (c, self.dim)
        self.x += size
        if not self.wrap:
            self.x = min(self.x, self.cols-1)

    def save(self) -> None:
        self.saved = self.x, self.y, self.dim, self.origin

    def restore(self) -> None:
        x, y, self.dim, self.origin = self.saved
        self.move(x, y)

    def mode(self, code: int, on: bool) -> None:
        if code == 6:
            self.origin = on
            self.move(0, 0)
        elif code == 7:
            self.wrap = on
        elif code == 25:
            self.cursor_visible = on
        elif code == 2004:
            self.paste = on
        elif code == 2026:
            if not on:
                self.sync_until = 0
            elif time.monotonic() >= self.sync_until:
                self.sync_until = time.monotonic()+1
        elif code == 1048:
            self.save() if on else self.restore()
        elif code in (47, 1047, 1049):
            if on and self.main is None:
                self.main = self.grid
                self.main_cursor = self.x, self.y, self.dim, self.origin
                self.grid = [self.blank() for _ in range(self.rows)]
            elif not on and self.main is not None:
                self.grid, self.main = self.main, None
                if code == 1049:
                    x, y, self.dim, self.origin = self.main_cursor
                    self.move(x, y)

    def sgr(self, raw: str) -> None:
        parts = iter(raw.split(';'))
        for part in parts:
            code = int(part.partition(':')[0] or 0)
            if code in (38, 48, 58) and ':' not in part:
                mode = next(parts, '')
                if mode not in ('2', '5'):
                    return
                for _ in range(3 if mode == '2' else 1):
                    next(parts, None)
            elif code in (0, 2, 22):
                self.dim = code == 2

    def csi(self, raw: str, op: str) -> Optional[str]:
        if (raw, op) == ('6', 'n'):
            return f'\033[{self.y+1};{min(self.cols, self.x+1)}R'
        if op == 'c' and raw in ('', '0'):
            return '\033[?1;2c'
        if raw == '?' and op == 'u':
            return '\033[?0u'
        if op == 'm' and re.fullmatch('[0-9;:]*', raw):
            self.sgr(raw)
            return None
        if op in 'hl' and re.fullmatch(r'\?[0-9;]+', raw):
            for code in raw[1:].split(';'):
                self.mode(int(code or 0), op == 'h')
            return None
        if not re.fullmatch('[0-9;]*', raw):
            return None
        args = [int(s or 0) for s in raw.split(';')] + [0]
        k, n = args[0], args[0] or 1
        base = self.top if self.origin else 0
        x, y = min(self.x, self.cols-1), self.y
        line = self.grid[y]
        if op in 'Hf':
            self.move((args[1] or 1)-1, base+n-1)
        elif op in 'G`':
            self.move(n-1, y)
        elif op == 'd':
            self.move(x, base+n-1)
        elif op in 'ABEFe':
            up = op in 'AF'
            dest = max(self.top if y >= self.top else 0, y-n) if up else min(
                self.bottom if y <= self.bottom else self.rows-1, y+n)
            self.move(0 if op in 'EF' else x, dest)
        elif op in 'CDa':
            self.move(self.x + (-n if op == 'D' else n), y)
        elif op == 'r':
            bottom = args[1] or self.rows
            if n < bottom <= self.rows:
                self.top, self.bottom = n-1, bottom-1
                self.move(0, 0)
        elif op in 'ST':
            self.scroll(self.top, n, op == 'T', history=True)
        elif op in 'LM' and self.top <= y <= self.bottom:
            self.scroll(y, n, op == 'L')
        elif op in 'JK' and k <= 2:
            line.erase(x if not k else 0, x+1 if k == 1 else self.cols)
            if op == 'J':
                for i in range(0 if k else y+1, y if k == 1 else self.rows):
                    self.grid[i] = self.blank()
        elif op == 'J' and k == 3:
            self.history.clear()
        elif op == 'X':
            line.erase(x, min(x+n, self.cols))
        elif op in '@P':
            n = min(n, self.cols-x)
            start = self.cols-n if op == '@' else x
            line.erase(start, start+n)
            del line[start:start+n]
            if op == '@' and x < len(line) and line[x] == PAD:
                line.clear_at(x)
            pos = x if op == '@' else len(line)
            line[pos:pos] = [SPACE]*n
        elif op == 's':
            self.save()
        elif op == 'u':
            self.restore()

        return None

    def step(self, c: str) -> Optional[str]:
        state = self.state
        if c in '\030\032':
            self.state = ''
        elif state in ('string', 'end'):
            if (state == 'end' and c == '\\') or (self.buf.startswith(']') and c == '\007'):
                self.state = ''
                if self.buf in (']10;?', ']11;?'):
                    rgb = 'ffff/ffff/ffff' if self.buf == ']10;?' else '0000/0000/0000'
                    return '\033'+self.buf[:-1]+'rgb:'+rgb+('\007' if c == '\007' else '\033\\')
            else:
                self.state = 'end' if c == '\033' else 'string'
                if c != '\033' and len(self.buf) < 8:
                    self.buf += c
        elif c == '\033':
            self.state = 'esc'
        elif c < ' ' or c == '\177':
            if c in '\n\v\f':
                self.index()
            elif c == '\r':
                self.x = 0
            elif c == '\b':
                self.x = max(0, self.x-1)
            elif c == '\t':
                self.x = min(self.cols-1, (self.x//8+1)*8)
        elif state == 'esc':
            self.state = ''
            if c == '[':
                self.state, self.buf = 'csi', ''
            elif c in ']P_X^':
                self.state, self.buf = 'string', c
            elif c < '0':
                self.state = 'intermediate'
            elif c in 'DEM':
                if c == 'E':
                    self.x = 0
                self.index(c == 'M')
            elif c == '7':
                self.save()
            elif c == '8':
                self.restore()
        elif state == 'intermediate':
            if c >= '0':
                self.state = ''
        elif state == 'csi':
            if '@' <= c <= '~':
                self.state = ''
                return self.csi(self.buf, c)
            self.buf = self.buf+c if len(self.buf) < 256 else '!'
        elif ord(c) >= 160 or ord(c) < 128:
            self.put(c)

        return None

    def observe(self, data: bytes, interactive: bool = False) -> bytes:
        answers = []
        for c in self.decoder.decode(data):
            answer = self.step(c)
            if answer and not interactive:
                answers.append(answer)
        return ''.join(answers).encode()

    def screen(self, history: bool = False, join: bool = False) -> str:
        lines = list(self.history) if history and self.main is None else []
        return ''.join(row.text() if join and row.wrapped else row.text().rstrip(' ')+'\n'
                       for row in lines+self.grid).rstrip('\n')

    def prompt(self, glyph: str, expected: str = '') -> bool:
        line = self.grid[self.y]
        match = re.match('[ \u00a0]*'+re.escape(glyph)+'[ \u00a0]', line.text())
        if not match:
            return False
        start = match.end()
        end = start + sum(map(width, expected))
        typed = line[start:end]
        return (self.x == end and ''.join(c for c, _ in typed) == expected
                and not any(dim for _, dim in typed)
                and all(dim or c in ('', ' ', '\u00a0') for c, dim in line[end:]))

    def trust_dialog(self, kind: str) -> bool:
        if kind == 'claude':
            text = self.screen()
            return 'Accessing workspace:' in text and 'Yes, I trust this folder' in text
        # Codex can quote a whole dialog above a ready prompt.
        if kind == 'codex' and not self.prompt('›'):
            text = self.screen(join=True)
            return all(item in text for item in (
                'Folder access', 'Trust this folder?', '1. Trust and continue',
                '2. Back to Agent Command Center'))
        return False

    def working(self, kind: str) -> bool:
        text = self.screen(join=True)
        if kind == 'claude':
            return bool(re.search(
                r'(?im)^[ \t]*[·✢✳✶✻✽*][ \t]+[^\n]+(?:…|\.\.\.)[ \t]+'
                r'\((?:\d+[hms]\b|esc to interrupt\b)[^\n]*\)[ \t]*$', text))
        return kind == 'codex' and bool(re.search(r'(?im)^\s*[•●]\s+.*esc to interrupt', text))

    def ready(self, kind: str) -> bool:
        glyph = {'claude': '❯', 'codex': '›'}.get(kind)
        return not glyph or (not self.trust_dialog(kind) and self.prompt(glyph))

    def frame(self, text: str) -> bytes:
        body = re.sub(rb'[\x00-\x08\x0b-\x1f]', b'', text.encode())
        return b'\033[200~' + body + b'\033[201~' if self.paste else body

    def repaint(self) -> bytes:
        """Paint visible cells and resume the live stream at this byte boundary."""
        parts = ['\033[0m\033[?6l\033[r\033[?7h\033[2J']
        parts.append('\033[?25h' if self.cursor_visible else '\033[?25l')
        dim = False
        for y, row in enumerate(self.grid):
            parts.append(f'\033[{y+1};1H')
            end = len(row)
            while end and row[end-1] == SPACE:
                end -= 1
            for c, faint in row[:end]:
                if not c:
                    continue
                if faint != dim:
                    parts.append('\033[2m' if faint else '\033[22m')
                    dim = faint
                parts.append(c)
        parts.append(f'\033[{self.top+1};{self.bottom+1}r')
        if self.origin:
            parts.append('\033[?6h')
        if not self.wrap:
            parts.append('\033[?7l')
        parts.append('\033[?2004h' if self.paste else '\033[?2004l')
        y = self.y - (self.top if self.origin else 0)
        x = min(self.x, self.cols-1)
        if self.x == self.cols and self.grid[self.y][x] == PAD and x:
            x -= 1
        parts.append(f'\033[{y+1};{x+1}H')
        if self.x == self.cols:
            c, faint = self.grid[self.y][x]
            parts.extend(('\033[2m' if faint else '\033[22m', c))
        parts.append('\033[2m' if self.dim else '\033[22m')
        # Resume split characters and control sequences. Ignore the remainder
        # of a partial control string without replaying its payload.
        parts.append({'esc': '\033', 'csi': '\033[' + self.buf,
                      'intermediate': '\033(', 'string': '\033]0;',
                      'end': '\033]0;\033'}.get(self.state, ''))
        return ''.join(parts).encode() + self.decoder.getstate()[0]
