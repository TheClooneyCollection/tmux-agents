#!/usr/bin/env bash
# Release captures discard ANSI-only blank rows and size the PNG to content.
set -euo pipefail
cd "$(dirname "$0")/.."
python3 - <<'PY'
import importlib.util
import os
from pathlib import Path
import struct
import tempfile

spec = importlib.util.spec_from_file_location('shots', 'ci/release-shots.py')
shots = importlib.util.module_from_spec(spec)
spec.loader.exec_module(shots)
clean = shots.terminal_html('\x1b[31mMission one\x1b[0m\n\nMission two')
padded = shots.terminal_html('\x1b[31mMission one\x1b[0m\n\nMission two\n \x1b[0m\n\x1b[39m\n')
assert clean == padded, 'ANSI-only trailing rows must not enlarge the capture'
assert 'Mission one' in clean and 'Mission two' in clean
chrome = os.environ.get('CHROME_BIN', '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome')
if not Path(chrome).is_file():
    print('PASS: terminal padding; SKIP: Chrome screenshot (Chrome unavailable)')
else:
    with tempfile.TemporaryDirectory(prefix='release-shots-test-') as scratch:
        page = Path(scratch) / 'terminal.html'
        page.write_text(padded)
        output = Path(scratch) / 'shot.png'
        browser = shots.Chrome(scratch)
        try:
            browser.open(page.as_uri(), 1280, 900)
            browser.capture(output, 'pre')
        finally:
            browser.close()
        width, height = struct.unpack('>II', output.read_bytes()[16:24])
        assert 100 < width < 300 and 80 < height < 160, (width, height)
    print('PASS: ANSI padding removed and PNG fits content')
PY
