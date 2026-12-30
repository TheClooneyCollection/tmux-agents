#!/usr/bin/env bash
# Release captures discard ANSI-only blank rows and size the PNG to content.
set -euo pipefail
cd "$(dirname "$0")/.."
. tests/helpers/environment.sh
python3 - <<'PY'
import importlib.util
import os
from pathlib import Path
import struct
import subprocess
import re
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
readme = demo.README_FIXTURE.read_text()
assert not demo.leaks(readme), 'README fixture leaks private text'
assert 'Update available' not in readme
assert all(number in readme for number in ('M1', 'M2', 'M3', 'M4'))
assert not re.search('[\u4e00-\u9fff]', readme), 'README chat must be English'
chat_spec = importlib.util.spec_from_file_location('chat', 'ci/readme-chat.py')
chat = importlib.util.module_from_spec(chat_spec)
chat_spec.loader.exec_module(chat)
for width in (60, 109, 140):
    rows = [chat.ANSI.sub('', row) for row in chat.frame(readme, width, 58, '11:19')]
    assert len(rows[-5]) == width and rows[-5].endswith('tmux-agents main agent ─'), rows[-5]
    assert rows[-3] == '─' * width, rows[-3]
    assert all(len(row) <= width for row in rows), rows
    if width >= 109:
        assert 'ctx:80k/1M 8% tmux-agents (dev) ✉ 5 unread [Opus 5.5] [██████░░░]1220k 11:19' in rows[-2], rows[-2]
        later = chat.frame(readme, width, 58, '11:20')
        assert '11:20' in later[-2], later[-2]
# The transcript reflows as a paragraph, retaining colours and hanging prefixes.
paragraph = '\x1b[32m⏺ Alpha bravo charlie delta echo foxtrot golf hotel india juliet.\x1b[0m'
for width in (24, 40, 80):
    rendered = chat.frame(paragraph, width, 30, '11:19')[:-5]
    text = [chat.ANSI.sub('', row) for row in rendered if chat.ANSI.sub('', row)]
    assert ' '.join(row.strip() for row in text) == chat.ANSI.sub('', paragraph), text
    assert all(chat.cell_width(row) <= width for row in text), text
    assert all(row.startswith('  ') for row in text[1:]), text
    assert all('\x1b[32m' in row for row in rendered if chat.ANSI.sub('', row)), rendered
    if width < 80:
        assert len(text) > 1 and len(text[0]) >= width - 8, text
for prefix in ('  - ', '  1. ', '  └ '):
    text = [chat.ANSI.sub('', row) for row in chat.frame(prefix + 'alpha bravo charlie delta echo', 20, 30, '11:19')[:-5]]
    text = [row for row in text if row]
    assert all(row.startswith(' ' * len(prefix)) for row in text[1:]), text
wide = '\x1b[34m⏺ 界界界界界界界界 e\u0301 e\u0301 e\u0301\x1b[0m'
wide_rows = [row for row in chat.frame(wide, 12, 30, '11:19')[:-5] if chat.ANSI.sub('', row)]
assert all(chat.cell_width(chat.ANSI.sub('', row)) <= 12 for row in wide_rows), wide_rows
assert sum(chat.ANSI.sub('', row).count('界') for row in wide_rows) == 8, wide_rows
assert sum(chat.ANSI.sub('', row).count('e\u0301') for row in wide_rows) == 3, wide_rows
assert all('\x1b[34m' in row for row in wide_rows), wide_rows
assert chat.cell_width(chat.ANSI.sub('', chat.fit('界界e\u0301', 5))) == 5
# User-message backgrounds fill every terminal cell, including both margins
# and wrapped continuation lines; assistant prose keeps clear side gutters.
def background_rows(capture):
    background, rows = None, [[]]
    for part in re.split(r'(\x1b\[[0-9;]*m)', capture):
        if chat.ANSI.fullmatch(part):
            for value in part[2:-1].split(';'):
                code = int(value or '0')
                if code in (0, 49):
                    background = None
                elif 40 <= code <= 47 or 100 <= code <= 107:
                    background = code
        else:
            for char in part:
                if char == '\n':
                    rows.append([])
                else:
                    rows[-1].extend([background] * chat.cell_width(char))
    return rows


