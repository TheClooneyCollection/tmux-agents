"""Project rows, chain arguments and profile catalog. Never evaluate config text."""
from __future__ import annotations

import errno
import fcntl
import os
import re
import sys
from pathlib import Path
from typing import TypedDict, NamedTuple, Optional, NoReturn

from tmux_agents_core import ID, replace


def fail(message: str, code: int = 255) -> NoReturn:
    print(message, file=sys.stderr)
    raise SystemExit(code)


def canonical(path: str) -> str:
    if path == '~' or path.startswith('~/'):
        path = os.environ['HOME'] + path[1:]
    # Cwd::abs_path permits a missing final component only.
    if not os.path.isdir(os.path.dirname(path) or '.'):
        return path
    return os.path.realpath(path)


def short(path: str, home: Optional[str] = None) -> str:
    home = home or os.environ['HOME']
    return '~' + path[len(home):] if path == home or path.startswith(home + '/') else path


def quote(value: str) -> str:
    if re.fullmatch(r'[a-zA-Z0-9_~./=:-]+', value):
        return value
    return "'" + value.replace("'", "'\\''") + "'"


def render(tokens: list[str], comment: str = '') -> str:
    return ' '.join(map(quote, tokens)) + (' ' + comment if comment else '') + '\n'


class Project(NamedTuple):
    directory: str
    name: str
    shell: int
    resume: str
    command: str
    named: int
    line: int
    tokens: list[str]
    comment: str

    def record(self) -> str:
        return '\0'.join(map(str, self[:6])) + '\0'

    @property
    def key(self) -> str:
        return self.directory + '\0' + self.name


# Text::ParseWords removes backslashes before any double-quoted character.
# shlex differs there and drops comments adjacent to an unquoted word.
PART = re.compile(r"""[^\s#'"\\]+|'[^']*'|"(?:\\.|[^"\\])*"|\\.|\s+|#.*""", re.ASCII)
NATIVE = re.compile(r'(?:claude(?:\s+--resume\s+([a-zA-Z0-9-]+))?|codex(?:\s+resume\s+([a-zA-Z0-9-]+))?)\s*', re.ASCII)


def words(line: str, location: str) -> tuple[list[str], str]:
    tokens: list[str] = []
    parts: list[str] = []
    comment = ''
    pos = 0
    while pos < len(line):
        match = PART.match(line, pos)
        if not match:
            fail(f'{location}: malformed quoting; config unchanged')
        part = match[0]
        pos = match.end()
        if part.startswith('#'):
            comment = part.removesuffix('\r') if line.endswith('\r\n') else part
            break
        if part[0] in ' \t\r\n\v\f':
            if parts:
                tokens.append(''.join(parts))
                parts.clear()
        elif part.startswith('"'):
            parts.append(re.sub(r'\\(.)', r'\1', part[1:-1]))
        elif part.startswith("'"):
            parts.append(part[1:-1])
        else:
            parts.append(part.removeprefix('\\'))
    if parts:
        tokens.append(''.join(parts))
    return tokens, comment


def parse_projects(lines: list[str], source: str) -> list[Project]:
    rows = []
    for index, line in enumerate(lines):
        location = f'{source}:{index + 1}'
        tokens, comment = words(line, location)
        if not tokens:
            continue
        directory = canonical(tokens[0])
        name = os.path.basename(directory.rstrip('/')) or 'root'
        shell = named = 0
        command = resume = ''
        for field in tokens[1:]:
            key, sep, value = field.partition('=')
            if key == 'name' and value:
                name, named = value, 1
            elif field == 'shell':
                shell = 1
            elif key == 'command' and sep:
                shell, command = 1, value
            elif key == 'resume' and sep:
                resume = value
            elif field != 'role=main':
                print(f"{location}: unknown field '{field}'; ignored", file=sys.stderr)
        native = NATIVE.fullmatch(command)
        if native:
            resume = resume or native[1] or native[2] or ''
            command, shell = '', 0
            tokens = [t for t in tokens if t not in ('shell', 'role=main')
                      and not t.startswith(('command=', 'resume='))]
            tokens.append('role=main')
            if resume:
                tokens.append('resume=' + resume)
        rows.append(Project(directory, name, shell, resume, command, named, index, tokens, comment))
    return rows


