#!/usr/bin/env python3
"""Conservatively select heavy CI from the event's complete Git diff."""
import json
import os
from pathlib import PurePosixPath, Path
import subprocess
import time
from urllib.parse import urlencode


def docs_path(name):
    path = PurePosixPath(name)
    return (len(path.parts) == 1 and path.suffix == '.md') or (
        path.parts[0] == 'docs' and path.suffix.lower() in
        {'.md', '.png', '.jpg', '.jpeg', '.gif', '.svg', '.webp'})


def latest_full_sha(repository, branch, api):
    """Find a successful full run among the latest 100 successful branch runs.

    A bounded search keeps the gate cheap; no verified baseline means full CI.
    """
    deadline = time.monotonic() + 60
    query = urlencode({'branch': branch, 'status': 'success', 'per_page': 100})
    required = {f'suites ({os_name}, {shard})'
                for os_name in ('macos-latest', 'ubuntu-latest') for shard in range(4)}
    required |= {f'rust ({os_name})' for os_name in ('macos-latest', 'ubuntu-latest')}
    required |= {f'suites-rust ({os_name}, {shard})'
                 for os_name in ('macos-latest', 'ubuntu-latest') for shard in range(4)}
    required |= {'install (macos-latest)', 'install (ubuntu-latest)',
                 'skills-cli (ubuntu-latest)'}
    try:
        runs = api(f'repos/{repository}/actions/workflows/ci.yml/runs?{query}')['workflow_runs']
        for run in runs:
            if time.monotonic() >= deadline:
                return None
            if (run['conclusion'] != 'success' or run['head_branch'] != branch
                    or run['event'] not in ('push', 'workflow_dispatch')):
                continue
            jobs = api(f'repos/{repository}/actions/runs/{run["id"]}/jobs?per_page=100')
            passed = {job['name'] for job in jobs['jobs'] if job['conclusion'] == 'success'}
            if required <= passed:
                return run['head_sha']
    except (subprocess.SubprocessError, OSError, ValueError, KeyError, TypeError):
        pass
    return None


def heavy_required(event_name, ref, event, diff, baseline):
    # Tags, manual runs, new branches and unknown events always get full CI.
    if ref.startswith('refs/tags/'):
        return True
    if event_name == 'push':
        if event.get('before') == '0' * 40:
            return True
        base, head = baseline(), event.get('after')
    elif event_name == 'pull_request':
        pr = event['pull_request']
        base, head = pr['base']['sha'] + '...', pr['head']['sha']
    else:
        return True
    if not base or not head:
        return True
    try:
        paths = diff(base, head)
    except subprocess.CalledProcessError:
        return True  # Missing history must never suppress tests.
    return not paths or any(not docs_path(path) for path in paths)


def github_api(endpoint):
    return json.loads(subprocess.check_output(['gh', 'api', endpoint], timeout=30))


def git_diff(base, head):
    revision = [base + head] if base.endswith('...') else [base, head]
    output = subprocess.check_output(
        ['git', 'diff', '--name-only', '--no-renames', '-z', *revision, '--'])
    return output.decode('utf-8', errors='surrogateescape').rstrip('\0').split('\0') if output else []


if __name__ == '__main__':
    event = json.loads(Path(os.environ['GITHUB_EVENT_PATH']).read_text())
    heavy = heavy_required(os.environ['GITHUB_EVENT_NAME'], os.environ['GITHUB_REF'], event, git_diff,
                           lambda: latest_full_sha(os.environ['GITHUB_REPOSITORY'],
                                                   os.environ['GITHUB_REF_NAME'], github_api))
    with open(os.environ['GITHUB_OUTPUT'], 'a') as output:
        output.write('heavy=' + str(heavy).lower() + '\n')
    print('Run heavy CI' if heavy else 'Documentation only: static/docs checks suffice')