def background_cells(line):
    return background_rows(line)[0]
user = '\x1b[100;97m❯ Please keep these four missions moving while I choose the screenshot.\x1b[0m'
for width in (24, 60, 109, 140):
    rows = [row for row in chat.frame(user, width, 30, '11:19')[:-5] if chat.ANSI.sub('', row).strip()]
    for row in rows:
        text = chat.ANSI.sub('', row)
        assert text.startswith('  ') and text.endswith('  '), text
        assert background_cells(row) == [100] * width, (width, row, background_cells(row))
    prose = [chat.ANSI.sub('', row) for row in chat.frame(paragraph, width, 30, '11:19')[:-5]
             if chat.ANSI.sub('', row).strip()]
    assert all(row.startswith('  ') and row.endswith('  ') for row in prose), prose
    assert all(chat.cell_width(row.rstrip()) <= width - 2 for row in prose), prose
# Generate the fish startup file without starting fish or a tmux server.
with tempfile.TemporaryDirectory(prefix='readme-init-test-') as scratch:
    scene = demo.Demo(Path(scratch))
    command = scene.readme_shell('/stub/fish')
    init = (Path(scratch) / 'readme.fish').read_text()
    assert 'set -gx USER demo' in init, init
    assert 'function prompt_hostname; printf studio; end' in init, init
    assert "function prompt_pwd; printf '~/Source/Projects/tmux-agents'; end" in init, init
    assert 'readme.fish' in command and '/stub/fish -i -C' in command, command
    assert not demo.leaks(init), init
    try:
        scene.readme_set(config=Path(scratch) / 'missing.conf')
    except SystemExit as error:
        assert 'README_SET_CONFIG' in str(error) and 'config not found' in str(error), error
    else:
        raise AssertionError('Missing config must explain how to select another file')
