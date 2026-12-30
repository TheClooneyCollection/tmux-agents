"""One registry snapshot feeds the terminal renderer and the web JSON model."""
from __future__ import annotations

import base64
from collections import Counter, defaultdict
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time
from typing import Any, Iterator, Optional

import tmux_agents_core as core
import tmux_agents_mission as mission

Record = dict[str, Any]
Agent = dict[str, str]
env = os.environ
PROJECTION = '\t'.join([
    'P', '#{pane_id}', '#{?@agent,#{@agent},-}', '#{pane_dead}',
    '#{?@perm_since,#{@perm_since},-}', '#{?@state,#{@state},-}', '#{?@parent,#{@parent},-}',
    '#{session_name}', '#{?@activity,#{@activity},-}', '#{pane_current_path}',
    '#{session_name}:#{window_index}', '#{?@attention_since,#{@attention_since},-}',
    '#{?@msg_waiting_since,#{@msg_waiting_since},-}', '#{window_id}', '#{?@agent_id,#{@agent_id},-}',
    '#{@state_since}', '#{@worked}', '#{@last_turn}', '#{@turns}', '#{@turn_start}', '#{@started}',
    '#{?@member,#{@member},0}', '#{?@tracked,#{@tracked},0}', '#{?@shell,#{@shell},0}',
    '-', '-', '-', '-', '#{pane_width}', '#{@role}', '#{@mission}',
])


def clean(value: str) -> str:
    return re.sub(r'[\x00-\x1f\x7f]', ' ', value)


def number(value: str) -> int:
    return int(value) if re.fullmatch('[0-9]+', value) else 0


def lines(path: Path) -> list[str]:
    try:
        return mission.lines_of(mission.read(path))
    except OSError:
        return []


def files(directory: Path) -> list[Path]:
    try:
        return sorted(directory.iterdir())
    except OSError:
        return []


def hidden_locations(rows: list[list[str]]) -> set[str]:
    locations = sorted({loc for r in rows if not re.fullmatch('a[0-9a-f]{12}', r[1])
                        for loc in (r[1], r[13])})
    hidden = set()
    for start in range(0, len(locations), 64):
        args: list[str] = []
        markers = {}
        for loc in locations[start:start + 64]:
            if not re.fullmatch('[@%][0-9]+', loc):
                raise ValueError('invalid location ID')
            scope, target = ('w', 'window') if loc.startswith('@') else ('p', 'pane')
            prefix = 'board-hidden:' + scope + loc[1:] + ':'
            markers[loc] = prefix + loc
            args.extend([';', 'show-options', '-' + scope + 'q', '-t', loc, '@hidden',
                         ';', 'display-message', '-p', '-t', loc, prefix + '#{' + target + '_id}'])
        try:
            raw = subprocess.check_output(['tmux', *args[1:]])
        except subprocess.CalledProcessError:
            raise ValueError('cannot read local visibility options') from None
        # Quoted options cannot inject a marker. Reject vanished or changed IDs.
        it = iter(os.fsdecode(raw).split('\n'))
        for loc, marker in markers.items():
            value = next(it, None)
            if value == marker:
                continue
            if next(it, None) != marker:
                raise ValueError('incomplete local visibility options')
            if value in ('@hidden 1', '@hidden true'):
                hidden.add(loc)
        if list(it) != ['']:
            raise ValueError('unexpected local visibility options')
    return hidden


def metadata(kind: str, text: str) -> Record:
    if kind in ('report', 'request', 'note'):
        try:
            value = json.loads(text)
            if isinstance(value, dict) and type(value.get('summary')) in (str, int, float):
                return value
        except ValueError:
            pass
    return {}


