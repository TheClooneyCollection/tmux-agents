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

ANSI = re.compile(r'\x1b\[[0-9;]*m')
RESET = '\x1b[0m'


def fit(line, width):
    """Clip fixture text without counting its SGR colours as terminal cells."""
    cells, output = 0, []
    for part in re.split(r'(\x1b\[[0-9;]*m)', line):
        if ANSI.fullmatch(part):
            output.append(part)
        else:
            remaining = max(0, width - cells)
            output.append(part[:remaining])
            cells += len(part[:remaining])
    return ''.join(output) + RESET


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
    content = fixture.strip('\n').splitlines()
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