# Opt in to real private sockets; every agent is a marker-checked stub.
if os.environ.get('RELEASE_DEMO_TEST') == '1' or os.environ.get('README_SET_TEST') == '1':
    with tempfile.TemporaryDirectory(prefix='readme-set-test-') as scratch:
        scene = demo.Demo(Path(scratch))
        try:
            scene.start()
            config = Path(scratch) / 'tmux.conf'
            config.write_text('set -g mouse on\nset -g status-style fg=colour123\n')
            shell = Path(scratch) / 'stub-shell'
            shell.write_text("#!/bin/sh\nprintf '~/Source/Projects/tmux-agents (dev) $ '\nexec cat\n")
            shell.chmod(0o755)
            main = scene.readme_set(config=config, shell=str(shell))
            assert scene.tmux('show', '-gv', 'mouse') == 'on'
            assert scene.tmux('show', '-gv', 'status-style') == 'fg=colour123'
            board = scene.tmux('capture-pane', '-p', '-t', scene.board)
            for text in ('M1', 'M2', 'M3', 'M4', 'sonnet', 'gpt-5.5', 'needs you',
                         'Checking install and upgrade paths', 'Helper count checks passed'):
                assert text in board, (text, board)
            panes = scene.tmux('list-panes', '-t', main, '-F',
                              '#{pane_id} #{pane_left} #{pane_top}').splitlines()
            assert len(panes) == 3, panes
            positions = [row.split() for row in panes]
            assert int(positions[0][1]) < int(positions[1][1]) == int(positions[2][1]), panes
            assert int(positions[1][2]) < int(positions[2][2]), panes
            sizes = [list(map(int, row.split())) for row in scene.tmux(
                'list-panes', '-t', main, '-F', '#{pane_width} #{pane_height}').splitlines()]
            left, upper, lower = sizes
            assert .50 <= left[0] / (left[0] + upper[0] + 1) <= .54, sizes
            assert .72 <= upper[1] / (upper[1] + lower[1] + 1) <= .77, sizes
            windows = scene.tmux('list-windows', '-t', 'work', '-F', '#{window_name}').splitlines()
            assert windows == ['home', 'blog', 'tmux-agents', 'api-server', 'dotfiles'], windows
            assert 'agents-demo-studio' not in scene.tmux('list-sessions', '-F', '#{session_name}').splitlines()
            for row in scene.tmux('list-panes', '-a', '-F', '#{window_name} #{pane_current_path}').splitlines():
                name, directory = row.split(' ', 1)
                if name == 'blog':
                    assert Path(directory).resolve() == (Path(scratch) / 'tmux-agents').resolve(), row
            demo.wait_for(lambda: 'auto mode on' in scene.tmux('capture-pane', '-p', '-t', main),
                          'README chat replay')
            demo.wait_for(lambda: '~/Source/Projects/tmux-agents (dev) $' in scene.tmux(
                'capture-pane', '-p', '-t', positions[2][0]), 'neutral shell prompt')
            names = scene.tmux('list-panes', '-a', '-F', '#{@agent}')
            assert 'tmux-agents-main' in names and 'claude-tmux-agents-m3-interface' in names, names
            assert 'codex-tmux-agents-m3-worker' in names, names
            assert scene.tmux('show', '-gv', 'set-titles-string') == 'tmux-main-sequence ~'
            border = scene.tmux('display', '-p', '-t', main, '#{pane-border-format}')
            assert '⇄' in border, border
            # A user resizes narrow then wide: the actual prose must reflow too.
            for requested_width in (40, 140):
                scene.tmux('resize-pane', '-t', main, '-x', str(requested_width))
                width, height = map(int, scene.tmux('display', '-p', '-t', main,
                                                  '#{pane_width} #{pane_height}').split())
                expected = [chat.ANSI.sub('', row).rstrip() for row in
                            chat.frame(readme, width, height, '11:19')][:-5]
                def reflowed():
                    capture = scene.tmux('capture-pane', '-p', '-t', main).splitlines()
                    return (capture[:-5] == expected and len(capture[-5]) == width
                            and capture[-5].endswith('tmux-agents main agent ─'))
                demo.wait_for(reflowed, 'transcript reflow at ' + str(width) + ' columns')
                expected_user_rows = [index for index, row in enumerate(chat.frame(readme, width, height, '11:19')[:-5])
                                      if background_cells(row) == [100] * width]
                assert expected_user_rows, 'No user highlights remain visible after resize'
                def highlighted_frame():
                    capture = background_rows(scene.tmux('capture-pane', '-e', '-N', '-p', '-t', main))
                    return all(capture[index] == [100] * width
                               for index in expected_user_rows)
                demo.wait_for(highlighted_frame, 'full-width highlight after resize to ' + str(width))
            for pane, _, _ in positions:
                capture = scene.tmux('capture-pane', '-p', '-t', pane)
                assert not demo.leaks(capture), capture
                assert 'Update available' not in capture
        finally:
            scene.close()
    # The CLI must return while retaining a usable set, not delete its scratch directory.
    env = dict(os.environ, README_SET_CONFIG='/dev/null', README_SET_SHELL='/bin/sh')
    result = subprocess.check_output(['python3', 'ci/release-demo.py', '--readme-set'], text=True, env=env)
    socket_name = re.search(r'tmux -L (release-demo-[^ ]+) attach -t work', result)[1]
    retained = Path(re.search(r'  rm -rf (.+)', result)[1])
    try:
        subprocess.run(['tmux', '-L', socket_name, 'has-session', '-t', 'work'], check=True)
        assert retained.is_dir(), result
        assert (retained / 'readme.ansi').is_file(), result
    finally:
        subprocess.run(['tmux', '-L', socket_name, 'kill-server'], check=True)
        import shutil
        shutil.rmtree(retained)
    print('PASS: README set, private scene, privacy, layout and retained attach mode')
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