def edit(mode: str, lines: list[str], rows: list[Project], args: list[str]) -> None:
    if mode in ('add', 'save'):
        position = len(lines)
        if mode == 'save':
            # With no DIR the old abs_path call resolved the working directory.
            directory = canonical(args[0] if args else '.')
            if any(row.directory == directory for row in rows):
                raise SystemExit(0)
            tokens = [short(directory, canonical(os.environ['HOME']))]
        else:
            if not args or not args[0]:
                fail('usage: main-sequence add DIR [name=NAME] [shell] [command=CMD] [resume=ID] [--at N]')
            tokens = [args[0]]
            at = None
            fields = iter(args[1:])
            for field in fields:
                if field == '--at':
                    at = next(fields, None)
                    if at is None:
                        fail('--at requires a position')
                elif field in ('shell', 'role=main') or re.fullmatch('(name|resume|command)=.+', field, re.S):
                    tokens.append(field)
                else:
                    fail(f"unknown project field '{field}'")
            if any(re.search(r'[\r\n]', t) for t in tokens):
                fail('project fields cannot contain newlines')
            if at is not None:
                if not re.fullmatch('[1-9][0-9]*', at) or len(at) > len(str(len(rows)+1)) or int(at) > len(rows)+1:
                    fail(f'--at must be a project position from 1 to {len(rows)+1}')
                if int(at) <= len(rows):
                    position = rows[int(at)-1].line
        if position and not lines[position-1].endswith('\n'):
            lines[position-1] += '\n'
        lines.insert(position, render(tokens))
        if mode == 'add':
            print(lines[position], end='')
        return
    if mode not in ('set', 'unset'):
        fail(f"unknown project config operation '{mode}'")
    pattern = '(resume|command)' + ('=.+' if mode == 'set' else '')
    if len(args) != 2 or not re.fullmatch(pattern, args[1], re.S):
        fail('usage: main-sequence set DIR|NAME resume=ID|command=CMD | unset DIR|NAME resume|command')
    selector, field = args
    if field.startswith('command=') and re.search(r'[\r\n]', field):
        fail('project fields cannot contain newlines')
    directory = canonical(selector)
    matches = [r for r in rows if r.directory == directory or r.name == selector]
    if not matches:
        fail(f"no project matches '{selector}'", 1)
    if len(matches) > 1:
        print(f"ambiguous project '{selector}'; choose a unique name:", file=sys.stderr)
        for row in matches:
            line = lines[row.line].removesuffix('\n')
            print(f'  line {row.line+1}: {line}', file=sys.stderr)
        raise SystemExit(1)
    row = matches[0]
    prefix = field.partition('=')[0] + '='
    tokens = row.tokens[:1] + [t for t in row.tokens[1:] if not t.startswith(prefix)]
    if mode == 'set':
        tokens.append(field)
    indent = re.findall(r'^\s*', lines[row.line], re.ASCII)[0]
    lines[row.line] = indent + render(tokens, row.comment)
    print(lines[row.line], end='')


Pane = dict[str, str]


def tmux(error: str, *args: str) -> str:
    import subprocess
    result = subprocess.run(['tmux', *args], stdout=subprocess.PIPE)
    if result.returncode:
        fail(error, result.returncode if result.returncode > 0 else 255)
    return os.fsdecode(result.stdout).removesuffix('\n')


def windows(session: str, diff: bool) -> list[list[Pane]]:
    fields = 'window_id window_index window_name pane_id pane_current_path @role @agent_id '.split()
    fields += ('@main_sequence_pane @main_sequence_command pane_dead' if diff else
               '@main_sequence_owner @main_sequence_pane @main_sequence_shell @main_sequence_command @main_sequence_resume').split()
    fmt = '\t'.join('#{' + key + '}' for key in fields)
    output = tmux('main-sequence diff: cannot read panes' if diff else 'tmux snapshot failed; config unchanged',
                  'list-panes', '-s', '-t', session, '-F', fmt)
    grouped: dict[str, list[Pane]] = {}
    for line in output.split('\n') if output else []:
        values = line.split('\t')
        if len(values) != len(fields):
            if diff:
                fail('main-sequence diff: invalid pane fields')
            fail(f'invalid live window fields ({len(values)}, {os.fsencode(line).hex()}); config unchanged')
        grouped.setdefault(values[0], []).append(dict(zip(fields, values)))
    return list(grouped.values())


