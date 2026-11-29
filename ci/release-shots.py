#!/usr/bin/env python3
"""Screenshot a demo board URL or tmux capture-pane -e -p file with Chrome.

Usage: python3 ci/release-shots.py INPUT OUTPUT.png [WIDTH HEIGHT]
INPUT is a loopback HTTP URL or an ANSI capture. Use demo data on a private
socket, keep inputs/outputs under TMPDIR, and inspect each PNG before upload.
Requires Google Chrome (CHROME_BIN overrides the macOS default).
"""
import html
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
from urllib.parse import urlparse


def terminal_html(text):
    colors = ['#24283b', '#f7768e', '#9ece6a', '#e0af68', '#7aa2f7',
              '#bb9af7', '#7dcfff', '#c0caf5', '#565f89', '#f7768e',
              '#9ece6a', '#e0af68', '#7aa2f7', '#bb9af7', '#7dcfff', '#ffffff']
    def color(index):
        if index < 16:
            return colors[index]
        if index >= 232:
            value = 8 + (index - 232) * 10
            return '#{0:02x}{0:02x}{0:02x}'.format(value)
        index -= 16
        levels = [0, 95, 135, 175, 215, 255]
        return '#%02x%02x%02x' % (levels[index // 36], levels[index // 6 % 6], levels[index % 6])
    result, styles = [], {}
    for part in re.split(r'(\x1b\[[0-9;]*m)', text.rstrip()):
        if not part.startswith('\x1b['):
            result.append('<span style="' + ';'.join(k + ':' + v for k, v in styles.items()) + '">' + html.escape(part) + '</span>')
            continue
        codes = [int(x or 0) for x in part[2:-1].split(';')]
        while codes:
            code = codes.pop(0)
            if code == 0:
                styles.clear()
            elif code in (1, 22):
                styles['font-weight'] = 'bold' if code == 1 else 'normal'
            elif 30 <= code <= 37 or 90 <= code <= 97:
                styles['color'] = color(code - 30 if code < 90 else code - 82)
            elif code == 39:
                styles.pop('color', None)
            elif code in (38, 48) and codes:
                key = 'color' if code == 38 else 'background-color'
                mode = codes.pop(0)
                if mode == 5 and codes:
                    styles[key] = color(codes.pop(0))
                elif mode == 2 and len(codes) >= 3:
                    styles[key] = '#%02x%02x%02x' % tuple(codes[:3])
                    del codes[:3]
    return '<!doctype html><meta charset="utf-8"><style>body{margin:32px;background:#1a1b26;color:#c0caf5}pre{font:17px/1.55 Menlo,monospace;white-space:pre}</style><pre>' + ''.join(result) + '</pre>'


def main():
    source, output = sys.argv[1:3]
    width, height = sys.argv[3:5] or ('1280', '900')
    chrome = os.environ.get('CHROME_BIN', '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome')
    with tempfile.TemporaryDirectory(prefix='release-shot-') as scratch:
        if source.startswith('http'):
            url = urlparse(source)
            if url.scheme != 'http' or url.hostname not in ('127.0.0.1', 'localhost'):
                raise SystemExit('Use a loopback demo board URL')
            target = source
        else:
            page = Path(scratch) / 'terminal.html'
            page.write_text(terminal_html(Path(source).read_text()))
            target = page.as_uri()
        subprocess.run([chrome, '--headless', '--disable-gpu', '--hide-scrollbars',
                        '--no-first-run', '--no-default-browser-check',
                        '--user-data-dir=' + scratch + '/chrome',
                        '--screenshot=' + str(Path(output).resolve()),
                        '--window-size=' + width + ',' + height,
                        '--virtual-time-budget=2500', target], check=True)


if __name__ == '__main__':
    main()
