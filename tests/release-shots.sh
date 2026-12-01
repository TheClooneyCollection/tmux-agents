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
demo_spec = importlib.util.spec_from_file_location('demo', 'ci/release-demo.py')
demo = importlib.util.module_from_spec(demo_spec)
demo_spec.loader.exec_module(demo)
for capture in ('plain board', '\x1b[1mbold only\x1b[0m'):
    try:
        demo.require_colour(capture)
    except RuntimeError:
        pass
    else:
        raise AssertionError('Release recipe accepted a colourless capture')
for capture in ('\x1b[36mactive', '\x1b[1;38;5;180mpinned', '\x1b[38;2;12;34;56mtruecolour'):
    demo.require_colour(capture)
scrubbed = demo.scrub('/tmp/demo-x/demo-studio progress', Path('/tmp/demo-x'))
assert scrubbed == '~/demo-studio progress', scrubbed
assert demo.leaks('see /Users/someone/project') and not demo.leaks(scrubbed)
assert not demo.leaks(Path('ci/fixtures/demo-chat.ansi').read_text()), 'Chat fixture leaks private text'
assert 'Update available!' not in Path('ci/fixtures/demo-chat.ansi').read_text(), 'Chat fixture shows a stale update banner'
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
            viewport = Path(scratch) / 'viewport.png'
            browser.capture(viewport, 'body', viewport=True)
            assert struct.unpack('>II', viewport.read_bytes()[16:24]) == (1280, 900)
        finally:
            browser.close()
        width, height = struct.unpack('>II', output.read_bytes()[16:24])
        assert 100 < width < 300 and 80 < height < 160, (width, height)
    print('PASS: ANSI padding removed and PNG fits content')
PY

# Opt in to the complete local workflow (private tmux + Chrome, stub agents only).
# The recipe verifies scene content, colour and HTTP shutdown itself.
if [ "${RELEASE_DEMO_TEST:-0}" = 1 ]; then
  demo_output=$(mktemp -d "${TMPDIR:-/tmp}/release-demo-test.XXXXXX")
  trap 'rm -rf "$demo_output"' EXIT
  python3 ci/release-demo.py "$demo_output"
  test -s "$demo_output/focused-board.png"
  test -s "$demo_output/web-board.png"
  for view in list picker lanes dossier dossier-worker legend; do
    test -s "$demo_output/web-$view.png"
  done
  python3 ci/release-demo.py --window "$demo_output"
  test -s "$demo_output/window.png"
  echo 'PASS: live release demo workflow and cleanup'
fi