def representative(panes: list[Pane], mains: list[Pane]) -> Pane:
    return mains[0] if mains else next((p for p in panes if p['pane_id'] == p['@main_sequence_pane']), panes[0])


def conversation(sessions: str, pane: Pane, keep_empty: bool) -> dict[str, str]:
    agent = pane['@agent_id']
    if not ID.fullmatch(agent):
        return {}
    try:
        data = os.fsdecode((Path(sessions) / agent).read_bytes())
    except OSError:
        return {}
    return {'record': '1', **{k: v for k, sep, v in (s.partition('=') for s in data.split('\n'))
                              if sep and k in ('id', 'turns') and (v or keep_empty)}}


def encode_json(value: object) -> str:
    import json
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(',', ':'))


def snapshot(lines: list[str], rows: list[Project], session: str, sessions: str) -> list[str]:
    import json
    groups = windows(session, False)
    if not groups:
        fail('empty live snapshot; config unchanged')
    history = tmux('session history unavailable; config unchanged', 'show-option', '-qv', '-t', session, '@main_sequence_seen')
    try:
        seen = json.loads(history or '{}')
    except ValueError:
        seen = None
    if not isinstance(seen, dict):
        fail('invalid session history; config unchanged')
    keys = []
    live = {}
    by_id = {}
    for panes in groups:
        window = panes[0]['window_id']
        error = 'window disappeared during snapshot; config unchanged'
        if panes[0]['@main_sequence_owner'] != session:
            tmux(error, 'set-option', '-w', '-t', window, '@main_sequence_owner', session)
        p = representative(panes, [v for v in panes if v['@role'] == 'main'])
        directory = canonical(p['pane_current_path'])
        key = directory + '\0' + p['window_name']
        keys.append(key)
        seen[key] = window
        by_id[window] = key
        old = next((r for r in rows if r.key == key), None)
        shell = p['@main_sequence_shell'] or str(old.shell if old else 1)
        if p['@role'] == 'main':
            shell = '0'
        plain = shell != '0'
        command = p['@main_sequence_command'] or (old.command if old and plain else '')
        resume = p['@main_sequence_resume'] or (old.resume if old else '')
        if not plain:
            resume = conversation(sessions, p, False).get('id', resume)
        metadata = {'@main_sequence_command': command if plain else '', '@main_sequence_pane': p['pane_id'],
                    '@main_sequence_resume': '' if plain else resume, '@main_sequence_shell': shell}
        for option, value in metadata.items():
            if p[option] != value:
                tmux(error, 'set-option', '-w', '-t', window, option, value)
        tokens = [short(directory), 'name=' + p['window_name']]
        if plain:
            tokens.append('command=' + command if command else 'shell')
        else:
            tokens.append('role=main')
            if resume:
                tokens.append('resume=' + resume)
        if any(re.search(r'[\r\n\t]', t) for t in tokens):
            fail('project fields cannot contain control characters')
        live[key] = render(tokens, old.comment if old else '')

    # Unopened projects follow their preceding surviving window, even after a rename.
    saved = [line for line in lines if re.match(r'^\s*(?:#|$)', line, re.ASCII)]
    pending: dict[str, list[str]] = {}
    anchor = ''
    for row in rows:
        if row.key in live:
            anchor = row.key
        elif seen.get(row.key):
            anchor = by_id.get(str(seen[row.key]), anchor)
        else:
            pending.setdefault(anchor, []).append(lines[row.line].removesuffix('\n') + '\n')
    saved.extend(pending.get('', []))
    for key in keys:
        saved.append(live[key])
        saved.extend(pending.get(key, []))
    updated = encode_json(seen)
    if updated != history:
        tmux('cannot retain session history; config unchanged', 'set-option', '-t', session, '@main_sequence_seen', updated)
    return saved