def enrich(m: Record, raw: list[str], repo: str, slot: str, state: Path) -> str:
    import tmux_agents_board_git as git
    worktree = m.get('worktree', '')
    if worktree:
        worktree = os.path.join(repo or os.getcwd(), worktree)
        repo = repo or git.repo_root(worktree)
    texts = [e['text'] for e in m['entries']]
    history = git.history(worktree or repo, m.get('branch', ''), texts, state, slot)
    m['commits'] = history['commits']
    roots = {match[2]: match[1] for line in raw
             if (match := re.fullmatch('doc-root=(repo|worktree):(.*)', line))}
    docs = [dict(path=line[4:], source='set') for line in raw if line.startswith('doc=')]
    docs.extend(history['docs'])
    for text in texts:
        for quoted, plain in re.findall(r"""["'`]([^"'`\n]+\.md)["'`]|([^\s"'`<>()\[\]]+\.md)\b""", text, re.ASCII):
            docs.append(dict(path=quoted or plain, source='log'))
    seen = set()
    for doc in docs:
        path, source = doc['path'], doc['source']
        pair = ((roots[path], path) if source == 'set' and path in roots else
                git.document(path, repo, worktree, source == 'log'))
        if pair and pair not in seen:
            seen.add(pair)
            m['docs'].append(dict(root=pair[0], path=pair[1], source=source))
    return repo


def records(directory: Path, repo: str, state: Path, detailed: bool) -> tuple[list[Record], str]:
    result = []
    limit = mission.parse_limit(os.environb.get(b'BOARD_HELPER_LIMIT', b''))
    for path in sorted(files(directory), key=lambda p: len(p.name)):
        if path.suffix != '.mission' or not mission.ID.fullmatch(path.stem):
            continue
        raw = lines(path)
        m: Record = mission.fields(raw)
        m.pop('doc', None)
        m.pop('doc-root', None)
        if any(not re.fullmatch('[^\t\r\n]+', m.get(k, '')) for k in ('id', 'title', 'owner', 'status')):
            continue
        if m['id'] != path.stem or any(not re.fullmatch('[0-9]+', m.get(k, '')) for k in ('created', 'updated')):
            continue
        log = lines(path.with_suffix('.log'))
        m.setdefault('goal', '')
        m.update(log=log, helpers=mission.helpers(log), helper_limit=limit, latest='', entries=[],
                 done='', done_time=0, docs=[], commits=[], crew=[], ask='')
        for line in log:
            parts = line.split('\t', 3)
            if len(parts) != 4 or not re.fullmatch('[0-9]+', parts[0]):
                continue
            stamp, author, kind, text = parts
            m['entries'].append(dict(time=int(stamp), author=author, kind=kind, text=clean(text)))
            if kind == 'done':
                m.update(done=clean(text), done_time=int(stamp))
        if detailed:
            repo = enrich(m, raw, repo, directory.name + '/' + path.stem, state)
        reports = set()
        for entry in m['entries']:
            meta = metadata(entry['kind'], entry['text'])
            if meta:
                entry['text'] = clean(str(meta['summary']))
                rid = str(meta.get('report', ''))
                expires = number(str(meta.get('expires', '')))
                if (detailed and re.fullmatch('[rm][0-9a-f]{12}', rid) and rid not in reports
                        and expires > time.time() and re.fullmatch('[0-9]+', str(meta.get('time', '')))
                        and sum(p.is_file() and not p.is_symlink() for p in state.glob(f'*/messages/{rid}.txt')) == 1):
                    reports.add(rid)
                    m['docs'].append(dict(report=rid, summary=meta['summary'], time=int(meta['time']),
                                          expires=expires, source='report'))
            m['latest'] = entry['text']
        result.append(m)
    return ordered(result, legacy_json=detailed), repo


def ordered(items: list[Record], *, legacy_json: bool = False) -> list[Record]:
    dates: dict[str, int] = {}
    for m in items:
        root = m['id'].partition('-')[0]
        created = int(m['created'])
        # Perl compared created numerically only after the first file in
        # each family. Preserve that JSON type before running-view filtering.
        if legacy_json and root in dates:
            m['created'] = created
        dates[root] = min(created, dates.get(root, created))
    dates.update({m['id']: int(m['created']) for m in items if '-' not in m['id']})

    def key(m: Record) -> tuple[int, int, int]:
        root, _, suffix = m['id'].partition('-')
        return -dates[root], -int(root[1:]), int(suffix or 0)
    return sorted(items, key=key)


