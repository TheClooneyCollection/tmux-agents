#!/usr/bin/env bash
# Watch terminal policy, spinner repaint, overflow, failure recovery and exit.
# Stub tmux and renderer isolate the shell/renderer environment contract.
set -euo pipefail
here="$(cd "${BASH_SOURCE[0]%/*}/.." && pwd)"
. "$here/tests/helpers/environment.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-agents-board-watch.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/bin"
cp "$here/bin/tmux-agents-board" "$here/bin/impl.sh" "$here/bin/lib.sh" "$here/bin/turn-state.sh" "$here/bin/tmux-agents-list.awk" "$tmp/bin/"
# The stub renderer stands in for the board data unit: the binary's board unit
# on the Rust leg, the Python module on the bash leg and in the bash-only
# write-failure case below.
printf 'import os, sys\nos.execlp("perl", "perl", sys.path[0] + "/../render.pl")\n' > "$tmp/bin/tmux_agents_board.py"
if [ "${TMUX_AGENTS_IMPL:-}" = rust ]; then
  export TMUX_AGENTS_RUST="board-ui render board" TEST_REAL_RS="$TMUX_AGENTS_RS" TEST_RENDER="$tmp/render.pl"
  export TMUX_AGENTS_RS="$tmp/tmux-agents-rs"
  cat > "$TMUX_AGENTS_RS" <<'STUB'
#!/bin/sh
if [ "$1" = board ]; then exec perl "$TEST_RENDER"; fi
exec "$TEST_REAL_RS" "$@"
STUB
  chmod +x "$TMUX_AGENTS_RS"
else
  export TMUX_AGENTS_RUST=none
  cp "$here/bin/tmux_agents_mission.py" "$here/bin/tmux_agents_core.py" "$tmp/bin/"
fi
cat > "$tmp/bin/tmux" <<'STUB'
#!/usr/bin/env bash
if [ "$1" = show-option ] && [ "$3" = @tmux_agents_interface_limit ]; then printf '5\n'; exit 0; fi
if [ "$1" = show-options ]; then
  printf '@tmux_agents_chip_fps %s\n' "${TEST_FPS:-10}"
  exit 0
fi
printf 'Unexpected tmux call: %s\n' "$*" >&2
exit 1
STUB
cat > "$tmp/render.pl" <<'RENDER'
use strict;
use warnings;
if ($ENV{TEST_FAIL} && -f $ENV{TEST_FAIL}) {
    unlink $ENV{TEST_FAIL};
    die "fixture refresh failed\n";
}
if ($ENV{TEST_BLOCK}) {
    if (-f "$ENV{TEST_BLOCK}.first" && !-f "$ENV{TEST_BLOCK}.started") {
        open my $started, '>', "$ENV{TEST_BLOCK}.started" or die $!;
        print {$started} "$$\n"; close $started;
        open my $gate, '<', $ENV{TEST_BLOCK} or die $!;
        <$gate>; close $gate;
    }
    open my $first, '>', "$ENV{TEST_BLOCK}.first" or die $!; close $first;
}
my $color = $ENV{BOARD_COLOR} eq '1';
my $glyph = $color && $ENV{BOARD_SPIN} eq '1' ? "\001" : '⠿';
$glyph = '○' if $ENV{TEST_IDLE};
print "Mission board\n";
print(($color ? "\033[38;5;117m" : ''), "$glyph worker", ($color ? "\033[0m" : ''), "\n");
print "last row\n";
print $ENV{BOARD_SHOW_DONE} eq '1' ? "finished helper\n" : "✓ 1 done\n";
print "view=$ENV{BOARD_VIEW}\n" if $ENV{TEST_BLOCK};
if ($ENV{TEST_VIEWS}) {
    print "view=$ENV{BOARD_VIEW} cursor=$ENV{BOARD_CURSOR}\n";
    open my $selection, '>', $ENV{BOARD_SELECTION_FILE} or die $!;
    print {$selection} "M1 3\n"; close $selection;
}
if ($ENV{TEST_TOGGLE}) {
    print $ENV{BOARD_ALL} eq '1' ? "M1 Earlier mission\n  ✓ Shipped earlier mission\n" : "… 1 earlier done: M1\n";
}
RENDER
chmod +x "$tmp/bin/tmux"
# Read the stubbed tmux frame rate instead of the direct-mode default.
export TMUX="$tmp/board-watch,1,0" TMUX_PANE=%0
export PATH="$tmp/bin:$PATH" XDG_STATE_HOME="$tmp/state" TMUX_AGENTS_PREFIX=agents
python3 - "$tmp/bin/tmux-agents-board" "$tmp" <<'PY'
import errno
import fcntl
import os
import pty
import re
import select
import signal
import struct
import subprocess
import sys
import termios
import time
from pathlib import Path

board, temp = sys.argv[1:]
base = dict(os.environ, TMPDIR=temp)
base.pop('NO_COLOR', None)


def failure_context(code, stderr, output, **case):
    # Keep the actual error and the final frame visible without dumping every
    # spinner repaint. repr(bytes) also preserves partial UTF-8 and escapes.
    return dict(case, code=code, stderr=stderr, stdout_tail=output[-4096:])


# Caller-supplied renderer flags cannot force escape codes into a pipe.
result = subprocess.run([board], env=dict(base, BOARD_COLOR='1', BOARD_SPIN='1'), capture_output=True)
context = failure_context(result.returncode, result.stderr, result.stdout, watch=False, expected_code=0)
assert result.returncode == 0 and b'\x1b' not in result.stdout, context
assert result.stderr == b'', ('unexpected board stderr', context)
assert '⠿'.encode() in result.stdout, result.stdout
assert b'a all missions' not in result.stdout, result.stdout
help_text = subprocess.check_output([board, '--help'])
assert b'current view key returns to previous view' in help_text, help_text
assert b'a toggles all missions' in help_text and b'q or Ctrl-C' in help_text, help_text


def run(height=12, watch=True, extra=None, animate=False, quit_signal=False, toggle=False, all_missions=False, width=100, initial_view=None):
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', height, width, 0, 0))
    original_terminal = termios.tcgetattr(slave)
    # Give stty /dev/tty the actual PTY, as in a user's terminal.
    def terminal():
        signal.signal(signal.SIGHUP, signal.SIG_IGN)
        os.setsid()
        fcntl.ioctl(0, termios.TIOCSCTTY, 0)
    env = dict(base, **(extra or {}))
    if toggle:
        env['TEST_TOGGLE'] = '1'
    process = subprocess.Popen([board] + (['--watch', '30' if toggle or initial_view else '1'] if watch else []) + (['--all'] if all_missions else []) + (['--current-all' if initial_view == 'current' else '--' + initial_view] if initial_view and initial_view != 'current-running' else []),
                               stdin=slave, stdout=slave, stderr=subprocess.PIPE,
                               env=env, preexec_fn=terminal)
    os.close(slave)
    data = b''
    def collect(ready):
        nonlocal data
        deadline = time.monotonic() + 6
        while not ready(data) and time.monotonic() < deadline:
            if select.select([master], [], [], .1)[0]:
                try:
                    chunk = os.read(master, 65536)
                except OSError as exc:
                    if exc.errno == errno.EIO:
                        break
                    raise
                if not chunk:
                    break
                data += chunk
        assert ready(data), data
    try:
        if initial_view:
            collect(lambda d: b'\x1b[J' in d)
            keys = {'current-running': b'p', 'current': b'c', 'running': b'r', 'projects': b'A'}
            other = next(view for view in keys if view != initial_view)
            third = next(view for view in keys if view not in (initial_view, other))
            # A fresh current-key press preserves selection; the following j
            # produces a frame even though the first key intentionally does not.
            actions = [(b'j', initial_view, 1),
                       (keys[initial_view] + b'j', initial_view, 2),
                       (keys[other], other, 0), (b'j', other, 1),
                       (keys[other], initial_view, 0),
                       (keys[other], other, 0),
                       (keys[third], third, 0), (b'j', third, 1),
                       (keys[third], other, 0),
                       (keys[other], third, 0)]
            for key, view, cursor in actions:
                start = len(data)
                os.write(master, key)
                expected = f'view={view} cursor={cursor}'.encode()
                collect(lambda d: expected in d[start:] and b'\x1b[J' in d[start:].split(expected, 1)[-1])
        if toggle:
            collect(lambda d: b'\x1b[J' in d)
            expanded = all_missions
            def check_view(chunk):
                assert (b'M1 Earlier mission' in chunk) == expanded, chunk
                assert ('✓ Shipped earlier mission'.encode() in chunk) == expanded, chunk
                assert (b'earlier done: M1' in chunk) != expanded, chunk
                assert 'a all missions · d done agents · p active here · c full here · r active everywhere · A projects · ↑↓/jk select · Enter/Space history · q quit'.encode() in re.sub(rb'\x1b\[[0-9;]*[mK]',b'',chunk).replace(b'\r',b'').replace(b'\n',b''), chunk
            check_view(data)
            for show in (True,False):
                start=len(data);os.write(master,b'd')
                collect(lambda d: b'\x1b[J' in d[start:])
                frame=data[start:].split(b'\x1b[H\x1b[2J\x1b[3J')[-1]
                assert (b'finished helper' in frame)==show,frame
                assert ('✓ 1 done'.encode() in frame)!=show,frame
            for _ in range(2):
                start = len(data)
                os.write(master, b'a')
                # Six-second failure deadline is below the 30-second refresh interval.
                collect(lambda d: b'\x1b[H\x1b[2J\x1b[3J' in d[start:] and b'\x1b[J' in d[start:])
                expanded = not expanded
                check_view(data[start:].split(b'\x1b[H\x1b[2J\x1b[3J')[-1])
        if env.get('TEST_BLOCK'):
            gate=Path(env['TEST_BLOCK'])
            collect(lambda d: b'\x1b[J' in d and Path(str(gate)+'.started').exists())
            # Drain all bytes painted before the blocked renderer announced itself.
            while select.select([master],[],[],0)[0]:
                data+=os.read(master,65536)
            start=len(data)
            collect(lambda d: d[start:].count(b'\x1b[H')>=2)
            assert b'\x1b[2J' not in data[start:], data[start:]
            if not env.get('TEST_BLOCK_EXIT'): os.write(master,b'r')
            # Input is accepted during rendering; wait for another repaint before
            # releasing the snapshot, then reject its stale current-view result.
            start=len(data)
            collect(lambda d: b'\x1b[H' in d[start:])
            if not env.get('TEST_BLOCK_EXIT'):
                with gate.open('w') as release: release.write('continue\n')
                collect(lambda d: b'view=running' in d[start:] and b'\x1b[J' in d[start:])
                assert b'view=current' not in data[start:].split(b'\x1b[2J')[-1],data[start:]
        if watch and not toggle and not initial_view and not env.get('TEST_BLOCK_EXIT'):
            collect(lambda d: d.count(b'\x1b[J') >= (3 if env.get('TEST_FAIL') else 2))
            # Examine a complete data-refresh interval, excluding refresh clears.
            interval = data.split(b'\x1b[H\x1b[2J\x1b[3J')[1].split(b'\x1b[J', 1)[1]
            if animate:
                assert b'\x1b[H' in interval and b'\x1b[2J' not in interval, interval
                glyphs = {g for g in '⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏' if g.encode() in data}
                assert len(glyphs) >= 2, data
            elif animate is False:
                assert b'\x1b[H' not in interval, interval
            assert b'\x01' not in data, data
            if env.get('TEST_FAIL'):
                assert b'board: refresh failed (retrying)' in data and b'last row' in data, data
        if watch:
            plain = re.sub(rb'\x1b\[[0-9;]*m', b'', data).decode()
            hints = [line.split('\x1b[K', 1)[0] for line in plain.splitlines() if line.startswith('a all')]
            hint='a all missions · d done agents · p active here · c full here · r active everywhere · A projects · ↑↓/jk select · Enter/Space history · q quit'
            assert hints and all(line == hint[:width] for line in hints), (width, hints, data)
            # Every footer character survives across explicit, width-fitted rows.
            for refresh in plain.split('\x1b[H\x1b[2J\x1b[3J')[1:]:
                footer=refresh.split('a all',1)[1].split('\x1b[J',1)[0]
                footer='a all'+footer.replace('\x1b[K','').replace('\r','').replace('\n','')
                assert footer==hint,(width,footer)

            if quit_signal:
                process.send_signal(signal.SIGINT)
            else:
                os.write(master, b'q')
            collect(lambda d: b'\x1b[?25h' in d)
            restored = termios.tcgetattr(master)
            # macOS sets PENDIN when restoring canonical input; it is transient
            # kernel retyping state, not a changed user terminal setting.
            restored[3] &= ~getattr(termios, 'PENDIN', 0)
            original_terminal[3] &= ~getattr(termios, 'PENDIN', 0)
            assert restored == original_terminal, ("terminal not restored", original_terminal, restored)
        else:
            collect(lambda d: b'last row' in d)
            assert b'a all missions' not in data, data
    finally:
        os.close(master)
        try:
            code = process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
            raise
    stderr = process.stderr.read()
    expected_code = 130 if quit_signal else 0
    context = failure_context(code, stderr, data, expected_code=expected_code,
                              height=height, width=width, watch=watch, extra=extra,
                              quit_signal=quit_signal, toggle=toggle,
                              all_missions=all_missions, initial_view=initial_view)
    assert code == expected_code, ('unexpected board exit code', context)
    assert stderr == b'', ('unexpected board stderr', context)
    if env.get('NO_COLOR'):
        assert re.search(rb'\x1b\[[0-9;]*m', data) is None, data
    if env.get('TEST_BLOCK_EXIT'):
        pid=int(Path(env['TEST_BLOCK']+'.started').read_text())
        try: os.kill(pid,0)
        except ProcessLookupError: pass
        else: raise AssertionError(f'renderer {pid} survived watch exit')
    assert not list(Path(temp).glob('tmux-agents-board-projects.*')), 'watch left cache/frame files behind'
    return data

# Inject exactly the failing boundary: printf reports a write error, then Bash
# runs a pending quit trap. No timing race, load generator or repeated probes.
printf_env = Path(temp) / 'printf-failure.sh'
printf_env.write_text(r"""
printf() {
  if [ "$#" -gt 1 ] && [ "$2" = 'Mission board' ]; then
    builtin printf 'printf: write error: %s\n' "$TEST_WRITE_ERROR" >&2
    if [ -n "$TEST_WRITE_SIGNAL" ]; then kill -"$TEST_WRITE_SIGNAL" "$$"; fi
    return 1
  fi
  builtin printf "$@"
}
""")

def interrupted_write(sig, message):
    master, slave = pty.openpty()
    original = termios.tcgetattr(slave)
    def terminal():
        os.setsid()
        fcntl.ioctl(0, termios.TIOCSCTTY, 0)
    process = subprocess.Popen([board, '--watch', '1'], stdin=slave, stdout=slave,
                               stderr=subprocess.PIPE, preexec_fn=terminal,
                               # BASH_ENV intercepts only Bash printf. Rust injects write failures in watch.rs.
                               env=dict(base, TMUX_AGENTS_RUST='none', BASH_ENV=str(printf_env),
                                        TEST_WRITE_SIGNAL=sig, TEST_WRITE_ERROR=message))
    os.close(slave)
    output = b''
    try:
        deadline = time.monotonic() + 6
        while b'\x1b[?25h' not in output and time.monotonic() < deadline:
            if select.select([master], [], [], .1)[0]:
                try: chunk = os.read(master, 65536)
                except OSError as error:
                    if error.errno == errno.EIO: break
                    raise
                if not chunk: break
                output += chunk
        code = process.wait(timeout=5)
        stderr = process.stderr.read()
        expected_code = 128 + getattr(signal, 'SIG'+sig) if sig else 1
        expected_error = b'' if sig else ('printf: write error: '+message+'\n').encode()
        assert (code, stderr) == (expected_code, expected_error), (sig, code, stderr, output)
        assert b'\x1b[?25h' in output, (sig, output)
        restored = termios.tcgetattr(master)
        for state in (original, restored): state[3] &= ~getattr(termios, 'PENDIN', 0)
        assert restored == original, (sig, original, restored)
        assert not list(Path(temp).glob('tmux-agents-board-projects.*')), (sig, 'cache leak')
    finally:
        os.close(master)
        if process.poll() is None: process.kill(); process.wait(timeout=5)
        process.stderr.close()

for quit_signal in ('INT', 'TERM', 'HUP'):
    interrupted_write(quit_signal, 'Interrupted system call')
# Errors without a quit signal must still fail and remain visible, including EINTR.
interrupted_write('', 'Input/output error')
interrupted_write('', 'Interrupted system call')

for initial_view in ('current-running', 'current', 'running', 'projects'):
    run(initial_view=initial_view, extra={'TEST_VIEWS': '1', 'NO_COLOR': '1'})

gate=Path(temp)/'render-gate'
os.mkfifo(gate)
run(animate=True,extra={'TEST_BLOCK':str(gate)})
for quit_signal in (False,True):
    gate=Path(temp)/f'render-exit-{quit_signal}'
    os.mkfifo(gate)
    run(extra={'TEST_BLOCK':str(gate),'TEST_BLOCK_EXIT':'1'},quit_signal=quit_signal)

# The footer must fit even where UTF-8's middle dot crosses the byte boundary.
run(width=16, height=5)
run(width=15, height=4, extra={'NO_COLOR': '1', 'LC_ALL': 'C'})
assert b'\x1b[' in run(watch=False)
run(watch=False, extra={'NO_COLOR': '1'})
run(animate=True)
run(animate=True, extra={'NO_COLOR': '', 'TEST_FPS': 'invalid'})
run(animate=True, extra={'TEST_FPS': '999999999999999999999999'})
run(height=2)  # Taller than the pane: no cursor-home animation or lost scrollback.
run(height=3)
run(height=4)  # The key footer counts towards overflow and prevents tick scrolling.
run(extra={'NO_COLOR': '1'})
run(extra={'TEST_IDLE': '1'})
run(animate=None, extra={'TEST_FPS': '0'}, quit_signal=True)  # Clamped to one frame per second.
failure = Path(temp) / 'fail-once'
failure.touch()
run(extra={'TEST_FAIL': str(failure)})
run(toggle=True)
run(toggle=True, all_missions=True)
run(toggle=True, extra={'NO_COLOR': '1'})
run(toggle=True, extra={'TEST_IDLE': '1'})
print('PASS: board watch keys, immediate toggles, colour, animation, overflow, refresh recovery and exits')
PY