class Window(NamedTuple):
    name: str
    dir: str
    window_index: int
    position: int
    main_count: int
    resume: str
    turns: str
    record: int
    command: str

    def as_dict(self) -> dict[str, object]:
        result = self._asdict()
        result['index'] = result.pop('window_index')
        return result


class Difference(TypedDict):
    name: str
    directory: str
    index: Optional[int]
    config_position: Optional[int]
    live: Optional[dict[str, object]]
    config: Optional[dict[str, object]]
    match: bool
    issues: list[str]
    notes: list[str]
    hint: Optional[str]


def live_windows(group: str, sessions: str) -> list[Window]:
    sessions_text = tmux('main-sequence diff: cannot read sessions', 'list-sessions', '-F',
                         '#{session_id}|#{session_name}|#{session_group}')
    base = member = ''
    for line in sessions_text.split('\n'):
        sid, name, g = (line.split('|') + ['', ''])[:3]
        if name == group:
            base = sid
        if g == group and not member:
            member = sid
    if not (base or member):
        fail(f"main-sequence diff: no live session group '{group}'")
    live: list[Window] = []
    for panes in sorted(windows(base or member, True), key=lambda ps: int(ps[0]['window_index'])):
        mains = [p for p in panes if p['@role'] == 'main' and p['@agent_id'] and p['pane_dead'] != '1']
        p = representative(panes, mains)
        rec = conversation(sessions, p, True) if mains else {}
        live.append(Window(p['window_name'], canonical(p['pane_current_path']), int(p['window_index']),
                           len(live)+1, len(mains), rec.get('id', ''), rec.get('turns', ''),
                           int(bool(rec)), p['@main_sequence_command']))
    return live


def compare(c: Project, position: int, w: Optional[Window]) -> Difference:
    issues = []
    notes = []
    hint = None
    if not w:
        issues.append('missing live window')
    else:
        if position != w.position:
            issues.append(f'order: config {position}, live {w.position}')
        if c.name != w.name:
            issues.append(f'name: config {c.name}, live {w.name}')
        if c.directory != w.dir:
            issues.append(f'directory: config {short(c.directory)}, live {short(w.dir)}')
        if c.shell:
            notes.append('command=' + c.command if c.command else 'shell')
            if c.resume:
                notes.append('resume ignored (plain window)')
            if w.main_count:
                issues.append('role: config plain window, live main')
            if c.command != w.command:
                issues.append(f"command: config {c.command or 'none'}, live {w.command or 'unknown'}")
        else:
            if not w.main_count:
                issues.append('role=main missing (shell/command window)')
            if w.main_count > 1:
                issues.append('multiple live main agents')
            unknown = ('unknown (no main)' if not w.main_count else 'unknown (no record)' if not w.record
                       else 'unknown (no turn yet)' if w.turns == '0' else 'unknown (record has no id)')
            if not w.resume or c.resume != w.resume:
                issues.append(f"resume: config {c.resume or 'none'}, live {w.resume or unknown}")
                if w.resume:
                    hint = f'tmux-agents main-sequence set {quote(c.name)} resume={quote(w.resume)}'
            else:
                notes.append('resume ok')
    config = dict(name=c.name, dir=c.directory, shell=c.shell, command=c.command, resume=c.resume)
    return dict(name=c.name, directory=c.directory, index=w.window_index if w else None, config_position=position,
                live=w.as_dict() if w else None, config=config, match=not issues, issues=issues, notes=notes, hint=hint)