def status(row: list[str], running: bool) -> str:
    if row[4] != '-':
        return 'permission'
    if row[12] != '-':
        return 'message waiting'
    if row[22] != '1':
        return '-'
    if row[5] in ('idle', 'done', 'working', 'needs_you'):
        return row[5].replace('_', ' ')
    return '-' if running else 'working'


def model(encoded: str) -> str:
    try:
        args = os.fsdecode(base64.b64decode(encoded)).rstrip('\0').split('\0')
    except ValueError:
        return 'default'
    value = 'default'
    for i, arg in enumerate(args):
        if arg == '--model' and i + 1 < len(args):
            value = args[i + 1]
        elif arg.startswith('--model=') and arg[8:]:
            value = arg[8:]
    return clean(value)


def walk(pane: str, agents: dict[str, Agent]) -> Iterator[str]:
    seen = set()
    while pane in agents and pane not in seen:
        seen.add(pane)
        yield pane
        pane = agents[pane]['parent']


def flatten(agents: list[Record]) -> Iterator[Record]:
    for agent in agents:
        yield agent
        yield from flatten(agent.get('children', []))


def mission_needs(m: Record, project: Record) -> bool:
    crew = m.get('crew')
    if not isinstance(crew, list):
        crew = [a for a in flatten(project.get('agents', [])) if a.get('board_mission') == m.get('id')]
    return (m.get('needs_you') is True or m.get('status') == 'needs-decision'
            or any(a.get('status') == 'needs you' for a in crew))


def attention_count(project: Record) -> int:
    missions = [m for m in project['missions'] if mission_needs(m, project)]
    # Pinned agents can appear in crew through log authorship alone.
    covered = {a['name'] for m in missions for a in (m.get('crew') or [])
               if a.get('name') and a.get('status') == 'needs you'}
    return len(missions) + sum(
        a.get('status') in ('needs you', 'permission') and not a.get('board_mission')
        and a.get('name') not in covered for a in flatten(project.get('agents', [])))


def web_view(view: str, name: str, values: list[Record], taken: float, stale: bool) -> Record:
    """Build a requested scope without mutating shared cache entries."""
    projects, current = values[0], values[1]
    data = dict(projects) if view != 'running' else dict(values[2])
    if view == 'current':
        names = [p['project'] for p in current['projects']][:1]
        boards = [p for p in projects['projects'] if p['project'] in names]
        # Only existing mission directories appear in --projects;
        # a start project without one keeps its own current board.
        data = dict(projects, view='current', projects=boards or current['projects'][:1])
    data['snapshot_time'] = int(taken)
    data['stale'] = stale
    data['start_project'] = next((p['project'] for p in current['projects']), '')
    data['project_index'] = [dict(project=p['project'],
        active=sum(m.get('status') != 'done' for m in p['missions']),
        needs_you=attention_count(p))
        for p in projects['projects'] if p['missions'] or p.get('agents')]
    data['projects_without_missions'] = len(projects['projects']) - len(data['project_index'])
    if view == 'project':
        data['view'] = view
        data['projects'] = [p for p in projects['projects'] if p['project'] == name]
        data['known'] = bool(data['projects'])
    return data


def tsv(*parts: object) -> str:
    return '\t'.join(map(str, parts))


