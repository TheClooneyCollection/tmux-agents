#!/usr/bin/env python3
"""Replay the README's fictional chat with a responsive Claude-style footer."""
import os
from pathlib import Path
import re
import shutil
import signal
import sys
import threading
import time
import unicodedata

ANSI = re.compile(r'\x1b\[[0-9;]*m')
RESET = '\x1b[0m'


def cell_width(text):
    return sum(0 if unicodedata.category(char) in ('Mn', 'Me', 'Cf') else
               2 if unicodedata.east_asian_width(char) in ('W', 'F') else 1
               for char in text)


def glyphs(line):
    """Pair each displayed cluster with its SGR state and terminal cell width."""
    result, style = [], ''
    for part in re.split(r'(\x1b\[[0-9;]*m)', line):
        if ANSI.fullmatch(part):
            # Replay the SGR history at a wrap boundary. This also preserves
            # compound resets and truecolour sequences containing zero channels.
            style += part
        else:
            for char in part:
                width = cell_width(char)
                if not width and result:
                    previous, colour, cells = result[-1]
                    result[-1] = (previous + char, colour, cells)
                else:
                    result.append((char, style, width))
    return result


def paint(items):
    output, active = [], None
    for text, style, _ in items:
        if style != active:
            output.append(RESET + style)
            active = style
        output.append(text)
    return ''.join(output) + RESET


def fit(line, width):
    items, used = [], 0
    for item in glyphs(line):
        if used + item[2] > width:
            break
        items.append(item)
        used += item[2]
    return paint(items)


def wrap(line, width):
    """Wrap one unbroken paragraph, hanging continuations below its prefix."""
    remaining = glyphs(line)
    plain = ANSI.sub('', line)
    prefix = re.match(r'^\s*(?:(?:[⏺❯•*-]|[0-9]+[.)]|[└├]─?)\s+)?', plain)[0]
    indent = min(cell_width(prefix), max(0, width - 2))
    rows, first = [], True
    while remaining:
        padding = 0 if first else indent
        available = width - padding
        used, end = 0, 0
        while end < len(remaining) and used + remaining[end][2] <= available:
            used += remaining[end][2]
            end += 1
        if not end:
            # A two-cell glyph cannot fit in a one-cell terminal.
            rows.append(' ' * padding + '�')
            remaining = remaining[1:]
            first = False
            continue
        if end < len(remaining):
            breaks = [i for i in range(end) if remaining[i][0].isspace()
                      and any(not item[0].isspace() for item in remaining[:i])]
            if breaks and not remaining[end][0].isspace():
                end = breaks[-1]
        chunk, remaining = remaining[:end], remaining[end:]
        while chunk and chunk[-1][0].isspace():
            chunk.pop()
        while remaining and remaining[0][0].isspace():
            remaining.pop(0)
        rows.append(' ' * padding + paint(chunk))
        first = False
    return rows or ['']


def transcript(paragraph, width):
    """Inset prose while painting user-message backgrounds edge to edge."""
    if not ANSI.sub('', paragraph).strip():
        return ['']
    margin = min(2, (width - 1) // 2)
    highlighted = ANSI.sub('', paragraph).lstrip().startswith('❯')
    rows = []
    for row in wrap(paragraph, width - 2 * margin):
        items = glyphs(' ' * margin + row)
        used = sum(item[2] for item in items)
        padding = width - used if highlighted else margin
        items.extend((' ', '', 1) for _ in range(padding))
        if highlighted:
            # Apply after each run's SGR history, including resets and hanging
            # indentation, so no foreground transition punches a background gap.
            items = [(text, style + '\x1b[100m', cells) for text, style, cells in items]
        rows.append(paint(items))
    return rows


def frame(fixture, width, height, clock):
    width, height = max(1, width), max(1, height)
    label = ' tmux-agents main agent ─'
    rule = '─' * max(0, width - len(label)) + label[-width:]
    footer = [
        '\x1b[90m' + rule + RESET,
        '❯ ',
        '\x1b[90m' + '─' * width + RESET,
        '  \x1b[32mctx:80k/1M 8%\x1b[0m \x1b[34mtmux-agents\x1b[90m (dev) '
        '\x1b[33m✉ 5 unread\x1b[90m [Opus 5.5] '
        '\x1b[32m[██████\x1b[90m░░░\x1b[32m]1220k \x1b[90m' + clock + RESET,
        '  \x1b[93m▶▶ auto mode on\x1b[90m (shift+tab to cycle)' + RESET,
    ]
    content = [row for paragraph in fixture.strip('\n').splitlines()
               for row in transcript(paragraph, width)]
    room = max(0, height - len(footer))
    content = content[-room:] if room else []
    rows = content + [''] * (room - len(content)) + footer
    return [fit(row, width) for row in rows[-height:]]


def main():
    fixture = Path(sys.argv[1]).read_text()
    redraw = threading.Event()
    signal.signal(signal.SIGWINCH, lambda *_: redraw.set())
    try:
        while True:
            redraw.clear()
            size = shutil.get_terminal_size()
            rows = frame(fixture, size.columns, size.lines, time.strftime('%H:%M'))
            # Explicit row positioning avoids a full-width line wrapping and
            # scrolling the footer off screen on narrow or resized terminals.
            sys.stdout.write('\x1b[?25l\x1b[2J' + ''.join(
                f'\x1b[{index};1H' + row for index, row in enumerate(rows, 1)))
            sys.stdout.flush()
            redraw.wait(60 - time.time() % 60)
    except (KeyboardInterrupt, BrokenPipeError):
        pass
    finally:
        if os.isatty(sys.stdout.fileno()):
            sys.stdout.write('\x1b[0m\x1b[?25h')


if __name__ == '__main__':
    main()
