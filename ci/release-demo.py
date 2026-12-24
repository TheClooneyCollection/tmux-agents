#!/usr/bin/env python3
"""Build release screenshots from live demo panes, without real agents.

Usage: python3 ci/release-demo.py OUTPUT_DIR
       python3 ci/release-demo.py --window OUTPUT_DIR
       python3 ci/release-demo.py --record OUTPUT_DIR
       python3 ci/release-demo.py --readme-set
Needs tmux and Chrome (see release-shots.py). Outputs stay under TMPDIR.
Extend build_scene for the release; keep both agents stubbed and all state private.
--window replays ci/fixtures/demo-chat.ansi as the main agent's chat in a full
tmux window; --record is the one run with a real claude that rewrites it.
"""
import base64
import getpass
import html
import importlib.util
import os
from pathlib import Path
import re
import shlex
import subprocess
import sys
import socket
import tempfile
import threading
import time
import unicodedata
from urllib.request import urlopen

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location('shots', ROOT / 'ci/release-shots.py')
assert spec is not None and spec.loader is not None
shots = importlib.util.module_from_spec(spec)
spec.loader.exec_module(shots)

FIXTURE = ROOT / 'ci/fixtures/demo-chat.ansi'
README_FIXTURE = ROOT / 'ci/fixtures/readme-chat.ansi'
WINDOW = (186, 50)  # window cells; the two status rows sit below
MAIN = 'claude-demo-studio-main'
NOTICE = 'Theme toggle is wired up; theme tokens next'
STYLE = """
set -g base-index 1
set -g automatic-rename off
set -g allow-rename off
set -g default-terminal tmux-256color
set -sa terminal-features ',xterm-256color:RGB,tmux-256color:RGB'
set -g pane-border-style fg=colour238
set -g pane-active-border-style fg=colour245
set -g status-justify centre
set -g status-style bg=default,fg=colour245
set -g status-left ''
set -g status-right-style fg=colour245,dim
set -g status-right '| %Y-%m-%d %H:%M |'
set -g status-right-length 48
setw -g window-status-current-style fg=white,bold
setw -g window-status-current-format ' #I #W #F '
setw -g window-status-style fg=colour245,dim
setw -g window-status-format ' #I #W #F '
"""
FISH = """set -g fish_greeting ''
set -g fish_history ''
function fish_prompt
  set_color magenta; printf demo; set_color brblack; printf @studio
  set_color normal; printf ' '; set_color cyan; printf '~/demo-studio'
  set_color normal; printf ' (main|'; set_color green; printf '✓'; set_color normal; printf ')\\n$ '
end
function fish_right_prompt; set_color green; date +%H:%M; set_color normal; end
"""
PROJECT = {
    'README.md': '# demo-studio\n\nA small settings app used for tmux-agents demos.\n',
    'settings.html': '<!doctype html>\n<title>Settings</title>\n<h1>Settings</h1>\n'
                     '<label><input type="checkbox" id="notifications"> Notifications</label>\n',
    'CLAUDE.md': f"""# demo-studio

You are {MAIN}, the main agent of a short recorded demo.
- Reply in English. Keep each reply to a few short sentences.
- For a feature request, open a mission with `tmux-agents mission add`, then
  start its worker with `tmux-spawn codex --role worker --mission <ID> "<task>"`.
- Workers report back with tmux-ask notices. Agents waiting on the user show
  "needs you" on `tmux-agents board`; read it when asked what is waiting.
""",
}