class Snapshot:
    def __init__(self, rows: list[list[str]], running: bool, cache: dict[str, str], state: Path):
        self.running = running
        self.cache = cache
        self.state = state
        hidden = hidden_locations(rows)
        excluded = {r[1] for r in rows if r[1] in hidden or r[13] in hidden}
        self.width = number(env.get('BOARD_COLUMNS') or next(
            (r[28] for r in rows if r[1] == env.get('TMUX_PANE')), env.get('COLUMNS', '80')))
        self.sessions = {p.name: mission.fields(lines(p)) for p in files(state / 'sessions')
                         if re.fullmatch('a[0-9a-f]+', p.name)}
        self.paths: dict[str, list[str]] = defaultdict(list)
        self.original: dict[str, Agent] = {}
        self.agents: dict[str, Agent] = {}
        self.rows: dict[str, list[str]] = {}
        self.excluded_names: set[str] = set()
        self.placement: dict[str, set[str]] = {}
        self.base: list[str] = []
        prefix = (env.get('TMUX_AGENTS_PREFIX') or 'agents') + '-'
        for r in rows:
            if not r[9]:
                continue
            pane = r[1]
            if pane not in excluded:
                self.base.append(tsv(*r[:6], '-' if r[6] in excluded else r[6], *r[7:28]))
            if r[2] == '-' or r[3] == '1' or r[23] == '1':
                continue
            project = r[7][len(prefix):] if r[7].startswith(prefix) else self.project(r[9])
            session = self.sessions.get(r[14], {})
            agent = dict(pane=pane, name=r[2], parent=r[6], activity=r[8], status=status(r, running),
                         project=project, kind=clean(session.get('kind', r[2].partition('-')[0])),
                         model=model(session.get('cli_args', '')), role=r[29] if len(r) > 29 else '',
                         mission=r[30] if len(r) > 30 else '')
            self.original[pane] = agent
            self.rows[pane] = r
            if pane in excluded:
                self.excluded_names.add(r[2])
                continue
            self.agents[pane] = dict(agent, parent='-' if r[6] in excluded else r[6])
        for pane in sorted(self.original):
            self.paths[self.original[pane]['project']].append(self.rows[pane][9])
        # Preserve placement through hidden ancestors without restoring their edges.
        for pane, a in self.agents.items():
            groups = {self.original[p]['project'] for p in walk(pane, self.original)}
            self.placement[pane] = groups
            self.base.append(tsv('A', pane, a['kind'], a['model'], a['project'], a['role']))
            self.base.extend(tsv('G', pane, group) for group in sorted(groups))
        self.visible = set(self.agents)
        if running:
            self.visible = {p for pane, a in self.agents.items()
                            if a['status'] in ('working', 'needs you', 'permission', 'message waiting')
                            for p in walk(pane, self.agents)}
            self.base = [line for line in self.base if line.split('\t', 2)[1] in self.visible]

    def project(self, path: str) -> str:
        if path not in self.cache:
            self.cache[path] = mission.shell('mission_directory "$1"', path).split('/')[-1]
        return self.cache[path]

    def associations(self, project: str, missions: list[Record]) -> tuple[set[str], dict[str, str]]:
        original: dict[str, str] = {}
        for m in missions:
            if m['status'] == 'done':
                continue
            tagged = [p for p, a in self.original.items() if a['project'] == project and a['mission'] == m['id']]
            owner = min((p for p, a in self.original.items() if a['name'] == m['owner']), default='')
            if not tagged and owner and self.original[owner]['role'] != 'main' and not self.original[owner]['mission']:
                tagged.append(owner)
            for p in tagged:
                original.setdefault(p, m['id'])
        # Only a matching explicit tag can cross a hidden location.
        local = {p for p, a in self.agents.items() if a['project'] == project}
        for pane, agent in self.agents.items():
            tag = agent['mission']
            if not tag or pane in local:
                continue
            crossed = False
            for p in walk(pane, self.original):
                if self.original[p]['mission'] not in ('', tag):
                    break
                crossed |= p not in self.agents
                if p in original:
                    if crossed and original[p] == tag:
                        local.add(pane)
                    break
        return local, original

    def roots(self, missions: list[Record], local: set[str], original: dict[str, str]) -> dict[str, str]:
        roots: dict[str, str] = {}
        for m in missions:
            tagged = [p for p in local if self.agents[p]['mission'] == m['id']]
            owner = min((p for p, a in self.agents.items() if a['name'] == m['owner']), default='')
            m.update(owner_live=bool(owner), tagged_live=bool(tagged))
            if m['status'] == 'done':
                continue
            if (owner and self.agents[owner]['role'] != 'main' and not self.agents[owner]['mission']
                    and (not tagged or original.get(owner) == m['id'])):
                tagged.append(owner)
            for p in tagged:
                if p in self.visible:
                    roots.setdefault(p, m['id'])
        for pane in sorted(roots):
            ancestor = next((p for p in walk(pane, self.agents) if p != pane and p in roots), '')
            if roots.get(ancestor) == roots[pane]:
                del roots[pane]
        return roots

    def crew(self, m: Record, project: str, local: set[str], usage: dict[str, dict[str, int]]) -> None:
        crew: dict[str, Record] = {}

        def member(name: str, first: int, last: int) -> Record:
            c = crew.setdefault(name, dict(name=name, role='', kind='', status='gone',
                                           first=0, last=0, entries=0, activity=''))
            if first and (not c['first'] or first < c['first']):
                c['first'] = first
            c['last'] = max(c['last'], last)
            return c

        for e in m['entries']:
            c = member(e['author'], e['time'], e['time'])
            if e['time'] == c['last']:
                c['activity'] = e['text']
            c['entries'] += 1
        for r in self.sessions.values():
            if (r.get('mission') == m['id'] and r.get('name') and r.get('dir')
                    and self.project(r['dir']) == project):
                member(r['name'], number(r.get('started', '')), number(r.get('closed', ''))).update(
                    kind=r.get('kind', ''), role=r.get('role', ''))
        capacity = dict(helpers=m['helpers'], helper_limit=m['helper_limit'])

        def interface(a: Record) -> bool:
            return a['role'] == 'interface' or (a['name'] == m['owner'] and not a['role']
                    and bool(re.search(r'(?:^|-)interface(?:-|$)', a['name'])))

        for pane in sorted(self.agents):
            a, row = self.agents[pane], self.rows[pane]
            tagged = pane in local and a['mission'] == m['id']
            if tagged or (a['project'] == project and a['name'] in crew):
                c = member(a['name'], number(row[20]), number(row[15]))
                live = {'permission': 'needs you', 'message waiting': 'working', '-': 'idle'}.get(a['status'], a['status'])
                c.update(kind=a['kind'], role=a['role'], status='needs you' if row[5] == 'needs_you' else live,
                         activity='' if a['activity'] == '-' else a['activity'])
            if pane in local and interface(a) and (tagged or (a['name'] == m['owner'] and pane not in usage)):
                usage[pane] = capacity
        m['crew'] = [crew[k] for k in sorted(crew)]
        for c in crew.values():
            if interface(c):
                c.update(capacity)
        m['needs_you'] = mission_needs(m, {})
        if m['needs_you']:
            for e in reversed(m['entries']):
                if e['kind'] in ('needs-decision', 'decision-request') or re.match('(needs-decision|decision-request)[: ]', e['text']):
                    m['ask'] = e['text']
                    break

    def board(self, directory: Path, current: str, detailed: bool) -> Optional[Record]:
        project = directory.name
        repo = ''
        if detailed:
            from tmux_agents_board_git import repo_root
            paths = ([os.getcwd()] if project == current else []) + self.paths.get(project, [])
            for path in dict.fromkeys(paths):
                repo = repo_root(path)
                if repo:
                    break
        missions, repo = records(directory, repo, self.state.parent, detailed)
        missing = not missions
        if missing and project in self.paths and not any(project in g for g in self.placement.values()):
            return None
        local, original = self.associations(project, missions)
        if self.running:
            owners = {self.agents[p]['name'] for p in self.visible}
            tags = {self.agents[p]['mission'] for p in local & self.visible}
            missions = ordered([m for m in missions if m['status'] != 'done'
                                and (m['owner'] in owners or m['id'] in tags)])
            if not missions and not any(project in self.placement[p] for p in self.visible):
                return None
        roots = self.roots(missions, local, original)
        attached = {p: next((roots[q] for q in walk(p, self.agents) if q in roots), '')
                    for p in self.agents if p in self.visible}
        # Retain the newest completed pane only for otherwise quiet trees.
        last: dict[str, str] = {}
        active = set()
        for p, mid in attached.items():
            if not mid:
                continue
            if self.agents[p]['status'] != 'done':
                active.add(mid)
            elif mid not in last or number(self.rows[p][15]) > number(self.rows[last[mid]][15]):
                last[mid] = p
        keep = {p for mid, p in last.items() if mid not in active}
        usage: dict[str, dict[str, int]] = {}
        for m in missions:
            self.crew(m, project, local, usage)
        board: Record = dict(project=project, repo=repo, missions=missions)
        if detailed:
            # Perl's numeric done sort coerced only fallback timestamps,
            # and skipped comparisons entirely for a single done mission.
            done = [m for m in missions if m['status'] == 'done']
            if len(done) > 1:
                for m in done:
                    if not m['done_time']:
                        m['updated'] = int(m['updated'])
            shorten(project, missions, {self.agents[p]['name'] for p in self.visible})
            included = {p for p in attached if attached[p] or project in self.placement[p]}
            board['agents'] = self.forest(included, roots, attached, keep, usage)
        else:
            data = [tsv('T', p, roots[p]) for p in sorted(roots)]
            data.extend(tsv('F', p) for p in keep)
            data.extend(tsv('H', p, u['helpers'], u['helper_limit']) for p, u in usage.items())
            for m in missions:
                data.extend(terminal_mission(m, project, m['owner'] in self.excluded_names))
            data.append(tsv('B', project, self.width, int(missing)))
            board['data'] = data
        return board

    def forest(self, included: set[str], roots: dict[str, str], attached: dict[str, str],
               keep: set[str], usage: dict[str, dict[str, int]]) -> list[Record]:
        children: dict[str, list[str]] = defaultdict(list)
        for p in sorted(included):
            parent = self.agents[p]['parent']
            children[parent if parent in included and p not in roots else ''].append(p)
        seen: set[str] = set()

        def tree(p: str) -> Record:
            seen.add(p)
            return dict(self.agents[p], **usage.get(p, {}), board_mission=attached[p], keep_done=p in keep,
                        children=[tree(c) for c in children[p] if c not in seen])
        return [tree(p) for p in children[''] + sorted(included) if p not in seen]


