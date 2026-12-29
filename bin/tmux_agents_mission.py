"""Project mission files, helper accounting and dispatch transactions."""
from __future__ import annotations

import argparse
import os
import re
import signal
import subprocess
import sys
from contextlib import ExitStack, contextmanager
from pathlib import Path
from typing import Iterator, NamedTuple, NoReturn, Sequence

from tmux_agents_core import TemporaryRecordError, clean, locked, replace

LOG_KINDS = ('spawn', 'status', 'report', 'request', 'note', 'progress', 'decision', 'decision-request', 'needs-decision', 'handoff', 'done')
STATUSES = ('design', 'plan-ready', 'active', 'needs-decision', 'ready-to-push', 'done')
HERE = Path(__file__).parent
Edits = Sequence[tuple[str, str]]
ID = re.compile(r'M([1-9][0-9]*)(?:-([1-9][0-9]*))?')
SPAWN = re.compile(r'spawned ([^ ]+) \(([^() ]+)\)')


def fail(message: str) -> NoReturn:
    sys.exit('tmux-agents-mission: ' + message)


def output(*args: str, failure: int = 0) -> str:
    result = subprocess.run(args, stdout=subprocess.PIPE)
    if result.returncode:
        sys.exit(failure or result.returncode)
    return os.fsdecode(result.stdout).rstrip('\n')


def shell(script: str, *args: str) -> str:
    return output('bash', '-c', 'set -euo pipefail; . "$1/lib.sh"; shift; ' + script,
                  'tmux-agents-mission', str(HERE), *args)


def parse_limit(raw: bytes) -> int:
    value = raw.partition(b'\n')[0]
    return int(value) if re.fullmatch(rb'[1-9][0-9]*', value) else 5


def limit() -> int:
    try:
        raw = subprocess.check_output(['tmux', 'show-option', '-gqv', '@tmux_agents_interface_limit'],
                                      stderr=subprocess.DEVNULL)
        return parse_limit(raw)
    except (OSError, subprocess.CalledProcessError):
        return 5


def members(lines: Sequence[str]) -> Iterator[tuple[str, str]]:
    for line in lines:
        parts = line.split('\t', 4)
        if len(parts) >= 4 and parts[2] in ('spawn', 'progress'):
            match = SPAWN.fullmatch(parts[3])
            if match:
                yield match[1], match[2]


def helpers(lines: Sequence[str]) -> int:
    return sum(role != 'interface' for _, role in members(lines))


def read(path: Path) -> str:
    try:
        return os.fsdecode(path.read_bytes())
    except FileNotFoundError:
        return ''


def lines_of(raw: str) -> list[str]:
    # Only LF separates records. Briefs may contain arbitrary non-UTF8 bytes.
    return raw.removesuffix('\n').split('\n') if raw else []


def fields(lines: Sequence[str]) -> dict[str, str]:
    return dict(line.split('=', 1) for line in lines if '=' in line)


def classify(path: str, worktree: str) -> tuple[str, str]:
    from tmux_agents_board_git import document, expand, repo_root
    absolute = expand(path).absolute()
    if not absolute.is_file():
        sys.exit(f'document file not found: {absolute}')
    repo = repo_root(os.getcwd()) or os.getcwd()
    result = document(str(absolute.resolve()), repo, os.path.join(repo, worktree) if worktree else '')
    if result is None:
        fail(f'cannot classify document: {absolute}')
    return result[0], valid(result[1], '--doc')


def write(path: Path, lines: list[str], edits: Edits, docs: Edits = ()) -> None:
    # Last occurrence determines both value and position in the published file.
    changes: dict[str, str] = {}
    for key, value in edits:
        changes.pop(key, None)
        changes[key] = value
    lines = [line for line in lines if line.partition('=')[0] not in changes]
    lines.extend(f'{k}={v}' for k, v in changes.items())
    worktree = fields(lines).get('worktree', '')
    for op, doc in docs:
        root = ''
        if op == '--doc':
            root, doc = classify(doc, worktree)
        obsolete = {'doc=' + doc, 'doc-root=repo:' + doc, 'doc-root=worktree:' + doc}
        lines = [line for line in lines if line not in obsolete]
        if root:
            lines.extend(['doc=' + doc, f'doc-root={root}:{doc}'])
    try:
        replace(path, os.fsencode('\n'.join(lines) + '\n'))
    except TemporaryRecordError:
        fail('cannot create temporary record')
    except OSError:
        fail('cannot publish mission record')