def diff(rows: list[Project], source: str, group: str, sessions: str, json_output: bool) -> NoReturn:
    remaining = live_windows(group, sessions)
    results = []
    for position, c in enumerate(rows, 1):
        window = next((w for w in remaining if w.name == c.name), None)
        if not window:
            same = [w for w in remaining if w.dir == c.directory]
            if len(same) == 1 and not any(r.name == same[0].name for r in rows):
                window = same[0]
        if window:
            remaining.remove(window)
        results.append(compare(c, position, window))
    for w in remaining:
        results.append(dict(name=w.name, directory=w.dir, index=w.window_index, config_position=None, live=w.as_dict(),
                            config=None, match=False, issues=['not in config'], notes=[], hint=None))
    results.sort(key=lambda r: r['index'] if r['index'] is not None else 10**12)
    matches = sum(bool(r['match']) for r in results)
    different = len(results) - matches
    if json_output:
        print(encode_json(dict(session=group, config=source, rows=results, match=matches, differ=different)))
    else:
        names = [os.fsencode(r['name']) for r in results]
        dirs = [os.fsencode(short(r['directory'])) for r in results]
        nw, dw = max(map(len, names), default=0), max(map(len, dirs), default=0)
        for r, name, directory in zip(results, names, dirs):
            mark = '✓' if r['match'] else '✗'
            index = '-' if r['index'] is None else str(r['index'])
            messages = r['issues'] + r['notes']
            if r['hint']:
                messages.append('fix: ' + str(r['hint']))
            print(f'{mark} {index:>3} {os.fsdecode(name.ljust(nw))}  {os.fsdecode(directory.ljust(dw))}  ' + '; '.join(messages))
        print(f'{matches} match, {different} differ')
    raise SystemExit(int(bool(different)))


def project(args: list[str]) -> None:
    if len(args) < 3:
        fail('project config: missing arguments')
    mode, source, target, *args = args
    path = Path(target)
    if mode not in ('list', 'records', 'diff'):
        path.parent.mkdir(parents=True, exist_ok=True)
        # Keep the original blocking lock across read, snapshot and publication.
        with open(target + '.lock', 'ab') as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            project_operation(mode, target if path.is_file() else source, path, args)
    else:
        project_operation(mode, source, path, args)


def project_operation(mode: str, source: str, path: Path, args: list[str]) -> None:
    src = Path(source)
    exists = src.is_file()
    original = os.fsdecode(src.read_bytes()) if exists else ''
    lines = re.findall(r'[^\n]*\n|[^\n]+$', original)
    rows = parse_projects(lines, source)
    if mode == 'list':
        if args:
            fail('usage: main-sequence list', 255 if exists else 2)
        print(original, end='')
        return
    if mode == 'records':
        for row in rows:
            print(row.record(), end='')
        return
    if mode == 'diff':
        diff(rows, source, args[0], args[1], len(args) > 2)
    if mode == 'live':
        if len(args) < 2:
            fail('live snapshot requires session and records directory')
        lines = snapshot(lines, rows, args[0], args[1])
        if path.is_file() and ''.join(lines) == original:
            return
    else:
        try:
            edit(mode, lines, rows, args)
        except SystemExit as error:
            # Perl die inherits ENOENT when there was no source file.
            if not exists and error.code == 255:
                raise SystemExit(errno.ENOENT) from None
            raise
    replace(path, os.fsencode(''.join(lines)), mode=src.stat().st_mode & 0o777 if exists else None)


ROLES = 'main designer interface worker reviewer runner researcher'.split()
PROFILE = re.compile('[A-Za-z0-9][A-Za-z0-9._-]*')


def profile_error(message: str, code: int = 255) -> NoReturn:
    fail('chain-profile: ' + message, code)


def profile_name(value: str) -> str:
    if not PROFILE.fullmatch(value):
        profile_error('invalid profile name')
    return value


def profile_rows(data: bytes) -> bytes:
    if re.search(rb'[\x00-\x08\x0b-\x1f\x7f]', data):
        profile_error('control byte in definition')
    rows = {}
    text = os.fsdecode(data).removesuffix('\n')
    for line in text.split('\n') if text else []:
        fields = line.split('\t')
        if len(fields) != 3:
            profile_error('each row needs exactly three tab-separated fields')
        role, agent, args = fields
        if role == 'secondary':
            role = 'interface'
        if role not in ROLES:
            profile_error(f"unknown role '{role}'")
        if role in rows:
            profile_error(f"duplicate role '{role}'")
        if not agent:
            profile_error(f'empty agent for {role}')
        if args == 'none':
            args = ''
        rows[role] = f'{role}\t{agent}\t{args}\n'
    for role in ROLES:
        if role not in rows:
            profile_error(f"missing role '{role}'")
    return os.fsencode(''.join(rows[r] for r in ROLES))