def shorten(project: str, missions: list[Record], names: set[str]) -> None:
    for m in missions:
        names.add(m['owner'])
        names.update(c['name'] for c in m['crew'])
    prefix = ('~' if project == 'home' else project) + '-'
    labels = {}
    for name in names:
        short = re.sub('^[^-]+-', '', name)
        labels[name] = short[len(prefix):] if short.startswith(prefix) else name
    counts = Counter(labels.values())

    def label(name: str) -> str:
        return name if counts[labels[name]] > 1 else labels[name]
    for m in missions:
        for c in m['crew']:
            c['short'] = label(c['name'])
        for e in m['entries']:
            e['short_author'] = label(e['author'])


def terminal_mission(m: Record, project: str, excluded: bool) -> Iterator[str]:
    expanded = f"|{project}/{m['id']}|" in env.get('BOARD_EXPANDED', '')
    keys = 'id title owner status updated created latest done done_time'.split()
    yield tsv('M', *(m[k] for k in keys), len(m['log']), int(expanded),
              int(m['owner_live'] or m['tagged_live']), m['goal'], int(excluded))
    limit = len(m['log']) if expanded else number(env.get('BOARD_LOG', '0'))
    if limit:
        for line in m['log'][-limit:]:
            parts = line.split('\t', 3)
            if len(parts) == 4:
                meta = metadata(parts[2], parts[3])
                if meta:
                    parts[3] = clean(str(meta['summary']))
            yield tsv('L', m['id'], *parts)


