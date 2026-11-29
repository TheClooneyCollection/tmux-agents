#!/usr/bin/env python3
"""Screenshot a demo board URL or tmux capture-pane -e -p file with Chrome.

Usage: python3 ci/release-shots.py INPUT OUTPUT.png [WIDTH HEIGHT]
INPUT is a loopback HTTP URL or an ANSI capture. Use demo data on a private
socket, keep inputs/outputs under TMPDIR, and inspect each PNG before upload.
Captures trim to content by default; WIDTH HEIGHT set the layout viewport.
Requires Google Chrome (CHROME_BIN overrides the macOS default).
"""
import base64
import html
import json
import os
from pathlib import Path
import re
import select
import subprocess
import sys
import tempfile
import time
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
    # ANSI resets on otherwise blank rows must not keep terminal padding alive.
    lines = text.splitlines()
    while lines and not re.sub(r'\x1b\[[0-9;]*m', '', lines[-1]).strip():
        lines.pop()
    text = '\n'.join(lines)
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
    return '<!doctype html><meta charset="utf-8"><style>body{margin:16px;background:#1a1b26;color:#c0caf5}pre{display:inline-block;margin:0;font:17px/1.55 Menlo,monospace;white-space:pre}</style><pre>' + ''.join(result) + '</pre>'


class Chrome:
    """Small stdlib-only DevTools client over Chrome's private pipe."""

    def __init__(self, scratch):
        chrome = os.environ.get('CHROME_BIN', '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome')
        read, self.write = os.pipe()
        self.read, write = os.pipe()
        self.process = subprocess.Popen(
            ['/bin/sh', '-c', f'exec "$@" 3<&{read} 4>&{write}', 'chrome',
             chrome, '--headless', '--disable-gpu', '--hide-scrollbars',
             '--no-first-run', '--no-default-browser-check',
             '--remote-debugging-pipe', '--user-data-dir=' + str(scratch) + '/chrome'],
            pass_fds=(read, write), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        os.close(read)
        os.close(write)
        self.serial, self.buffer = 0, b''
        self.session = None
        target = self.call('Target.createTarget', {'url': 'about:blank'})['targetId']
        self.session = self.call('Target.attachToTarget', {'targetId': target, 'flatten': True})['sessionId']

    def call(self, method, params=None):
        self.serial += 1
        message = {'id': self.serial, 'method': method, 'params': params or {}}
        if self.session:
            message['sessionId'] = self.session
        os.write(self.write, json.dumps(message).encode() + b'\0')
        deadline = time.monotonic() + 30
        while True:
            while b'\0' not in self.buffer:
                remaining = deadline - time.monotonic()
                if remaining <= 0 or not select.select([self.read], [], [], remaining)[0]:
                    raise TimeoutError(method)
                chunk = os.read(self.read, 65536)
                if not chunk:
                    raise RuntimeError('Chrome closed its DevTools pipe')
                self.buffer += chunk
            raw, self.buffer = self.buffer.split(b'\0', 1)
            reply = json.loads(raw)
            if reply.get('id') == self.serial:
                if 'error' in reply:
                    raise RuntimeError(reply['error'])
                return reply.get('result', {})

    def evaluate(self, expression):
        result = self.call('Runtime.evaluate', {
            'expression': expression, 'returnByValue': True, 'awaitPromise': True})
        if 'exceptionDetails' in result:
            raise RuntimeError(result['exceptionDetails'])
        return result['result'].get('value')

    def open(self, target, width, height):
        self.call('Emulation.setDeviceMetricsOverride', {
            'width': width, 'height': height, 'deviceScaleFactor': 1, 'mobile': False})
        result = self.call('Page.navigate', {'url': target})
        if result.get('errorText'):
            raise RuntimeError(result['errorText'])
        self.evaluate("""new Promise(resolve => {
          const ready = () => document.readyState === 'complete'
            ? document.fonts.ready.then(resolve) : setTimeout(ready, 20);
          ready();
        })""")

    def capture(self, output, selector, viewport=False):
        # The web board fetches its first snapshot asynchronously.
        if selector == 'body':
            self.evaluate("""new Promise((resolve, reject) => {
              const deadline = Date.now() + 10000;
              const ready = () => {
                const board = document.querySelector('#board');
                if (!board || board.children.length) return resolve();
                if (Date.now() > deadline) return reject('Board did not load');
                setTimeout(ready, 20);
              }; ready();
            })""")
        clip = self.evaluate("""(() => {
          const selector = %s, pad = selector === 'body' ? 0 : 16;
          const r = document.querySelector(selector).getBoundingClientRect();
          const x = Math.max(0, Math.floor(r.x + scrollX) - pad);
          const y = Math.max(0, Math.floor(r.y + scrollY) - pad);
          return {x, y, width: Math.ceil(r.right + scrollX) + pad - x,
            height: Math.ceil(r.bottom + scrollY) + pad - y, scale: 1};
        })()""" % json.dumps(selector))
        if viewport:
            clip = self.evaluate('({x:0,y:0,width:innerWidth,height:innerHeight,scale:1})')
        data = self.call('Page.captureScreenshot', {
            'format': 'png', 'captureBeyondViewport': True, 'clip': clip})['data']
        Path(output).write_bytes(base64.b64decode(data))
        return clip

    def close(self):
        self.session = None
        self.call('Browser.close')
        self.process.wait(timeout=10)
        os.close(self.read)
        os.close(self.write)


def main():
    source, output = sys.argv[1:3]
    width, height = map(int, sys.argv[3:5] or ('1280', '900'))
    with tempfile.TemporaryDirectory(prefix='release-shot-') as scratch:
        if source.startswith('http'):
            url = urlparse(source)
            if url.scheme != 'http' or url.hostname not in ('127.0.0.1', 'localhost'):
                raise SystemExit('Use a loopback demo board URL')
            target, selector = source, 'body'
        else:
            page = Path(scratch) / 'terminal.html'
            page.write_text(terminal_html(Path(source).read_text()))
            target, selector = page.as_uri(), 'pre'
        browser = Chrome(scratch)
        try:
            browser.open(target, width, height)
            browser.capture(output, selector)
        finally:
            browser.close()


if __name__ == '__main__':
    main()