def wait_for(probe, description, seconds=15):
    deadline = time.monotonic() + seconds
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
        self.tmux('-f', '/dev/null', 'new-session', '-d', '-s', 'agents-demo-studio',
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

    def agent(self, project, name, state, activity, parent='', mission='', kind='codex', pane=None):
        directory = self.scratch / project
        directory.mkdir(exist_ok=True)
        if not pane:
            # Like tmux-spawn: one hidden agents-<project> session per project.
            session = 'agents-' + project
            if subprocess.run(['tmux', '-L', self.socket, 'has-session', '-t', '=' + session], env=self.env,
                              stderr=subprocess.DEVNULL).returncode:
                self.tmux('new-session', '-d', '-s', session, '-c', str(directory), '/bin/sh')
            pane = self.tmux('new-window', '-d', '-t', session + ':', '-P', '-F', '#{pane_id}',
                             '-c', str(directory), shlex.quote(self.env['TMUX_SPAWN_BIN'] + '/' + kind))
            wait_for(lambda: 'DEMO STUB READY' in self.tmux('capture-pane', '-p', '-t', pane),
                     name + ' stub marker')
        role = name.split('-')[0]
        for key, value in {'@agent': kind + '-' + project + '-' + name,
                           '@tracked': '1', '@state': state, '@activity': activity,
                           '@parent': parent, '@role': role, '@mission': mission}.items():
            self.tmux('set', '-p', '-t', pane, key, value)
        if state == 'needs_you':
            # Real asking agents carry this; without it the state migration demotes them.
            self.tmux('set', '-p', '-t', pane, '@explicit_needs_you', '1')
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

    def build_scene(self, main=None):
        project = 'demo-studio'
        main = self.agent(project, 'main', 'working', 'Coordinating the next milestone', kind='claude', pane=main)
        interface = self.agent(project, 'interface-m3', 'working', 'A+B integrated; reviewer and runner running',
                               main, 'M3', 'claude')
        self.agent(project, 'designer-m3', 'idle', 'Three-step welcome plan approved', main, 'M3', 'claude')
        self.agent(project, 'reviewer-m3', 'needs_you', 'Choose the shorter welcome copy', interface, 'M3', 'claude')
        self.agent(project, 'worker-m3', 'idle', 'Worker A: checklist integrated', interface, 'M3')
        self.agent(project, 'runner-m3', 'working', 'Suite green; preparing push checks', interface, 'M3')
        self.agent(project, 'worker-m3-2', 'done', 'Worker B: theme tokens integrated', interface, 'M3')
        self.agent(project, 'worker-m2', 'working', 'Building the navigation shell', main, 'M2')
        self.agent(project, 'worker-m2-2', 'working', 'Checking keyboard navigation', main, 'M2')
        self.mission(project, 'M3', 'A friendlier first run', 'active', 'claude-demo-studio-interface-m3', 4, [
            (16, 'claude-demo-studio-designer-m3', 'decision', 'Keep setup to three short steps'),
            (15, 'claude-demo-studio-interface-m3', 'progress', 'Spawned workers A and B'),
            (13, 'codex-demo-studio-worker-m3', 'progress', 'Worker A: checklist ready for integration'),
            (12, 'claude-demo-studio-interface-m3', 'progress', 'A integrated; waiting on B'),
            (10, 'codex-demo-studio-worker-m3-2', 'progress', 'Worker B: theme tokens ready for integration'),
            (9, 'claude-demo-studio-interface-m3', 'progress', 'A+B integrated; reviewer and runner running'),
            (8, 'codex-demo-studio-worker-m3', 'progress', 'Worker A: integration checks passed'),
            (7, 'codex-demo-studio-runner-m3', 'progress', 'Suite green; waiting for reviewer'),
            (5, 'claude-demo-studio-reviewer-m3', 'progress', 'Review complete; choose the shorter welcome copy'),
            (4, 'claude-demo-studio-interface-m3', 'progress', 'Ready-to-push after the copy decision')])
        self.mission(project, 'M2', 'Simpler navigation', 'active', 'codex-demo-studio-worker-m2', 9, [
            (14, 'codex-demo-studio-worker-m2', 'progress', 'Navigation shell ready; keyboard support next'),
            (9, 'codex-demo-studio-worker-m2-2', 'progress', 'Keyboard navigation checks running')])
        self.mission(project, 'M1', 'Quick-start guide', 'done', 'claude-demo-studio-main', 16, [
            (16, 'claude-demo-studio-main', 'done', 'Quick-start guide published')])
        self.agent('demo-trails', 'main', 'working', 'Preparing the next route review', kind='claude')
        self.mission('demo-trails', 'M1', 'Weekend route notes', 'plan-ready', 'claude-demo-trails-main', 12)
        self.agent('demo-workshop', 'main', 'idle', 'Inventory ready for review', kind='claude')
        self.mission('demo-workshop', 'M1', 'Workshop inventory', 'plan-ready', 'claude-demo-workshop-main', 18)

    def readme_set(self, config, shell=None):
        """Leave an English, four-mission set ready for a real terminal photo."""
        project = 'tmux-agents'
        directory = self.scratch / project
        directory.mkdir()
        conf = Path(config).expanduser()
        if not conf.exists():
            raise SystemExit('README set config not found: ' + str(conf)
                             + '. Set README_SET_CONFIG to a tmux config file'
                             + ' (or /dev/null for a minimal set).')
        # start() already validated the private socket and isolated state. Config
        # hooks and their child commands inherit that server's TMUX environment.
        self.tmux('source-file', str(conf))
        self.tmux('set', '-g', 'automatic-rename', 'off')
        self.tmux('set', '-g', 'allow-rename', 'off')
        shell = self.readme_shell(shell)
        self.tmux('new-session', '-d', '-s', 'work', '-n', 'home',
                  '-x', '210', '-y', '58', '-c', str(directory), shell)
        self.tmux('new-window', '-d', '-t', 'work:', '-n', 'blog', '-c', str(directory), shell)
        replay = self.scratch / 'readme.ansi'
        replay.write_text(README_FIXTURE.read_text())
        chat = 'exec ' + ' '.join(shlex.quote(str(part)) for part in
                                  (sys.executable, ROOT / 'ci/readme-chat.py', replay))
        main = self.tmux('new-window', '-t', 'work:', '-n', project, '-P', '-F', '#{pane_id}',
                         '-c', str(directory), chat)
        self.agent(project, 'main', 'idle', 'Coordinating four missions', kind='claude', pane=main)
        self.tmux('set', '-p', '-t', main, '@agent', 'tmux-agents-main')
        self.tmux('set', '-g', 'set-titles', 'on')
        self.tmux('set', '-g', 'set-titles-string', 'tmux-main-sequence ~')
        self.readme_model(main, 'claude', 'opus')
        scenes = [
            ('M4', 'README refresh', 'needs-decision', 'needs_you', 'Choose the opening screenshot',
             'idle', 'Two layouts ready for review'),
            ('M3', 'Multi-line mission briefs', 'active', 'working', 'Integrating the parser change',
             'working', 'Checking quoted multi-line input'),
            ('M2', 'Stable release branch', 'active', 'working', 'Running the release checks',
             'working', 'Checking install and upgrade paths'),
            ('M1', 'Board helper counts', 'ready-to-push', 'idle', 'Review passed; ready to push',
             'idle', 'Helper count checks passed'),
        ]
        interfaces = []
        for number, title, status, state, progress, worker_state, worker_progress in scenes:
            suffix = number.lower()
            interface = self.agent(project, suffix + '-interface', state, progress, main, number, 'claude')
            interfaces.append(interface)
            self.tmux('set', '-p', '-t', interface, '@role', 'interface')
            self.readme_model(interface, 'claude', 'sonnet')
            worker = self.agent(project, suffix + '-worker', worker_state, worker_progress, interface, number)
            self.tmux('set', '-p', '-t', worker, '@role', 'worker')
            self.readme_model(worker, 'codex', 'gpt-5.5')
            owner = 'claude-tmux-agents-' + suffix + '-interface'
            self.mission(project, number, title, status, owner, 5 - int(number[1:]), [
                (3, 'codex-tmux-agents-' + suffix + '-worker', 'progress', worker_progress),
                (1, owner, 'progress', progress)])
        board = self.tmux('split-window', '-h', '-l', '48%', '-t', main, '-P', '-F', '#{pane_id}',
                          '-c', str(directory), 'exec ' + shlex.quote(str(ROOT / 'bin/tmux-agents')) + ' board --watch')
        self.board = board
        self.tmux('split-window', '-v', '-l', '25%', '-t', board, '-c', str(directory), shell)
        for name in ('api-server', 'dotfiles'):
            self.tmux('new-window', '-d', '-t', 'work:', '-n', name, '-c', str(directory), shell)
        self.tmux('select-window', '-t', main)
        self.tmux('select-pane', '-t', main)
        subprocess.run([str(ROOT / 'bin/tmux-agents'), '--chip-layout', 'on'], env=self.env, check=True)
        wait_for(lambda: all(text in self.tmux('capture-pane', '-p', '-t', board)
                            for text in ('M4', 'M3', 'M2', 'M1', 'q quit')), 'four-mission board')
        # Fixture connections only: avoid real connect notices and record migration.
        self.tmux('set', '-p', '-t', main, '@peers', ' '.join(interfaces))
        for interface in interfaces:
            self.tmux('set', '-p', '-t', interface, '@peers', main)
        subprocess.run([str(ROOT / 'bin/tmux-peers'), '--refresh'], env=self.env, check=True)
        self.tmux('kill-session', '-t', '=agents-demo-studio')
        return main

    def readme_shell(self, shell):
        if shell and Path(shell).name == 'fish':
            # Keep the user's fish_prompt and colours, replacing only identifying
            # values. Clear any startup greeting before presenting the photo set.
            init = self.scratch / 'readme.fish'
            init.write_text("set -g fish_history ''; set -g fish_greeting ''; set -gx USER demo\n"
                            "function prompt_hostname; printf studio; end\n"
                            "function prompt_pwd; printf '~/Source/Projects/tmux-agents'; end\n"
                            "clear\n")
            shell = 'exec ' + shlex.quote(shell) + ' -i -C ' + shlex.quote('source ' + shlex.quote(str(init)))
        else:
            shell = ("exec env ENV=/dev/null PS1='~/Source/Projects/tmux-agents (dev) $ ' "
                     + shlex.quote(shell or '/bin/sh') + ' -i')
        return shell

    def readme_model(self, pane, kind, model):
        agent_id = 'a%012x' % (int(pane[1:]) + 1)
        self.tmux('set', '-p', '-t', pane, '@agent_id', agent_id)
        records = self.scratch / 'state/tmux-agents' / self.socket / 'sessions'
        records.mkdir(parents=True, exist_ok=True)
        args = base64.b64encode(('--model\0' + model).encode()).decode()
        (records / agent_id).write_text(f'kind={kind}\ncli_args={args}\n')

    def capture(self, output):
        command = 'exec ' + shlex.quote(str(ROOT / 'bin/tmux-agents')) + ' board --watch --projects --serve 0'
        self.board = self.tmux('new-window', '-d', '-t', 'agents-demo-studio:', '-P', '-F', '#{pane_id}',
                               '-c', str(self.scratch / 'demo-studio'), command)
        def frame():
            return self.tmux('capture-pane', '-e', '-p', '-t', self.board)
        def ready_frame(*texts):
            capture = frame()
            return capture if all(text in capture for text in texts) else None
        first = wait_for(lambda: ready_frame('q quit', 'serve 127.0.0.1:'), 'complete watch frame')
        address = re.search(r'serve (127\.0\.0\.1:[0-9]+)', first)[1]
        self.tmux('send-keys', '-t', self.board, 'Enter')
        capture = wait_for(lambda: ready_frame('16m ago', 'decision', 'q quit'), 'complete expanded M3 history')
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
                browser.evaluate("document.querySelector('#theme').value='light'; document.querySelector('#theme').dispatchEvent(new Event('change'))")
                if not browser.evaluate("document.body.textContent.includes('Show done agents')"):
                    raise RuntimeError('Web done-agent toggle missing')
                browser.evaluate("document.querySelector('#done-agents').click()")
                self.web_shots(browser, output)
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

    def web_shots(self, browser, output):
        """Capture real controls and check the visible team/filter flow before saving."""
        def capture(name, selector='body', width=1100, height=820):
            browser.call('Emulation.setDeviceMetricsOverride', {
                'width': width, 'height': height, 'deviceScaleFactor': 1, 'mobile': False})
            if selector == '#dossier':
                browser.evaluate("{const d=document.querySelector('#dossier'), h=d.querySelector('.team').previousElementSibling; d.scrollTop+=h.getBoundingClientRect().top-d.getBoundingClientRect().top-80}")
                visible = browser.evaluate("[...document.querySelectorAll('#dossier .team-chip')].every(e=>{const r=e.getBoundingClientRect();return r.top>=65&&r.bottom<=innerHeight})")
                if not visible:
                    raise RuntimeError('All six team chips must be visible below the sticky header')
            browser.evaluate("document.activeElement?.blur()")
            text = browser.evaluate("document.body.innerText")
            problems = leaks(text)
            if problems:
                raise RuntimeError('Web screenshot leaks private text: ' + repr(problems))
            browser.capture(output / name, selector, viewport=selector == 'body')

        capture('web-list.png')
        capture('web-board.png')
        browser.evaluate("document.querySelector('#pick').click()")
        projects = browser.evaluate("document.querySelector('#picker').innerText")
        for project in ('demo-studio', 'demo-trails', 'demo-workshop'):
            if project not in projects:
                raise RuntimeError('Project picker missing ' + project)
        if not browser.evaluate("document.querySelector('#pick').getAttribute('aria-expanded') === 'true'"):
            raise RuntimeError('Project picker must be open for its screenshot')
        capture('web-picker.png', height=720)
        browser.evaluate("document.querySelector('#pick').click()")
        browser.evaluate("document.querySelector('[data-mode=lanes]').click()")
        capture('web-lanes.png', height=900)
        browser.evaluate("document.querySelector('[data-mode=list]').click(); document.querySelector('article .mission-title').click()")
        if browser.evaluate("document.querySelectorAll('#dossier .team-chip').length") != 6:
            raise RuntimeError('M3 dossier must show all six team members')
        entries = browser.evaluate("document.querySelector('#dossier .history').innerText")
        for text in ('Spawned workers A and B', 'A integrated; waiting on B',
                     'A+B integrated; reviewer and runner running', 'Suite green; waiting for reviewer',
                     'Ready-to-push'):
            if text not in entries:
                raise RuntimeError('Missing handoff: ' + text)
        browser.call('Emulation.setDeviceMetricsOverride', {
            'width': 1100, 'height': 1100, 'deviceScaleFactor': 1, 'mobile': False})
        browser.evaluate("document.querySelector('#dossier .team').previousElementSibling.scrollIntoView()")
        capture('web-dossier.png', '#dossier', height=1100)
        browser.evaluate("document.querySelector('[data-person=codex-demo-studio-worker-m3]').click()")
        filtered = browser.evaluate("document.querySelector('#dossier .history').innerText")
        if 'Worker A: checklist ready' not in filtered or 'Worker A: integration checks passed' not in filtered or 'Worker B:' in filtered:
            raise RuntimeError('Worker A filter did not isolate both Worker A entries')
        browser.evaluate("document.querySelector('#dossier .team').previousElementSibling.scrollIntoView()")
        capture('web-dossier-worker.png', '#dossier', height=680)
        browser.evaluate("document.querySelector('#close-dossier').click(); document.querySelector('.legend').open=true")
        capture('web-legend.png', 'header', height=820)

    def layout(self, main_command):
        # The user's look, with the real tmux-agents bindings, borders and chip line.
        conf = self.scratch / 'demo.conf'
        conf.write_text(f'%hidden TMUX_AGENTS_BIN="{ROOT}/bin"\nsource-file "{ROOT}/tmux/tmux-agents.conf"\n' + STYLE)
        self.tmux('source-file', str(conf))
        (self.scratch / 'prompt.fish').write_text(FISH)
        fish = 'exec fish --no-config -C ' + shlex.quote('source ' + shlex.quote(str(self.scratch / 'prompt.fish')))
        studio = self.scratch / 'demo-studio'
        studio.mkdir(exist_ok=True)
        width, height = WINDOW
        self.tmux('new-session', '-d', '-s', 'work', '-n', 'home', '-x', str(width), '-y', str(height),
                  '-c', str(self.scratch), fish)
        self.tmux('new-window', '-d', '-t', 'work:', '-n', 'demo-trails', '-c', str(self.scratch), fish)
        main = self.tmux('new-window', '-t', 'work:', '-n', 'demo-studio', '-P', '-F', '#{pane_id}',
                         '-c', str(studio), main_command)
        board = self.tmux('split-window', '-h', '-l', '45%', '-t', main, '-P', '-F', '#{pane_id}', '-c', str(studio),
                          'exec ' + shlex.quote(str(ROOT / 'bin/tmux-agents')) + ' board --watch')
        self.tmux('split-window', '-v', '-l', '40%', '-t', board, '-c', str(studio), fish)
        self.tmux('select-pane', '-t', main)
        # Per window: a global manual window-size crashes tmux 3.5a on new-window.
        self.tmux('set', '-w', '-t', main, 'window-size', 'manual')
        self.tmux('resize-window', '-t', main, '-x', str(width), '-y', str(height))
        return main

    def finish_layout(self, main):
        interface = self.pane('interface-m3')
        subprocess.run([str(ROOT / 'bin/tmux-connect'), '--from', main, interface], env=self.env, check=True,
                       stdout=subprocess.DEVNULL)
        subprocess.run([str(ROOT / 'bin/tmux-agents'), '--chip-layout', 'on'], env=self.env, check=True)
        wait_for(lambda: self.tmux('show', '-gv', 'status') == '2', 'chip line')

    def pane(self, suffix):
        for line in self.tmux('list-panes', '-a', '-F', '#{pane_id} #{@agent}').splitlines():
            pane, _, name = line.partition(' ')
            if name.endswith('-' + suffix):
                return pane
        raise RuntimeError('No demo agent ' + suffix)

    def record(self, output):
        studio = self.scratch / 'demo-studio'
        studio.mkdir()
        for name, text in PROJECT.items():
            (studio / name).write_text(text)
        git = ['git', '-c', 'user.name=demo', '-c', 'user.email=demo@example.com']
        subprocess.run(['git', 'init', '-q', '-b', 'main'], cwd=studio, check=True)
        subprocess.run([*git, 'add', '.'], cwd=studio, check=True)
        subprocess.run([*git, 'commit', '-qm', 'Initial settings page'], cwd=studio, check=True)
        for key, value in (('PATH', str(ROOT / 'bin') + ':' + os.environ['PATH']), ('COLORTERM', 'truecolor')):
            self.env[key] = value
            self.tmux('set-environment', '-g', key, value)
        main = self.layout('exec ' + os.environ.get('RELEASE_DEMO_CLAUDE', 'claude --append-system-prompt '
                                                     + shlex.quote('Recorded English demo: reply in English only.')))
        self.build_scene(main)
        self.finish_layout(main)
        known = set(self.tmux('list-panes', '-a', '-F', '#{pane_id}').splitlines())
        threading.Thread(target=self.send_progress, args=(known,), daemon=True).start()
        trigger = output / 'capture-now'
        print('Attach from a plain terminal tab (not inside tmux):\n'
              f'  env -u TMUX tmux -L {self.socket} attach -t work\n'
              f'Then: touch {trigger}', flush=True)
        deadline = time.monotonic() + 3600
        while not trigger.exists():
            if time.monotonic() > deadline:
                raise RuntimeError('No capture within an hour')
            time.sleep(.5)
        raw = self.tmux('capture-pane', '-e', '-p', '-t', main)
        require_colour(raw)
        clean = scrub(raw, self.scratch)
        problems = leaks(clean)
        if problems:
            (output / 'demo-chat.raw.ansi').write_text(raw)
            raise RuntimeError('Fixture would leak private text:\n' + '\n'.join(problems))
        FIXTURE.parent.mkdir(exist_ok=True)
        FIXTURE.write_text(clean + '\n')
        print('Wrote ' + str(FIXTURE.relative_to(ROOT)), flush=True)

    def send_progress(self, known):
        # Turn 2 of the recording: the new worker's progress arrives on its own.
        def worker():
            for line in self.tmux('list-panes', '-a', '-F', '#{pane_id} #{@agent} #{@mission}').splitlines():
                fields = line.split()
                if fields[0] not in known and len(fields) == 3 and '-worker-' in fields[1]:
                    return fields[1:]
        try:
            name, mission = wait_for(worker, 'a spawned worker', 3600)
            time.sleep(20)
            subprocess.run([str(ROOT / 'bin/tmux-agents'), 'mission', 'log', mission, NOTICE,
                            '--kind', 'progress', '--from', name], env=self.env, check=True, cwd=self.scratch / 'demo-studio')
            subprocess.run([str(ROOT / 'bin/tmux-ask'), '--from', name, '--notice', MAIN, NOTICE],
                           env=self.env, check=True, cwd=self.scratch / 'demo-studio')
            print(f'Sent the progress notice from {name}', flush=True)
        except Exception as error:  # Shown to the user, who can still finish the turns.
            print('Progress notice failed: ' + str(error), flush=True)

    def window(self, output):
        lines = FIXTURE.read_text().rstrip('\n').split('\n')
        replay = self.scratch / 'chat.ansi'
        replay.write_text('\x1b[?25l' + '\r\n'.join(lines))
        main = self.layout('cat ' + shlex.quote(str(replay)) + '; exec sleep 86400')
        size = self.tmux('display', '-p', '-t', main, '#{pane_width}x#{pane_height}')
        # capture-pane drops trailing blank rows, so only a taller fixture is wrong.
        if len(lines) > int(size.split('x')[1]):
            raise RuntimeError(f'Fixture has {len(lines)} rows but the chat pane is {size}: re-record it')
        self.build_scene(main)
        self.window_scene()
        self.finish_layout(main)
        # A second private server attaches to the first, so tmux itself draws
        # borders, headers and both status lines into one capturable pane.
        outer = self.socket + '-outer'
        width, height = WINDOW
        attach = 'exec env -u TMUX tmux -L ' + shlex.quote(self.socket) + ' attach -t work'
        try:
            subprocess.run(['tmux', '-L', outer, '-f', '/dev/null', 'new-session', '-d', '-x', str(width),
                            '-y', str(height + 2), attach], env=self.env, check=True)
            subprocess.run(['tmux', '-L', outer, 'set', '-g', 'status', 'off'], env=self.env, check=True)
            def frame():
                capture = subprocess.check_output(['tmux', '-L', outer, 'capture-pane', '-e', '-p'],
                                                  env=self.env, text=True)
                plain = re.sub(r'\x1b\[[0-9;]*m', '', capture)
                ready = all(text in plain for text in ('q quit', MAIN, 'demo-studio', '$ '))
                return capture if ready and len(capture.splitlines()) >= height + 2 else None
            wait_for(frame, 'composed window')
            time.sleep(1.5)  # One more chip and board refresh.
            capture = wait_for(frame, 'composed window')
        finally:
            subprocess.run(['tmux', '-L', outer, 'kill-server'], stdout=subprocess.DEVNULL,
                           stderr=subprocess.DEVNULL, check=False)
        require_colour(capture)
        (output / 'window.ansi').write_text(capture)
        page = self.scratch / 'window.html'
        page.write_text(window_html(capture, 'demo-studio'))
        with tempfile.TemporaryDirectory(dir=self.scratch, prefix='web-') as chrome:
            browser = shots.Chrome(chrome)
            try:
                browser.open(page.as_uri(), 1800, 1200)
                browser.call('Emulation.setDeviceMetricsOverride', {
                    'width': 1800, 'height': 1200, 'deviceScaleFactor': 2, 'mobile': False})
                browser.capture(output / 'window.png', '#shot')
            finally:
                browser.close()

    def window_scene(self):
        # Keep the recorded idle M2 designer alongside the new demo workers.
        self.agent('demo-studio', 'designer-m2', 'idle', 'Two navigation options ready', self.pane('main'), 'M2', 'claude')
        # What the recorded chat did: M4 and its worker, plus the worker's progress note.
        self.agent('demo-studio', 'worker-m4', 'working', 'Adding theme tokens', self.pane('main'), 'M4')
        self.mission('demo-studio', 'M4', 'Dark mode toggle on settings page', 'active', MAIN, 1, [
            (3, MAIN, 'progress', 'spawned codex-demo-studio-worker-m4 (worker)'),
            (1, 'codex-demo-studio-worker-m4', 'progress', NOTICE)])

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


def scrub(capture, scratch):
    home = str(Path.home())
    for path in sorted({str(scratch), os.path.realpath(scratch)}, key=len, reverse=True):
        capture = capture.replace(path, '~')
    capture = capture.replace(home, '~').replace('/…~', '~')
    for word, demo in ((getpass.getuser(), 'demo'), (socket.gethostname().split('.')[0], 'studio')):
        # Whole words only: a short hostname also hides inside ordinary words.
        capture = re.sub(r'\b' + re.escape(word) + r'\b', demo, capture, flags=re.IGNORECASE)
    return capture


def leaks(capture):
    plain = re.sub(r'\x1b\[[0-9;]*m', '', capture)
    words = ['/Users/', '/private/', '/var/folders', '/tmp/', getpass.getuser(),
             socket.gethostname().split('.')[0], 'clooney', 'release-demo-']
    projects = Path.home() / 'Source/Projects'
    if projects.is_dir():
        words += [p.name for p in projects.iterdir() if len(p.name) >= 6 and not p.name.startswith('tmux-agents')]
    return [f'{n}: {line.strip()}' for n, line in enumerate(plain.splitlines(), 1) for word in words
            if re.search(edge(word[0]) + re.escape(word.lower()) + edge(word[-1]), line.lower())]


def edge(char):
    return r'\b' if char.isalnum() else ''


def window_html(capture, title):
    """Render a tmux client capture cell by cell, framed as a macOS terminal window."""
    fg, bg = '#c0caf5', '#24283b'
    rows, style = [], {}
    def css():
        colour, back = style.get('fg', fg), style.get('bg')
        if style.get('reverse'):
            colour, back = back or bg, colour
        parts = ['color:' + colour] + (['background:' + back] if back else [])
        parts += [rule for key, rule in (('bold', 'font-weight:bold'), ('dim', 'opacity:.55'),
                                         ('italic', 'font-style:italic'), ('underline', 'text-decoration:underline'))
                  if style.get(key)]
        return ';'.join(parts)
    for line in capture.split('\n'):
        out = []
        for part in re.split(r'(\x1b\[[0-9;]*m)', line):
            if part.startswith('\x1b['):
                codes = [int(x or 0) for x in part[2:-1].split(';')]
                while codes:
                    code = codes.pop(0)
                    flag = {1: ('bold', 1), 2: ('dim', 1), 3: ('italic', 1), 4: ('underline', 1), 7: ('reverse', 1),
                            23: ('italic', 0), 24: ('underline', 0), 27: ('reverse', 0)}.get(code)
                    if code == 0:
                        style.clear()
                    elif flag:
                        style[flag[0]] = flag[1]
                    elif code == 22:
                        style.pop('bold', None)
                        style.pop('dim', None)
                    elif 30 <= code <= 37 or 90 <= code <= 97:
                        style['fg'] = shots.color(code - 30 if code < 90 else code - 82)
                    elif 40 <= code <= 47 or 100 <= code <= 107:
                        style['bg'] = shots.color(code - 40 if code < 100 else code - 92)
                    elif code in (39, 49):
                        style.pop('fg' if code == 39 else 'bg', None)
                    elif code in (38, 48) and codes:
                        key, mode = ('fg' if code == 38 else 'bg'), codes.pop(0)
                        if mode == 5 and codes:
                            style[key] = shots.color(codes.pop(0))
                        elif mode == 2 and len(codes) >= 3:
                            style[key] = '#%02x%02x%02x' % tuple(codes[:3])
                            del codes[:3]
                continue
            if not part:
                continue
            # Pin every non-ASCII glyph to its cell width so borders stay aligned.
            text = ''.join(html.escape(ch) if ord(ch) < 128 else
                           '<b class="c%d">%s</b>' % (2 if unicodedata.east_asian_width(ch) in 'WF' else 1,
                                                      html.escape(ch)) for ch in part)
            out.append(f'<span style="{css()}">{text}</span>')
        rows.append(''.join(out))
    width = WINDOW[0]
    dots = ''.join(f'<i style="background:{c}"></i>' for c in ('#ff5f57', '#febc2e', '#28c840'))
    return f"""<!doctype html><meta charset="utf-8"><style>
body{{margin:0;background:#000}}#shot{{display:inline-block;padding:48px}}
.win{{background:{bg};border-radius:12px;border:1px solid #4a4e5e;box-shadow:0 20px 60px #000c;overflow:hidden}}
.bar{{display:flex;align-items:center;gap:8px;height:30px;padding:0 12px;color:#c0caf5;font:600 14px -apple-system,sans-serif}}
.bar i{{width:12px;height:12px;border-radius:50%}}.bar span{{margin-left:12px}}
pre{{margin:0;padding:0 8px 10px;width:{width}ch;color:{fg};font:14px/1.32 Menlo,monospace;white-space:pre}}
b{{display:inline-block;font-weight:inherit;text-align:center;overflow:visible}}.c1{{width:1ch}}.c2{{width:2ch}}
</style><div id="shot"><div class="win"><div class="bar">{dots}<span>{html.escape(title)}</span></div><pre>{chr(10).join(rows)}</pre></div></div>"""


def main():
    if sys.argv[1:] == ['--readme-set']:
        scratch = Path(tempfile.mkdtemp(prefix='release-demo-'))
        demo = Demo(scratch)
        try:
            demo.start()
            demo.readme_set(config=os.environ.get('README_SET_CONFIG', str(Path.home() / '.tmux.conf')),
                            shell=os.environ.get('README_SET_SHELL', os.environ.get('SHELL', '/bin/sh')))
        except BaseException:
            demo.close()
            import shutil
            shutil.rmtree(scratch)
            raise
        print('Attach from a plain terminal tab:\n'
              f'  env -u TMUX tmux -L {demo.socket} attach -t work\n'
              'Detach with prefix + d. When finished, clean up:\n'
              f'  tmux -L {demo.socket} kill-server\n'
              f'  rm -rf {shlex.quote(str(scratch))}', flush=True)
        return
    mode = sys.argv[1] if sys.argv[1:2] in (['--window'], ['--record']) else ''
    output = Path(sys.argv[2 if mode else 1]).resolve()
    if not any(output.is_relative_to(Path(p).resolve()) for p in (tempfile.gettempdir(), '/tmp')):
        raise SystemExit('Keep release outputs under TMPDIR or /tmp')
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='release-demo-') as scratch:
        demo = Demo(Path(scratch))
        try:
            demo.start()
            if mode == '--record':
                demo.record(output)
            elif mode == '--window':
                demo.window(output)
            else:
                demo.build_scene()
                demo.capture(output)
        finally:
            demo.close()
    print('Captured and cleaned up: ' + str(output))


if __name__ == '__main__':
    main()