def selection(boards: list[Record]) -> str:
    keys: list[str] = []
    for board in boards:
        missions = board['missions']
        done = sorted((m for m in missions if m['status'] == 'done'),
                      key=lambda m: int(m['done_time'] or m['updated']), reverse=True)
        keys.extend(board['project'] + '/' + m['id'] for m in missions
                    if m['status'] != 'done' or m in done[:3] or env.get('BOARD_ALL') == '1')
    cursor = number(env.get('BOARD_CURSOR', '0'))
    selected = keys[cursor if cursor < len(keys) else 0] if keys else ''
    if env.get('BOARD_SELECTION_FILE'):
        Path(env['BOARD_SELECTION_FILE']).write_bytes(os.fsencode(f"{selected or '-'} {len(keys)}\n"))
    return selected


def main() -> None:
    directory = env.get('BOARD_MISSION_DIR', '')
    view = env.get('BOARD_VIEW', 'current')
    detailed = env.get('BOARD_JSON') == '1'
    if not directory.split('/')[-1]:
        print(json.dumps(dict(projects=[], view=view), separators=(',', ':')) if detailed else
              'board: cannot resolve a project for ' + os.getcwd())
        return
    cache = Path(env['BOARD_PROJECT_CACHE']) if env.get('BOARD_PROJECT_CACHE') else None
    projects = json.loads(cache.read_bytes() or b'{}') if cache else {}
    state = core.state_root()
    try:
        rows = list(core.projected_rows(state / 'registry', 'board', PROJECTION))
    except subprocess.CalledProcessError:
        raise ValueError('cannot read pane snapshot') from None
    snapshot = Snapshot(rows, view in ('running', 'current-running'), projects, state)
    current = Path(directory)
    dirs = [current] if view in ('current', 'current-running') else [p for p in files(current.parent)
                                               if not p.name.startswith('.') and p.is_dir()]
    boards = [b for d in dirs if (b := snapshot.board(d, current.name, detailed))]
    # A live project may never have created a mission directory. Keep pane
    # labels out of filesystem lookups when adding these JSON-only boards.
    if detailed and view in ('projects', 'running'):
        # Children working in another directory already appear under their
        # parent. Only roots establish a project without mission records.
        roots = {p for p in snapshot.visible if snapshot.agents[p]['parent'] not in snapshot.visible}
        missing = {snapshot.agents[p]['project'] for p in roots} - {d.name for d in dirs}
        for name in sorted(missing):
            included = {p for p in snapshot.visible if name in snapshot.placement[p]}
            agents = snapshot.forest(included, {}, dict.fromkeys(included, ''), set(), {})
            boards.append(dict(project=name, repo='', missions=[], agents=agents))
    selected = selection(boards)
    if detailed:
        output = json.dumps(dict(view=view, projects=boards), ensure_ascii=False, sort_keys=True, separators=(',', ':'))
        print(os.fsencode(output).decode('utf-8', 'replace'))
    else:
        width = snapshot.width if snapshot.width >= 2 else 80
        if view == 'current-running' and not boards:
            print(f'Nothing running in {current.name} · c full project · A projects'[:width])
        if view == 'running' and not boards:
            print('Nothing running right now'[:width])
        options = dict(env, BOARD_SELECTED=selected, LIST_NOW=str(int(time.time())), LIST_BOARD='1', LC_ALL='C')
        for i, board in enumerate(boards):
            if i:
                rule = '─' * width
                print('\n' + ('\033[2m' + rule + '\033[0m' if env.get('BOARD_COLOR') == '1' else rule), flush=True)
            data = '\n'.join(snapshot.base + board['data']) + '\n'
            options.pop('TMUX_AGENTS_RUST_SKIP', None)
            subprocess.run(['bash', '-c', '. "$1/impl.sh"; agents_module --exec render',
                            'board', Path(__file__).resolve().parent],
                           input=os.fsencode(data), env=options, check=True)
    if cache:
        cache.write_text(json.dumps(projects))


if __name__ == '__main__':
    try:
        main()
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f'tmux-agents board: {error}')