def allocate(directory: Path, root: str = '') -> str:
    prefix = root + '-' if root else 'M'
    highest = 0
    for path in directory.iterdir():
        match = re.fullmatch(prefix + r'([1-9][0-9]*)\.(?:mission|log)', path.name)
        if match:
            highest = max(highest, int(match[1]))
        if root and path.match('M*.mission') and path.is_file():
            title = fields(lines_of(read(path))).get('title', '')
            legacy = re.match(prefix + r'([1-9][0-9]*):', title)
            if legacy:
                highest = max(highest, int(legacy[1]))
    return prefix + str(highest + 1)


@contextmanager
def writer(directory: Path) -> Iterator[None]:
    with ExitStack() as stack:
        try:
            stack.enter_context(locked(directory / '.lock', directory=True))
        except TimeoutError:
            fail('mission directory locked after retries (busy or stale .lock)')
        except OSError:
            fail('cannot create mission directory')
        yield


def existing(directory: Path, mid: str) -> Path:
    path = directory / (mid + '.mission')
    if not ID.fullmatch(mid) or not path.is_file():
        fail('unknown mission ID')
    return path


def create(directory: Path, author: str, title: str, edits: Edits, docs: Edits) -> str:
    mid = allocate(directory)
    now = output('date', '+%s')
    initial = [('id', mid), ('title', title), ('owner', author), ('status', 'design'),
               ('created', now), ('updated', now)]
    write(directory / (mid + '.mission'), [], [*initial, *edits], docs)
    return mid


def update(path: Path, author: str, edits: Edits = (), docs: Edits = (),
           kind: str = '', body: str = '') -> tuple[str, str]:
    lines = lines_of(read(path))
    old = fields(lines).get('status', '')
    if kind == 'decision' and old == 'needs-decision':
        edits = [('status', 'active')]
    new = dict(edits).get('status', old)
    now = output('date', '+%s')
    write(path, lines, [*edits, ('updated', now)], docs)
    entries = [(kind, body)] if kind else []
    if old != new and kind != 'done':
        entries.append(('status', f'status: {old} -> {new}'))
    if entries:
        with path.with_suffix('.log').open('ab') as log:
            for event, text in entries:
                log.write(os.fsencode(f'{now}\t{author}\t{event}\t{text}\n'))
    return old, new


def listing(directory: Path, all_rows: bool, tsv: bool) -> None:
    columns = 'id status owner title'
    if tsv:
        columns += ' branch worktree created updated'
    rows = []
    for path in sorted(directory.glob('M*.mission')):
        if not path.is_file():
            continue
        row = fields(lines_of(read(path)))
        if not all_rows and row.get('status') == 'done':
            continue
        match = ID.match(row.get('id', ''))
        key = (int(match[1]), int(match[2] or 0)) if match else (0, 0)
        rows.append((key, ('\t' if tsv else '  ').join(row.get(k, '') for k in columns.split())))
    for _, line in sorted(rows, key=lambda item: item[0]):
        print(line)


class Task(NamedTuple):
    tid: str
    state: str
    aid: str
    holder: str
    needs: str
    size: str
    doc: str
    title: str
    claimed: str
    updated: str


def task_file(path: Path) -> Path:
    return path.with_name(path.stem.partition('-')[0] + '.tasks')


def read_tasks(path: Path) -> dict[str, Task]:
    tasks: dict[str, Task] = {}
    for line in lines_of(read(task_file(path))):
        row = line.split('\t')
        if len(row) != 10 or row[0] in tasks or row[1] not in ('open', 'claimed', 'done'):
            fail('invalid mission task record')
        tasks[row[0]] = Task(*row)
    return tasks


