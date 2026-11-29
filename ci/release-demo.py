#!/usr/bin/env python3
"""Build release screenshots from live demo panes, without real agents.

Usage: python3 ci/release-demo.py OUTPUT_DIR
Needs tmux and Chrome (see release-shots.py). Outputs stay under TMPDIR.
Extend build_scene for the release; keep both agents stubbed and all state private.
"""
import importlib.util
import os
from pathlib import Path
import re
import shlex
import subprocess
import sys
import tempfile
import time
from urllib.request import urlopen

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location('shots', ROOT / 'ci/release-shots.py')
shots = importlib.util.module_from_spec(spec)
spec.loader.exec_module(shots)


def wait_for(probe, description):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        value = probe()
        if value:
            return value
        time.sleep(.05)
    raise RuntimeError('Timed out waiting for ' + description)


def require_colour(capture):
    if not re.search(r'\x1b\[(?:[0-9;]*;)?(?:3[0-7]|9[0-7]|38)(?:;[0-9]+)*m', capture):
        raise RuntimeError('Capture has no ANSI colour: use a live TTY, unset NO_COLOR and capture-pane -e')


class Demo:
    def __init__(self, scratch):
        self.scratch = scratch
        self.socket = 'release-demo-' + scratch.name
        self.env = {k: v for k, v in os.environ.items()
                    if not k.startswith(('TMUX', 'BOARD_')) and k != 'NO_COLOR'}
        self.env.update(XDG_STATE_HOME=str(scratch / 'state'), TMPDIR=str(scratch),
                        TERM='xterm-256color', TMUX_AGENTS_PREFIX='agents')
        stubs = scratch / 'stubs'
        stubs.mkdir()
        for kind in ('claude', 'codex'):
            script = stubs / kind
            script.write_text('#!/bin/sh\nprintf "DEMO STUB READY\\n"\nexec cat\n')
            script.chmod(0o755)
        self.env['TMUX_SPAWN_BIN'] = str(stubs)
        self.board = None

    def tmux(self, *args):
        return subprocess.check_output(['tmux', '-L', self.socket, *args],
                                       env=self.env, text=True).rstrip()

    def start(self):
        # Explicit /bin/sh also protects the first pane before default-shell is set.
        self.tmux('-f', '/dev/null', 'new-session', '-d', '-s', 'demo',
                  '-x', '150', '-y', '50', '-c', str(self.scratch), '/bin/sh')
        self.tmux('set', '-g', 'default-shell', '/bin/sh')
        self.tmux('has-session')
        socket = self.tmux('display-message', '-p', '#{socket_path}')
        if not socket or socket.endswith('/default') or Path(socket).name != self.socket:
            raise RuntimeError('Refusing unsafe tmux socket: ' + socket)
        self.env['TMUX'] = socket + ',1,0'
        for key in ('XDG_STATE_HOME', 'TMPDIR', 'TMUX_SPAWN_BIN', 'TERM', 'TMUX_AGENTS_PREFIX'):
            self.tmux('set-environment', '-g', key, self.env[key])
        self.tmux('set-environment', '-gu', 'NO_COLOR')

    def agent(self, project, name, state, activity, parent='', mission='', kind='codex'):
        directory = self.scratch / project
        directory.mkdir(exist_ok=True)
        pane = self.tmux('new-window', '-d', '-P', '-F', '#{pane_id}',
                         '-c', str(directory), shlex.quote(self.env['TMUX_SPAWN_BIN'] + '/' + kind))
        wait_for(lambda: 'DEMO STUB READY' in self.tmux('capture-pane', '-p', '-t', pane),
                 name + ' stub marker')
        role = name.split('-')[0]
        for key, value in {'@agent': kind + '-' + project + '-' + name,
                           '@tracked': '1', '@state': state, '@activity': activity,
                           '@parent': parent, '@role': role, '@mission': mission}.items():
            self.tmux('set', '-p', '-t', pane, key, value)
        return pane

    def mission(self, project, number, title, status, owner, minutes, entries=()):
        # Fixture records only: timestamps are deliberately backdated for readable ages.
        directory = self.scratch / 'state/tmux-agents/missions' / project
        directory.mkdir(parents=True, exist_ok=True)
        now = int(time.time())
        (directory / (number + '.mission')).write_text(
            f'id={number}\ntitle={title}\nowner={owner}\nstatus={status}\n'
            f'created={now - 1800}\nupdated={now - minutes * 60}\n')
        (directory / (number + '.log')).write_text(''.join(
            f'{now - age * 60}\t{author}\t{kind}\t{text}\n'
            for age, author, kind, text in entries))

    def build_scene(self):
        project = 'demo-studio'
        main = self.agent(project, 'main', 'working', 'Coordinating the next milestone', kind='claude')
        interface = self.agent(project, 'interface-m3', 'working', 'Polishing the welcome flow',
                               main, 'M3', 'claude')
        self.agent(project, 'reviewer-m3', 'needs_you', 'Choose the shorter welcome copy', interface, '', 'claude')
        self.agent(project, 'worker-m3', 'working', 'Building the first-run checklist', interface, 'M3')
        self.agent(project, 'runner-m3', 'working', 'Checking the welcome flow', interface, 'M3')
        self.agent(project, 'worker-m3-2', 'done', 'Checklist checks passed', interface, 'M3')
        self.agent(project, 'designer-m2', 'idle', 'Two navigation options ready', main, 'M2', 'claude')
        self.mission(project, 'M3', 'A friendlier first run', 'active', 'claude-demo-studio-interface-m3', 4, [
            (16, 'claude-demo-studio-interface-m3', 'decision', 'Keep setup to three short steps'),
            (9, 'codex-demo-studio-worker-m3', 'progress', 'First-run checklist is ready for review'),
            (4, 'claude-demo-studio-reviewer-m3', 'progress', 'Choose the shorter welcome copy')])
        self.mission(project, 'M2', 'Simpler navigation', 'plan-ready', 'claude-demo-studio-designer-m2', 9)
        self.mission(project, 'M1', 'Quick-start guide', 'done', 'claude-demo-studio-main', 16, [
            (16, 'claude-demo-studio-main', 'done', 'Quick-start guide published')])
        self.agent('demo-trails', 'main', 'working', 'Preparing the next route review', kind='claude')
        self.mission('demo-trails', 'M1', 'Weekend route notes', 'plan-ready', 'claude-demo-trails-main', 12)

    def capture(self, output):
        command = 'exec ' + shlex.quote(str(ROOT / 'bin/tmux-agents')) + ' board --watch --projects --serve 0'
        self.board = self.tmux('new-window', '-d', '-P', '-F', '#{pane_id}',
                               '-c', str(self.scratch / 'demo-studio'), command)
        def frame():
            return self.tmux('capture-pane', '-e', '-p', '-t', self.board)
        def ready_frame(*texts):
            capture = frame()
            return capture if all(text in capture for text in texts) else None
        first = wait_for(lambda: ready_frame('q quit', 'serve 127.0.0.1:'), 'complete watch frame')
        address = re.search(r'serve (127\.0\.0\.1:[0-9]+)', first)[1]
        self.tmux('send-keys', '-t', self.board, 'Enter')
        capture = wait_for(lambda: ready_frame('16m ago', 'decision'), 'expanded M3 history')
        require_colour(capture)
        plain = re.sub(r'\x1b\[[0-9;]*m', '', capture)
        if not re.search(r'^    .*reviewer-m3.*needs you', plain, re.MULTILINE):
            raise RuntimeError('Demo reviewer must be nested under its interface')
        for text in ('needs you', 'worker-m3', 'runner-m3', '1 done', 'demo-trails', '4m ago', 'q quit'):
            if text not in capture:
                raise RuntimeError('Demo capture missing ' + text)
        (output / 'focused-board.ansi').write_text(capture)
        subprocess.run([sys.executable, str(ROOT / 'ci/release-shots.py'),
                        str(output / 'focused-board.ansi'), str(output / 'focused-board.png')], check=True)
        with tempfile.TemporaryDirectory(dir=self.scratch, prefix='web-') as chrome:
            browser = shots.Chrome(chrome)
            try:
                browser.open('http://' + address, 1100, 800)
                browser.evaluate("""new Promise((resolve,reject)=>{
                  const end=Date.now()+10000;
                  const ready=()=>{if(document.querySelector('article'))return resolve();
                    if(Date.now()>end)return reject('Demo board did not load');setTimeout(ready,20)};ready();
                })""")
                browser.evaluate("document.querySelector('details').open=true")
                if not browser.evaluate("document.body.textContent.includes('Show done agents')"):
                    raise RuntimeError('Web done-agent toggle missing')
                # Keep the controls and first complete mission card, without tiny full-page text.
                height = browser.evaluate("Math.ceil(document.querySelector('article').getBoundingClientRect().bottom + scrollY + 8)")
                browser.call('Emulation.setDeviceMetricsOverride', {
                    'width': 1100, 'height': height, 'deviceScaleFactor': 1, 'mobile': False})
                browser.capture(output / 'web-board.png', 'body', viewport=True)
            finally:
                browser.close()
        self.tmux('send-keys', '-t', self.board, 'q')
        wait_for(lambda: self.board not in self.tmux('list-panes', '-a', '-F', '#{pane_id}').splitlines(),
                 'watch exit')
        self.board = None
        try:
            urlopen('http://' + address, timeout=1).close()
        except OSError:
            pass
        else:
            raise RuntimeError('HTTP server survived watch exit')

    def close(self):
        # On a rendering error, give watch its normal cleanup path before killing our server.
        if self.board:
            try:
                self.tmux('send-keys', '-t', self.board, 'q')
                wait_for(lambda: self.board not in self.tmux('list-panes', '-a', '-F', '#{pane_id}').splitlines(),
                         'watch cleanup')
            except (subprocess.CalledProcessError, RuntimeError):
                pass
        subprocess.run(['tmux', '-L', self.socket, 'kill-server'], env=self.env,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=False)


def main():
    output = Path(sys.argv[1]).resolve()
    if not any(output.is_relative_to(Path(p).resolve()) for p in (tempfile.gettempdir(), '/tmp')):
        raise SystemExit('Keep release outputs under TMPDIR or /tmp')
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='release-demo-') as scratch:
        demo = Demo(Path(scratch))
        try:
            demo.start()
            demo.build_scene()
            demo.capture(output)
        finally:
            demo.close()
    print('Captured and cleaned up: ' + str(output))


if __name__ == '__main__':
    main()