def read_profile(path: Path) -> bytes:
    try:
        return path.read_bytes()
    except OSError as error:
        profile_error(f'cannot read {path}: {error.strerror}', error.errno or 255)


def validate(rows: bytes) -> None:
    import subprocess
    validator = Path(__file__).with_name('tmux-agents-chain-profile')
    result = subprocess.run([validator, '--validate-rows'], input=rows, stdout=subprocess.DEVNULL)
    if result.returncode:
        profile_error('agent validation failed', result.returncode if result.returncode > 0 else 255)


def catalog(command: str, args: list[str]) -> bytes:
    arity = {'list': 0, 'show': 1, 'select': 1, 'save': 2, 'delete': 1,
             'default': 0, 'default-set': 1, 'default-clear': 0}
    if command not in arity:
        profile_error('unknown catalog command')
    if len(args) != arity[command] and not (command == 'select' and not args):
        profile_error('wrong number of arguments')
    name = profile_name(args[0]) if args else ''
    writing = command in ('save', 'delete', 'default-set', 'default-clear')
    config = os.environ.get('XDG_CONFIG_HOME')
    if not config:
        if 'HOME' not in os.environ:
            profile_error('HOME is unset')
        config = os.environ['HOME'] + '/.config'
    directory = Path(config) / 'tmux-agents/chain-profiles'
    data = b''
    if command == 'save':
        data = profile_rows(sys.stdin.buffer.read() if args[1] == '-' else read_profile(Path(args[1])))
    if writing:
        directory.mkdir(parents=True, exist_ok=True)
    elif not directory.is_dir():
        if command in ('list', 'default') or (command == 'select' and not name):
            return b''
        profile_error('profile does not exist', 2)
    # Readers lock the same stable directory inode without creating files.
    fd = os.open(directory, os.O_RDONLY)
    try:
        fcntl.flock(fd, fcntl.LOCK_EX if writing else fcntl.LOCK_SH)
        return transaction(directory, command, name, data)
    finally:
        os.close(fd)


def transaction(directory: Path, command: str, name: str, data: bytes) -> bytes:
    # The old Perl CLI returned the errno left by opening a directory
    # on macOS, until a subsequent file read reset it.
    lookup_status = errno.ENOTTY if sys.platform == 'darwin' else 255
    names = [p.stem for p in directory.iterdir() if p.suffix == '.tsv' and PROFILE.fullmatch(p.stem)]
    default = directory / 'default'
    if command == 'list':
        return ''.join(n + '\n' for n in sorted(names)).encode()
    if command == 'default-clear':
        if default.exists():
            default.unlink()
        return b''
    if command in ('default', 'delete') or (command == 'select' and not name):
        if command == 'delete' and name not in names:
            profile_error(f"profile '{name}' does not exist", lookup_status)
        current = profile_name(os.fsdecode(read_profile(default)).removesuffix('\n')) if default.exists() else ''
        if command == 'delete':
            if name == current:
                profile_error('cannot delete the default profile; clear or change the default first')
            (directory / (name + '.tsv')).unlink()
            return b''
        if not current:
            return b''
        if command == 'default':
            return (current + '\n').encode()
        name = current
        lookup_status = 255
    path = directory / (name + '.tsv')
    header = (name + '\n').encode()
    if command == 'save':
        for stored in names:
            if stored.lower() == name.lower() and stored != name:
                profile_error(f"case-only collision with '{stored}'", lookup_status)
        validate(data)
        replace(path, data)
    else:
        if name not in names:
            profile_error(f"profile '{name}' does not exist (names are case-sensitive)", lookup_status)
        data = profile_rows(read_profile(path))
        if command == 'show':
            return data
        if command == 'select':
            return header + data
        validate(data)
        replace(default, header)
    return header


