"""Bounded local Git reads and document paths shared by board and mission."""
from __future__ import annotations

import hashlib
import json
import os
import re
import select
import subprocess
import time
from functools import lru_cache
from pathlib import Path
from typing import Any, Optional

from tmux_agents_core import replace

FORMAT = '--format=COMMIT%x09%H%x09%ct%x09%s'
SHA = re.compile('[0-9a-f]{40,64}')


@lru_cache(None)
def read(repo: str, *args: str, stdin: Optional[bytes] = None) -> Optional[str]:
    """Bound stdout while reading. Only the small cat-file request uses stdin."""
    if not repo or not os.path.isdir(repo):
        return None
    try:
        with subprocess.Popen(['git', '--no-pager', '-C', repo, *args],
                              env=dict(os.environ, GIT_TERMINAL_PROMPT='0', GIT_OPTIONAL_LOCKS='0'),
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL) as proc:
            assert proc.stdin and proc.stdout
            try:
                deadline = time.monotonic() + 2
                proc.stdin.write(stdin or b'')
                proc.stdin.close()
                data = bytearray()
                while len(data) <= 1048576:
                    remaining = deadline - time.monotonic()
                    if remaining <= 0 or not select.select([proc.stdout], [], [], remaining)[0]:
                        break
                    chunk = os.read(proc.stdout.fileno(), 8192)
                    if not chunk:
                        if not proc.wait(timeout=deadline - time.monotonic()):
                            return os.fsdecode(bytes(data)).removesuffix('\n')
                        break
                    data.extend(chunk)
            finally:
                if proc.poll() is None:
                    proc.kill()
    except (OSError, ValueError, subprocess.TimeoutExpired):
        pass
    return None


def repo_root(path: str) -> str:
    common = read(path, 'rev-parse', '--git-common-dir')
    return str((Path(path) / common).resolve().parent) if common else ''


def expand(path: str) -> Path:
    return Path(os.environ['HOME'] + path[1:] if path.startswith('~/') and os.getenv('HOME') else path)


def document(path: str, repo: str, worktree: str, existing: bool = False) -> Optional[tuple[str, str]]:
    roots = [(label, Path(base)) for label, base in [('worktree', worktree), ('repo', repo)] if base]
    roots = roots or [('repo', Path.cwd())]
    for _, base in roots:
        absolute = base / expand(path)
        if existing and not absolute.is_file():
            continue
        resolved = Path(os.path.realpath(absolute))
        for label, root in roots:
            if root.resolve() in resolved.parents:
                return label, str(resolved.relative_to(root.resolve()))
        if os.getenv('HOME') and Path.home().resolve() in resolved.parents:
            return 'repo', '~/' + str(resolved.relative_to(Path.home().resolve()))
        return 'repo', str(resolved)
    return None


def digest(*parts: str) -> str:
    return hashlib.sha256(os.fsencode('\0'.join(parts))).hexdigest()


def history(repo: str, branch: str, texts: list[str], state: Path, slot: str) -> dict[str, Any]:
    def revision(ref: str) -> str:
        sha = read(repo, 'rev-parse', '--verify', '--end-of-options', ref + '^{commit}') or ''
        return sha if SHA.fullmatch(sha) else ''

    head = revision(branch or 'HEAD')
    if not head:
        return dict(commits=[], docs=[])
    config = Path(read(repo, 'rev-parse', '--show-toplevel') or '/') / '.tmux-agents.conf'
    name = (read(repo, 'config', '--file', str(config), '--get', 'chain.baseBranch')
            if config.is_file() else None) or 'main'
    ref = 'refs/heads/' + name
    base = ''
    if read(repo, 'check-ref-format', '--normalize', ref) == ref:
        base = revision(ref) or revision('refs/remotes/origin/' + name)
    mentions: dict[str, None] = {}
    for text in reversed(texts):
        for match in re.finditer(r'\b[0-9a-f]{7,40}\b', text, re.ASCII):
            mentions[match[0]] = None
            if len(mentions) == 20:
                break
        if len(mentions) == 20:
            break

    key = digest(repo, branch, head, base, *mentions)
    path = state / 'board-git' / (digest('slot', slot) + '.json')
    try:
        cached = json.loads(path.read_bytes())
        if isinstance(cached, dict) and cached.get('key') == key:
            data: dict[str, Any] = cached['data']
            return data
    except (OSError, ValueError, KeyError):
        pass

    commits: dict[str, dict[str, object]] = {}
    docs: dict[str, dict[str, str]] = {}

    def parse(raw: Optional[str], files: bool = False) -> None:
        for line in (raw or '').split('\n'):
            item = re.fullmatch(r'COMMIT\t([0-9a-f]+)\t([0-9]+)\t(.*)', line)
            if item and len(commits) < 50:
                commits.setdefault(item[1], dict(sha=item[1][:7], subject=item[3], time=int(item[2])))
            elif files and len(docs) < 100 and re.fullmatch(r'(CHANGELOG|docs/.*)\.md', line):
                docs[line] = dict(path=line, source='branch')

    if branch and base and base != head:
        parse(read(repo, '-c', 'core.quotePath=false', 'log', '-50', FORMAT,
                   '--name-only', base + '..' + head, '--'), True)
    if mentions and len(commits) < 50:
        request = ''.join(m + '^{commit}\n' for m in mentions).encode()
        resolved = read(repo, 'cat-file', '--batch-check=%(objectname) %(objecttype)', stdin=request)
        output = None
        if resolved is not None:
            refs = re.findall(r'^([0-9a-f]{40,64}) commit$', resolved, re.M)
            output = read(repo, 'show', '-s', FORMAT, *refs, '--') if refs else ''
        if output is None:
            # One oversized object must not suppress its neighbours.
            for mention in mentions:
                if len(commits) == 50:
                    break
                parse(read(repo, 'show', '-s', FORMAT, mention + '^{commit}', '--'))
        else:
            parse(output)
    data = dict(commits=list(commits.values()), docs=list(docs.values()))
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        replace(path, json.dumps(dict(key=key, data=data)).encode())
    except OSError:
        pass
    return data
