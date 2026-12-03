#!/usr/bin/env python3
"""Conservatively select heavy CI from the event's complete Git diff."""
import json
import os
from pathlib import PurePosixPath, Path
import subprocess


def docs_path(name):
    path = PurePosixPath(name)
    return (len(path.parts) == 1 and path.suffix == '.md') or (
        path.parts[0] == 'docs' and path.suffix.lower() in
        {'.md', '.png', '.jpg', '.jpeg', '.gif', '.svg', '.webp'})


def heavy_required(event_name, ref, event, diff):
    # Tags, manual runs, new branches and unknown events always get full CI.
    if ref.startswith('refs/tags/'):
        return True
    if event_name == 'push':
        base, head = event.get('before'), event.get('after')
    elif event_name == 'pull_request':
        pr = event['pull_request']
        base, head = pr['base']['sha'], pr['head']['sha']
        base += '...'  # Compare the PR against its merge base.
    else:
        return True
    if not base or not head or base == '0' * 40:
        return True
    try:
        paths = diff(base, head)
    except subprocess.CalledProcessError:
        return True  # Missing history must never suppress tests.
    return not paths or any(not docs_path(path) for path in paths)


def git_diff(base, head):
    revision = [base + head] if base.endswith('...') else [base, head]
    output = subprocess.check_output(
        ['git', 'diff', '--name-only', '--no-renames', '-z', *revision, '--'])
    return output.decode('utf-8', errors='surrogateescape').rstrip('\0').split('\0') if output else []


if __name__ == '__main__':
    event = json.loads(Path(os.environ['GITHUB_EVENT_PATH']).read_text())
    heavy = heavy_required(os.environ['GITHUB_EVENT_NAME'], os.environ['GITHUB_REF'], event, git_diff)
    with open(os.environ['GITHUB_OUTPUT'], 'a') as output:
        output.write('heavy=' + str(heavy).lower() + '\n')
    print('Run heavy CI' if heavy else 'Documentation only: static/docs checks suffice')