def role_name(role: str) -> str:
    if role == 'secondary':
        return 'interface'
    if role not in ROLES:
        raise ValueError(f"unknown chain role '{role}'")
    return role


def parse_chain(action: str, args: list[str]) -> list[str]:
    claim = action == 'role'
    if not claim and args[:1] == ['set']:
        if len(args) < 3:
            raise ValueError('set requires ROLE AGENT [-- ARGS]')
        selected, agent = role_name(args[1]), args[2]
        if not agent:
            raise ValueError('agent must not be empty')
        if len(args) > 3 and args[3] != '--':
            raise ValueError('agent arguments must follow --')
        if any(not a or re.search(r'\s', a) for a in args[4:]):
            raise ValueError('role args are space-separated without quoting; each argument must be nonempty and contain no whitespace')
        if re.search(r'[\t\n\r]', agent):
            raise ValueError('role values must not contain tab, LF or CR')
        return ['set', selected, agent, ' '.join(args[4:]) or 'none']

    role = caller = ''
    flags: set[str] = set()
    overrides = []
    fields = iter(args)
    for arg in fields:
        if arg in ('-h', '--help'):
            return ['help']
        if arg == '--from':
            value = next(fields, '')
            if not value:
                raise ValueError('--from needs a name')
            if caller and not claim:
                raise ValueError('duplicate --from')
            caller = value
        elif claim:
            if arg.startswith('-'):
                raise ValueError('unknown option: ' + arg)
            if role:
                raise ValueError('expected one ROLE')
            role = arg
        elif arg in ('--args', '--sources'):
            if arg in flags:
                raise ValueError('duplicate ' + arg)
            flags.add(arg)
        elif arg.startswith('--') and arg[2:] in ROLES + ['secondary']:
            value = next(fields, '')
            if not value:
                raise ValueError(arg + ' needs an agent')
            overrides.extend([arg, value])
        elif arg in ROLES + ['secondary']:
            if role:
                raise ValueError('select only one chain role')
            role = arg
        else:
            raise ValueError(f"unknown chain role or argument '{arg}'")
    if claim:
        if not role:
            raise ValueError('usage: tmux-agents role ROLE [--from ME]')
        return ['claim', role_name(role), caller]
    return ['query', role, caller, str(int('--sources' in flags)), str(int('--args' in flags)), *overrides]


def process_fields(args: bytes) -> tuple[str, str]:
    """ps flattens argv. Accept only a standalone model and an unambiguous UUID."""
    import base64
    model = re.search(rb'(?:^|\s)(?:--model|-m)(?:=|[ \t]+)([a-zA-Z0-9._:+-]+)(?:\s|$)', args)
    sid = re.search(rb'(?:^|\s)(?:--resume|--session-id|-r)(?:=|[ \t]+)'
                    rb'([0-9a-fA-F]{8}(?:-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12})(?:\s|$)', args)
    encoded = base64.b64encode(b'--model\0' + model[1] + b'\0').decode() if model else ''
    return encoded, sid[1].lower().decode() if sid else ''


def main(action: str, args: list[str]) -> None:
    if action == 'project':
        project(args)
    elif action == 'process':
        print('|'.join(process_fields(sys.stdin.buffer.read())))
    elif action == 'profile':
        sys.stdout.buffer.write(catalog(args[0] if args else '', args[1:]))
    else:
        try:
            parsed = parse_chain(action, args)
        except ValueError as error:
            fail(f'tmux-agents-{action}: {error}', 1)
        # NUL frames preserve empty arguments and embedded newlines in Bash 3.2.
        print('\0'.join(parsed + ['ok', '']), end='')


if __name__ == '__main__':
    # Match os.fsdecode and argv even when the locale selects strict stdout.
    # All stdin consumers already use the binary buffer.
    from io import TextIOWrapper
    for stream in (sys.stdout, sys.stderr):
        if isinstance(stream, TextIOWrapper):
            stream.reconfigure(encoding=sys.getfilesystemencoding(), errors='surrogateescape')
    try:
        main(sys.argv[1], sys.argv[2:])
    except OSError as exc:
        fail(f'{exc.filename}: {exc.strerror}', exc.errno or 255)