def task_args(words: Sequence[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(prog='tmux-agents mission task', allow_abbrev=False)
    commands = parser.add_subparsers(dest='action', required=True)
    for action in ('add', 'import', 'list', 'claim', 'done', 'release'):
        p = commands.add_parser(action, allow_abbrev=False)
        p.add_argument('mid')
        p.add_argument('--from', dest='author', required=action == 'claim')
        if action == 'add':
            p.add_argument('title')
            p.add_argument('--task')
            p.add_argument('--needs', default='')
            p.add_argument('--size', choices=['S', 'M', 'L'], default='')
            p.add_argument('--doc', default='')
        elif action == 'import':
            p.add_argument('directory', type=Path)
        elif action == 'list':
            filters = p.add_mutually_exclusive_group()
            for state in ('open', 'claimed', 'done', 'mine'):
                filters.add_argument('--' + state, dest='filter', action='store_const', const=state)
            p.add_argument('--tsv', action='store_true')
        elif action == 'claim':
            choice = p.add_mutually_exclusive_group()
            choice.add_argument('tid', nargs='?')
            choice.add_argument('--next', action='store_true')
        else:
            p.add_argument('tid')
            p.add_argument('text', nargs='?', default='')
    args = parser.parse_args([valid(word, 'argument') for word in words])
    if args.author == '' or getattr(args, 'tid', None) == '':
        fail('empty agent or task ID')
    return args


def registration() -> dict[str, str]:
    result = subprocess.run(['tmux', 'list-panes', '-a', '-F', '#{pane_dead}\t#{@agent_id}\t#{@agent}'],
                            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    live = {}
    for line in lines_of(os.fsdecode(result.stdout)):
        row = line.split('\t')
        if len(row) == 3 and row[0] == '0' and row[2] and re.fullmatch('a[0-9a-f]{12}', row[1]):
            live[row[2]] = row[1]
    return live


def list_tasks(tasks: dict[str, Task], args: argparse.Namespace) -> None:
    live = registration()
    mine = live.get(args.author) if args.author else os.getenv('TMUX_AGENTS_ID')
    if args.filter == 'mine' and not mine:
        fail('--mine needs a registered agent')
    for t in tasks.values():
        if args.filter == 'mine':
            if t.state != 'claimed' or t.aid != mine:
                continue
        elif args.filter and t.state != args.filter:
            continue
        holder = t.holder
        if t.state == 'claimed' and t.aid not in live.values():
            holder += ' (holder gone)'
        row = (t.tid, t.state, holder, t.needs, t.size, t.title)
        print('\t'.join(row) if args.tsv else '  '.join(value or '-' for value in row))


def define_task(tasks: dict[str, Task], now: str, tid: str, title: str, needs: str,
                size: str, doc: str) -> None:
    deps = [dep.strip() for dep in needs.split(',')] if needs else []
    if not title.strip() or size not in ('', 'S', 'M', 'L') or any(
            not re.fullmatch('[A-Za-z0-9_][A-Za-z0-9_.-]*', key) for key in [tid, *deps]):
        fail(f'invalid task definition for {tid}')
    old = tasks.get(tid, Task(tid, 'open', '', '', '', '', '', '', '', now))
    tasks[tid] = old._replace(title=valid(title, 'title'), needs=','.join(deps), size=size,
                              doc=valid(doc, 'doc'), updated=now)


def import_tasks(tasks: dict[str, Task], directory: Path, now: str) -> list[str]:
    imported: list[str] = []
    for doc in sorted(directory.glob('*.md')):
        if doc.name == 'README.md':
            continue
        raw = read(doc).replace('\r\n', '\n')
        heading = re.search(r'^# ([^:\n]+): (.+)$', raw, re.M)
        deps = re.search(r'^- Depends on: (.*)$', raw, re.M)
        size = re.search(r'^- Size: ([SML])$', raw, re.M)
        if not heading or not deps or not size or heading[1] in imported:
            fail(f'invalid or duplicate task in {doc}')
        needs = deps[1].strip()
        define_task(tasks, now, heading[1], heading[2], '' if needs in ('nothing', 'none') else needs,
                    size[1], str(doc))
        imported.append(heading[1])
    if not imported:
        fail('no task files found')
    return imported


def claim_task(tasks: dict[str, Task], tid: str | None, author: str, aid: str, now: str) -> Task:
    if not aid:
        fail(f'no live registration for {author}')
    done = {t.tid for t in tasks.values() if t.state == 'done'}
    if tid and tid not in tasks:
        fail(f'unknown task {tid}')
    if tid and tasks[tid].state != 'open':
        fail(f'task {tid} {tasks[tid].state} by {tasks[tid].holder}')
    for t in tasks.values():
        if t.state == 'claimed' and t.aid == aid:
            fail(f'already holding task {t.tid}')
    blocked = claimed_count = 0
    for t in tasks.values():
        if not tid and t.title.startswith('Gate:'):
            continue
        if t.state == 'claimed':
            claimed_count += 1
        if t.state != 'open' or (tid and tid != t.tid):
            continue
        missing = [dep for dep in t.needs.split(',') if dep and dep not in done]
        if not missing:
            return t._replace(state='claimed', aid=aid, holder=author, claimed=now, updated=now)
        if tid:
            fail('unfinished tasks: ' + ', '.join(missing))
        blocked += 1
    fail(f'no open task is ready ({claimed_count} claimed, {blocked} blocked)')


def change_tasks(path: Path, args: argparse.Namespace) -> str:
    tasks = read_tasks(path)
    now = output('date', '+%s')
    author = args.author or 'user'
    result = ''
    if args.action == 'add':
        tid = args.task
        if tid is None:
            numbers = [int(key[1:]) for key in tasks if re.fullmatch('T[0-9]+', key)]
            tid = f'T{max(numbers, default=0) + 1}'
        if tid in tasks:
            fail(f'task {tid} already exists')
        define_task(tasks, now, tid, args.title, args.needs, args.size, args.doc)
        result = tid
        body = f'task {tid} added by {author}'
    elif args.action == 'import':
        imported = import_tasks(tasks, args.directory, now)
        body = f'tasks imported by {author}: ' + ', '.join(imported)
    elif args.action == 'claim':
        task = claim_task(tasks, args.tid, author, registration().get(author, ''), now)
        tasks[task.tid] = task
        result = '\t'.join((task.tid, task.doc, task.title))
        body = f'task {task.tid} claimed by {author}'
    else:
        current = tasks.get(args.tid)
        if not current or current.state != 'claimed':
            fail(f'task {args.tid} is not claimed')
        task = current
        if args.author and author != fields(lines_of(read(path))).get('owner') and registration().get(author) != task.aid:
            fail(f'task {task.tid} held by {task.holder}')
        if args.action == 'done':
            tasks[task.tid] = task._replace(state='done', updated=now)
            verb = 'done'
        else:
            tasks[task.tid] = task._replace(state='open', holder='', aid='', claimed='', updated=now)
            verb = 'released'
        body = f'task {task.tid} {verb} by {author}' + (f': {args.text}' if args.text else '')
    try:
        replace(task_file(path), os.fsencode(''.join('\t'.join(t) + '\n' for t in tasks.values())))
    except OSError:
        fail('cannot publish mission tasks')
    update(path, author, kind='progress', body=body)
    return result


def run_task(words: Sequence[str]) -> None:
    args = task_args(words)
    directory = Path(shell('mission_directory'))
    if args.action == 'list':
        list_tasks(read_tasks(existing(directory, args.mid)), args)
        return
    with writer(directory):
        path = existing(directory, args.mid)
        existing(directory, args.mid.partition('-')[0])
        result = change_tasks(path, args)
    if result:
        print(result)


def show(path: Path, count: int) -> None:
    raw = read(path.with_suffix('.log'))
    lines = lines_of(raw)
    tail = '\n'.join(lines[-count:]) if count else ''
    if count and raw.endswith('\n'):
        tail += '\n'
    states = [t.state for t in read_tasks(path).values()]
    summary = ', '.join(f'{states.count(state)} {state}' for state in ('open', 'claimed', 'done'))
    sys.stdout.buffer.write(path.read_bytes() + os.fsencode(f'tasks: {summary}\n') + os.fsencode(f'helpers {helpers(lines)}/{limit()}\n' + tail))


def state_home() -> str:
    return os.getenv('XDG_STATE_HOME') or str(Path.home() / '.local/state')


def documents(lines: list[str]) -> list[str]:
    repo = shell('mission_root')
    worktree = fields(lines).get('worktree', '')
    docs = []
    for line in lines:
        if line.startswith('doc='):
            doc = line[4:]
            base = worktree if 'doc-root=worktree:' + doc in lines else repo
            if not base:
                fail('document has no worktree')
            docs.append(str(Path(base) / doc))
    return docs


def describe(docs: list[str]) -> str:
    return ''.join(doc + '; ' for doc in docs) or 'none registered'


def continuation(path: Path, author: str, body: str, base: str, explicit: str,
                 dependent: bool, lines: list[str]) -> tuple[Path, str]:
    parent = path.stem
    record = fields(lines)
    branch = record.get('branch', '')
    legacy = re.match(r'Continues (M[1-9][0-9]*)\.', record.get('goal', ''))
    root = legacy[1] if legacy and '-' not in parent else parent.partition('-')[0]
    parent_docs = describe(documents(lines))
    source = path.parent / (root + '.mission')
    if not source.is_file():
        fail('continuation root mission not found')
    commit = start = ''
    selected = target = base
    if dependent:
        if not branch:
            fail('parent mission has no branch')
        tip = subprocess.run(['git', 'rev-parse', '--verify', '--end-of-options', branch + '^{commit}'],
                             stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        if tip.returncode:
            fail('parent mission branch tip not found')
        commit = tip.stdout.decode().strip()
        if explicit:
            start = f' Selected start: {branch} at {commit}.'
        else:
            target = branch
            selected = f'{branch} at {commit}'
    docs = documents(lines_of(read(source)))
    mid = allocate(path.parent, root)
    title = next((' '.join(line.split())[:60] for line in os.fsencode(body).decode('utf8', 'replace').split('\n')
                  if line.strip()), 'Follow-up task')
    now = output('date', '+%s')
    child = path.parent / (mid + '.mission')
    edits = dict(id=mid, title=title, owner=author, status='active', created=now, updated=now,
                 goal=f'Continues {root}. {clean(body)}', parent=parent)
    write(child, [], [*edits.items(), ('base-branch', target), ('base-commit', commit)],
          [('--doc', doc) for doc in docs])
    brief = (f'Continues {root}. Parent mission: {parent}. Parent plan/docs: {parent_docs}. '
             f'Root plan/docs: {describe(docs)}. Independent work starts from {base}. '
             f'Dependent work starts from parent branch {branch} at its latest commit, and {parent} '
             f'must land into {base} first. Rebase and land into {base}. Selected base: {selected}.{start} '
             f'Create a separate branch/worktree; do not share the parent branch. {body}')
    return child, brief


@contextmanager
def defer_signals() -> Iterator[None]:
    """Match Bash foreground traps. Raising inside subprocess.run kills the child."""
    pending = 0

    def remember(signum: int, frame: object) -> None:
        nonlocal pending
        pending = signum

    previous = {sig: signal.signal(sig, remember) for sig in (signal.SIGINT, signal.SIGTERM)}
    try:
        yield
    finally:
        for sig, handler in previous.items():
            signal.signal(sig, handler)
        if pending:
            sys.exit(128 + pending)


def deliver(*args: str) -> bool:
    try:
        with defer_signals():
            return subprocess.run(args, stdout=sys.stderr).returncode == 0
    except OSError as e:
        print(f'tmux-agents-mission: {args[0]}: {e}', file=sys.stderr)
        return False


def spawn(path: Path, author: str, brief: str, action: str) -> None:
    log = path.with_suffix('.log')
    before = read(log).count('\n')
    success = deliver('tmux-spawn', '--from', author, '--role', 'interface', '--member',
                      '--mission', path.stem, brief)
    with writer(path.parent):
        owners = [name for name, role in members(lines_of(read(log))[before:]) if role == 'interface']
        if not success or not owners:
            problem = 'identity missing' if success else 'spawn failed'
            text = ('send spawn returned without an interface membership entry; inspect before retrying'
                    if success else 'send spawn failed; inspect any partial interface before retrying')
            update(path, author, [('status', 'needs-decision')])
            update(path, author, kind='decision-request', body=text)
            fail(f'{path.stem}: interface {problem}; mission marked needs-decision')
        update(path, author, [('owner', owners[-1])])
    print(f'{path.stem}: {action} {owners[-1]}')


def send(directory: Path, mid: str, author: str, body: str, dependent: bool,
         explicit: str, landing: bool) -> None:
    # Serialize dispatch per parent. Spawn and delivery re-enter mission log,
    # so the global writer lock must end before either external command.
    with ExitStack() as dispatch:
        with writer(directory):
            path = existing(directory, mid)
            lines = lines_of(read(path))
            record = fields(lines)
            if record.get('status') == 'done':
                fail('cannot send to a done mission')
            guard = directory / f'.send-{mid}.lock'
            try:
                dispatch.enter_context(locked(guard, wait=False, directory=True))
            except TimeoutError:
                display = f'{state_home()}/tmux-agents/missions/{directory.name}/{guard.name}'
                fail(f'mission send already in progress ({display}); remove a stale lock only after verifying no writer remains')
            base = explicit or shell('project_base_branch')
            log = lines_of(read(path.with_suffix('.log')))
            used, maximum = helpers(log), limit()
            landing = landing or record.get('status') == 'ready-to-push'
            if landing and dependent:
                fail('--landing cannot be combined with --from-parent')
            owner, title = record.get('owner', ''), record.get('title', '')
            live = False
            if used >= maximum and not landing:
                path, brief = continuation(path, author, body, base, explicit, dependent, lines)
                action = 'sub-mission'
            else:
                live = bool(shell('''
                    pane="$(find_pane "$1" 2>/dev/null)" || exit 0
                    if [ -n "$pane" ] &&
                       [ "$(tmux show-option -pqv -t "$pane" @role 2>/dev/null)" = interface ] &&
                       [ "$(tmux display-message -p -t "$pane" '#{pane_dead}' 2>/dev/null)" = 0 ]; then
                      printf live
                    fi''', owner))
                action = 'spawned'
                brief = f'[{mid} {title}] Project base branch: {base}. Rebase and land into {base}. {body}'
                if not live:
                    brief = (f'[{mid} {title}] Plan/docs: {describe(documents(lines))}. Project base branch: {base}. '
                             f'Independent work starts from {base}; rebase and land into {base}. {body}')
                    if any(re.search(r'spawned [^ ]+ \(interface\)$', line) for line in log):
                        brief += f' Take over this mission from {owner}. Recent mission log:\n'
                        brief += '\n'.join(log[-10:]).rstrip('\n')
                    if not landing:
                        update(path, author, [('status', 'active')])
        if live:
            if not deliver('tmux-ask', '--from', author, owner, brief):
                fail(f'{mid}: task delivery to {owner} failed')
            print(f'{mid}: {used}/{maximum} helpers; sent to {owner}')
        else:
            spawn(path, author, brief, action)


HELP = """usage: tmux-agents mission COMMAND [--from ME] [arguments]
  add TITLE [--owner NAME] [--status S] [--branch B] [--worktree W] [--goal TEXT] [--doc PATH]...
  set ID [--title T] [--owner N] [--status S] [--branch B] [--worktree W] [--goal TEXT]
         [--doc PATH|--remove-doc PATH]... [--notify PEER [--notice]]
  done ID TEXT [--notify NAME]
  log ID TEXT [--kind spawn|status|report|request|note|progress|decision|decision-request|needs-decision|handoff|done]
  send ID [TEXT|-] [--from-parent] [--base BRANCH] [--landing]
  show ID [--log N]
  list [--all] [--tsv]
  task add ID TITLE [--task TID] [--needs TID,TID] [--size S|M|L] [--doc PATH]
  task import ID DIR
  task list ID [--open|--claimed|--done|--mine] [--tsv]
  task claim ID [TID|--next] --from ME
  task done ID TID [TEXT] [--from ME]
  task release ID TID [TEXT] [--from ME]
Statuses: design, plan-ready, active, needs-decision, ready-to-push, done.
Logging a decision moves needs-decision to active and prints the status change.
Send starts or replaces an interface, delivers a request, or starts a sub-mission at the helper limit.
Send preserves multi-line text; omit TEXT or use - to read stdin (not a terminal).
Empty text is rejected. Stored goals flatten tab/LF/CR to spaces; delivered briefs stay unchanged.
Limit: @tmux_agents_interface_limit (default 5). --from-parent records the parent branch tip; otherwise use the project base branch (default main).
Send --base BRANCH overrides the project base for this dispatch; with --from-parent it changes only the landing target.
Send --landing cannot be combined with --from-parent.
Send --landing (automatic for ready-to-push) reuses or replaces the interface regardless of the helper limit.
Sub-missions use M<root>-<n> IDs and a title from the first non-empty task line.
Show includes helpers N/LIMIT. Send spawn failures remain marked needs-decision.
TSV columns: id, status, owner, title, branch, worktree, created, updated.
Put --from and all options before -- when a title/text starts with --.
A busy .lock is retried for two seconds, then refused; remove a stale lock only after verifying no writer remains."""


def valid(value: str, label: str) -> str:
    if clean(value) != value:
        quoted = shell('printf "%q" "$1"', value)
        fail(f'{label} must not contain tab, LF or CR (got {quoted})')
    return value


def parse(words: Sequence[str]) -> tuple[str, dict[str, str], list[str], list[tuple[str, str]], list[tuple[str, str]]]:
    if not words:
        fail('mission command required')
    command = words[0]
    arity = {'add': 1, 'set': 1, 'show': 1, 'log': 2, 'done': 2, 'send': 2, 'list': 0}
    if command in ('--help', '-h'):
        print(HELP)
        sys.exit(0)
    if command not in arity:
        fail('unknown mission command')
    flags = {'--landing': 'send', '--from-parent': 'send', '--notice': 'set',
             '--all': 'list', '--tsv': 'list'}
    required = {'--base': 'send', '--kind': 'log', '--log': 'show'}
    options = {'--kind': 'progress', '--log': '5'}
    args: list[str] = []
    edits: list[tuple[str, str]] = []
    docs: list[tuple[str, str]] = []
    literal = False
    rest = iter(words[1:])
    for opt in rest:
        if not literal and opt in ('--help', '-h'):
            print(HELP)
            sys.exit(0)
        if literal or not opt.startswith('--'):
            args.append(opt if command == 'send' and len(args) == 1 else valid(opt, 'argument'))
            continue
        if opt == '--':
            literal = True
            continue
        if opt in flags:
            if command != flags[opt]:
                fail(f'{opt} requires {flags[opt]}')
            options[opt] = '1'
            continue
        if opt not in required and opt not in ('--from', '--title', '--owner', '--status', '--branch',
                                               '--worktree', '--goal', '--doc', '--remove-doc', '--notify'):
            fail('unknown mission option')
        value = next(rest, None)
        if value is None:
            fail(f'missing value for {opt}')
        valid(value, opt)
        if opt in required and command != required[opt]:
            fail(f'{opt} requires {required[opt]}')
        if opt in ('--doc', '--remove-doc'):
            if command != 'set' and (command != 'add' or opt != '--doc'):
                fail(f'{opt} requires set')
            if not value:
                fail(f'{opt} needs a path')
            docs.append((opt, value))
        elif opt == '--base':
            if not value or value.startswith('-') or subprocess.call(
                    ['git', 'check-ref-format', 'refs/heads/' + value],
                    stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL):
                fail('invalid --base branch')
        elif opt == '--notify':
            if command not in ('set', 'done'):
                fail('--notify requires set or done')
            if not value:
                fail('--notify needs a name')
            if value.startswith('-'):
                fail('--notify needs a peer name, not an option')
        elif opt not in ('--from', '--kind', '--log'):
            if command != 'set' and (command != 'add' or opt == '--title'):
                fail(f'invalid option {opt}')
            edits.append((opt[2:], value))
        options[opt] = value

    if '--landing' in options and '--from-parent' in options:
        fail('--landing cannot be combined with --from-parent')
    if '--notice' in options and '--notify' not in options:
        fail('--notice requires --notify')
    if command == 'set' and '--notify' in options and '--status' not in options:
        fail('--notify requires --status')
    if options['--kind'] not in LOG_KINDS:
        fail('unknown log kind')
    if not re.fullmatch('[0-9]+', options['--log']):
        fail('--log must be a nonnegative integer')
    for i, (key, val) in enumerate(edits):
        if key in ('title', 'owner') and not val:
            fail(f'{key} must not be empty')
        if key == 'worktree':
            path = Path.cwd() / val
            if not path.is_dir():
                sys.exit(f'worktree directory not found: {path}')
            edits[i] = (key, valid(str(path.resolve()), '--worktree'))
        if key == 'status' and val not in STATUSES:
            fail('unknown mission status')
    if len(args) != arity[command] and not (command == 'send' and len(args) == 1):
        fail('wrong number of mission arguments')
    if command == 'send' and (len(args) == 1 or args[1] == '-'):
        if sys.stdin.isatty():
            fail('send needs text as an argument or on stdin')
        # Preserve trailing newlines and the shared two-second stdin timeout.
        args[1:] = [shell("""text=''
            read_message_stdin text 'supply text as an argument or on stdin (close stdin when finished)'
            printf '%s.' "$text" """)[:-1]]
    if command == 'add' and not args[0]:
        fail('title must not be empty')
    if command == 'send' and not args[1]:
        fail('send text must not be empty')
    if command in ('log', 'done') and not args[1]:
        fail('log text must not be empty')
    if command == 'set' and not (edits or docs):
        fail('set requires at least one field')
    return command, options, args, edits, docs


def run(*words: str) -> None:
    if words and words[0] == 'task':
        run_task(words[1:])
        return
    command, options, args, edits, docs = parse(words)
    author = options.get('--from') or shell("""
        require_trusted_pane
        require_tmux
        FROM_PANE=''
        from="$(pane_name "$(self_pane)")"
        [ -n "$from" ] || die 'this pane has no name; pass --from ME'
        printf '%s' "$from"
    """)
    notify = options.get('--notify')
    directory = Path(shell('mission_directory'))
    if command == 'list':
        listing(directory, '--all' in options, '--tsv' in options)
        return
    mid = args[0]
    if command == 'show':
        show(existing(directory, mid), int(options['--log']))
        return
    if command == 'send':
        send(directory, mid, author, args[1], '--from-parent' in options,
             options.get('--base', ''), '--landing' in options)
        return
    with writer(directory):
        if command == 'add':
            print(create(directory, author, mid, edits, docs))
            return
        path = existing(directory, mid)
        if command == 'done':
            edits.append(('status', 'done'))
        old, new = update(path, author, edits, docs, options['--kind'] if command == 'log' else
                          'done' if command == 'done' else '', args[1] if len(args) > 1 else '')
    text = f'{mid} status: {old} -> {new}'
    if command == 'log' and old != new:
        print(text)
    if notify and (command == 'done' or old != new):
        if command == 'done':
            text = f'{mid} done: {args[1]}'
        mode = '--notice' if '--notice' in options else '--note'
        with defer_signals():
            result = subprocess.run([HERE / 'tmux-ask', '--from', author, mode, notify, text],
                                    env=dict(os.environ, TMUX_ASK_SKIP_AUTO_LOG='1'))
        if result.returncode:
            fail(f"mission saved, but notification to '{notify}' failed; retry the notification only")


def main(action: str, *args: str) -> None:
    if action == 'run':
        signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
        signal.signal(signal.SIGINT, lambda *_: sys.exit(130))
        run(*args)
    elif action == '--limit':
        print(limit())
    elif action == 'usage':
        print(helpers(lines_of(read(Path(args[0])))), limit())


if __name__ == '__main__':
    try:
        main(*sys.argv[1:])
    except OSError as error:
        fail(str(error))
