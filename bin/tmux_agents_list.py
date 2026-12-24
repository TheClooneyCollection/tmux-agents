"""Build the picker graph from one registry projection and one record pass."""
from __future__ import annotations

import io
import os
import re
import subprocess
import sys
from pathlib import Path
from typing import Iterator, NamedTuple

import tmux_agents_core as core


class Pane(NamedTuple):
    key: str
    name: str
    dead: bool
    state: str
    parent: str
    session: str
    window: str
    aid: str
    tracked: bool
    shell: bool
    origin: str
    command: str

    @classmethod
    def parse(cls, row: list[str]) -> Pane:
        return cls(row[1], row[2], row[3] == '1', row[5], row[6], row[7],
                   row[13], row[14], row[22] == '1', row[23] == '1', row[24], row[25])


Record = dict[str, str]


class Graph:
    def __init__(self, panes: dict[str, Pane], records: dict[str, Record], prefix: str):
        self.panes = panes
        self.records = records
        self.prefix = prefix
        self.by_id = {p.aid: p for p in panes.values() if p.aid != '-'}

    def ancestors(self, pane: Pane) -> Iterator[Pane]:
        seen = {pane.key}
        while pane.parent in self.panes and pane.parent not in seen:
            pane = self.panes[pane.parent]
            seen.add(pane.key)
            yield pane

    def visible(self, pane: Pane) -> Pane:
        if not pane.session.startswith(self.prefix):
            return pane
        return next((p for p in self.ancestors(pane)
                     if not p.session.startswith(self.prefix)), pane)

    def record_window(self, aid: str) -> str:
        seen: set[str] = set()
        while aid and aid not in seen:
            if aid in self.by_id:
                return self.visible(self.by_id[aid]).window
            seen.add(aid)
            aid = self.records.get(aid, {}).get('parent', '')
        return ''

    def in_window(self, target: str) -> set[str]:
        children: dict[str, list[str]] = {}
        pending = []
        for p in self.panes.values():
            children.setdefault(p.parent, []).append(p.key)
            orphan = p.shell and p.parent not in self.panes and p.origin == target
            if target and (p.window == target or orphan):
                pending.append(p.key)
        found: set[str] = set()
        while pending:
            key = pending.pop()
            if key not in found:
                found.add(key)
                pending.extend(children.get(key, []))
        return found

    def waits(self) -> dict[str, list[str]]:
        waiting: dict[str, list[str]] = {}
        for child in self.panes.values():
            if (child.dead or child.shell or child.name == '-' or
                    not child.tracked or child.state != 'working'):
                continue
            for p in self.ancestors(child):
                if p.dead or p.shell or p.state == 'working':
                    break
                waiting.setdefault(p.key, []).append(child.name)
        return waiting


def read_records(root: Path, panes: dict[str, Pane], cutoff: int) -> tuple[dict[str, Record], list[Record]]:
    sessions = root / 'sessions'
    records = {}
    commands = []
    for directory, pattern in ((sessions, '*'), (root / 'commands', '*.record')):
        for path in directory.glob(pattern):
            try:
                if path.name.startswith('.') or not path.is_file():
                    continue
                data = path.read_text(errors='surrogateescape')
                fields = dict(line.split('=', 1) for line in data.split('\n') if '=' in line)
                if directory != sessions:
                    if data:
                        commands.append(fields)
                    continue
                at = fields.get('closed') or str(int(path.stat().st_mtime))
                # A malformed timestamp is not evidence that a record expired.
                if re.fullmatch(r'[0-9]{1,18}', at) and int(at) < cutoff:
                    path.unlink(missing_ok=True)
                    (sessions / f'.record-{path.name}.lock').unlink(missing_ok=True)
                elif data:
                    fields['closed'] = at
                    records[path.name] = fields
            except OSError:
                continue
    for lock in sessions.glob('.work-%*.lock'):
        try:
            if lock.name[6:-5] not in panes and lock.is_file():
                lock.unlink(missing_ok=True)
        except OSError:
            continue
    return records, commands


def project(path: str) -> str:
    result = subprocess.run(['git', '-C', path, 'rev-parse', '--show-toplevel'],
                            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    root = path if result.returncode else os.fsdecode(result.stdout).rstrip('\n')
    if root == os.environ.get('HOME', ''):
        return 'home'
    name = os.path.basename(root.removesuffix('/')) or '-'
    return re.sub(rb'[^a-zA-Z0-9_-]', b'-', os.fsencode(name)).decode()


def build(directory: str, projection: str, prefix: str, target: str,
          scope: str, now: str, days: str) -> None:
    root = Path(directory).parent
    prefix += '-'
    panes: dict[str, Pane] = {}
    paths: dict[str, None] = {}
    for row in core.projected_rows(root / 'registry', 'list', projection):
        panes.setdefault(row[1], Pane.parse(row))
        print(*row, sep='\t')
        if not row[7].startswith(prefix):
            paths[row[9]] = None
    records, commands = read_records(root, panes, int(now) - int(days) * 86400)
    graph = Graph(panes, records, prefix)
    current = panes.get(os.getenv('TMUX_PANE', ''))
    if not target and current:
        target = current.window
    local = graph.in_window(target)
    waits = graph.waits()
    for p in panes.values():
        print('V', p.key, graph.visible(p).key, int(p.key in local),
              ', '.join(waits.get(p.key, [])), sep='\t')
    for aid, record in records.items():
        path = record.get('dir', '')
        paths[path] = None
        parent = record.get('parent', '')
        if (record.get('launcher') == '1' or not record.get('id') or aid in graph.by_id or
                (scope != 'all' and (not target or graph.record_window(parent) != target))):
            continue
        owner = (graph.by_id[parent].name if parent in graph.by_id else
                 records.get(parent, {}).get('name') or record.get('parent_name') or '-')
        print('R', aid, record['closed'], path, record.get('name', ''), owner,
              record.get('worked', ''), record.get('member', ''), sep='\t')
    live = {p.command for p in panes.values() if p.command not in ('', '-')}
    for record in commands:
        path = record.get('dir', '')
        paths[path] = None
        parent = record.get('parent', '')
        window = graph.record_window(parent) or record.get('origin_window')
        if record.get('command_id') in live or (scope != 'all' and (not target or window != target)):
            continue
        owner = graph.by_id[parent].name if parent in graph.by_id else record.get('parent_name', '')
        print('C', record.get('command_id', ''), record.get('created', ''), path,
              record.get('name', ''), owner or '-', record.get('command', ''),
              record.get('status', ''), sep='\t')
    for path in paths:
        if path:
            print('D', path, project(path), sep='\t')


if __name__ == '__main__':
    os.umask(0o077)
    # Preserve undecodable record bytes through the pipe to awk.
    if isinstance(sys.stdout, io.TextIOWrapper):
        sys.stdout.reconfigure(errors='surrogateescape')
    build(*sys.argv[1:])
