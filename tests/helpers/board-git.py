"""Board JSON keeps ordered commit mentions and reuses each mission's Git data."""
import json
import os
from pathlib import Path
import subprocess
import sys

here, tmp = map(Path, sys.argv[1:])
repo = tmp / 'git-budget'
repo.mkdir()
real_git = os.environ['BOARD_REAL_GIT']
calls = Path(os.environ['BOARD_GIT_CALLS'])
errors = []


def git(*args, input=None):
    return subprocess.check_output([real_git, '-C', str(repo), *args], text=True, input=input).strip()


def check(condition, message):
    if not condition:
        errors.append(message)


git('init', '-q', '-b', 'main')
git('config', 'user.name', 'Test')
git('config', 'user.email', 'test@example.com')
git('config', 'commit.gpgsign', 'false')
git('commit', '-qm', 'Base', '--allow-empty')
base = git('rev-parse', 'HEAD')
tree = git('rev-parse', 'HEAD^{tree}')
refs = [git('commit-tree', tree, '-p', base, '-m', f'Mention {n}') for n in range(25)]
git('checkout', '-qb', 'topic')
# Branch commits come first, with their documentation kept independently.
(repo / 'docs').mkdir()
for n in range(105):
    (repo / f'docs/{n:03}.md').write_text('Documentation\n')
git('add', 'docs')
git('commit', '-qm', 'Branch docs')
branch_first = git('rev-parse', 'HEAD')
git('commit', '-qm', 'Branch latest', '--allow-empty')
branch_last = git('rev-parse', 'HEAD')
blob = git('rev-parse', 'HEAD:docs/000.md')
git('tag', '-a', 'mentioned-tag', refs[7], '-m', 'Annotated tag')
tag = git('rev-parse', 'mentioned-tag')
mission_dir = tmp / 'git-budget-state/tmux-agents/missions/git-budget'
mission_dir.mkdir(parents=True)
Path(os.environ['BOARD_FIXTURE']).write_text('')
env = dict(os.environ, XDG_STATE_HOME=str(tmp / 'git-budget-state'),
           BOARD_MISSION_DIR=str(mission_dir), BOARD_JSON='1', BOARD_VIEW='current')


def mission(mid, branch, lines, worktree=None):
    (mission_dir / f'{mid}.mission').write_text(
        f'id={mid}\ntitle={mid}\nowner=absent\nstatus=active\ncreated=1\nupdated=1\n'
        f'branch={branch}\nworktree={worktree or repo}\n')
    (mission_dir / f'{mid}.log').write_text(''.join(
        f'{n+1}\tworker\tprogress\t{text}\n' for n, text in enumerate(lines)))


def snapshot(**overrides):
    calls.write_text('')
    result = subprocess.run(['perl', str(here / 'bin/tmux-agents-board.pl'), str(here / 'bin')],
                            cwd=repo, env=dict(env, **overrides), text=True, capture_output=True, check=True)
    assert not result.stderr, result.stderr
    missions = json.loads(result.stdout)['projects'][0]['missions']
    metadata = [line for line in calls.read_text().splitlines()
                if any(f' {command} ' in line for command in ('show', 'log', 'cat-file'))]
    return {m['id']: m for m in missions}, metadata


def commits(shas):
    return [dict(sha=sha[:7], subject=git('show', '-s', '--format=%s', sha),
                 time=int(git('show', '-s', '--format=%ct', sha))) for sha in shas]


# Newest log entry first; duplicates of the same object in long and short form,
# missing refs between valid refs, a non-commit object and an annotated tag.
mentions = f'{refs[3]} deadbee {refs[1][:7]} {refs[3][:7]} {blob[:7]} {tag} {"0"*40} {refs[5]}'
mission('M1', 'topic', [refs[0], mentions])
# Distinct missions deliberately share the same repo and branch.
mission('M2', 'topic', [' '.join(refs[8:] + refs[:8])])
# An empty branch suppresses branch history even when HEAD resolves identically.
mission('M3', '', [refs[0], mentions])
expected1 = commits([branch_last, branch_first, refs[3], refs[1], refs[7], refs[5], refs[0]])
expected2 = commits([branch_last, branch_first, *refs[8:], *refs[:3]])
expected3 = expected1[2:]
data, cold = snapshot()
check(data['M1']['commits'] == expected1, f'ordered mentions: {data["M1"]["commits"]}')
check(data['M2']['commits'] == expected2, f'20 mention cap: {data["M2"]["commits"]}')
check(data['M3']['commits'] == expected3, f'empty branch: {data["M3"]["commits"]}')
check([d['path'] for d in data['M1']['docs']] == [f'docs/{n:03}.md' for n in range(100)],
      'branch document ordering or 100 document cap changed')
check(data['M3']['docs'] == [], 'empty branch acquired branch documents')
check(len(cold) <= 7, f'cold metadata process budget exceeded: {len(cold)} > 7')
warm_data, warm = snapshot()
check(data == warm_data, 'warm JSON differs from cold JSON')
check(not warm, f'same repo/branch missions evict each other: {len(warm)} metadata processes')
# A log edit invalidates only that mission; then all three are warm again.
mission('M1', 'topic', [refs[10]])
changed, edit = snapshot()
check(changed['M1']['commits'] == commits([branch_last, branch_first, refs[10]]), 'stale log cache')
check(changed['M2'] == data['M2'] and changed['M3'] == data['M3'], 'log edit leaked across missions')
check(len(edit) <= 3, f'log edit rebuilt unrelated missions: {len(edit)} metadata processes')
_, rewarm = snapshot()
check(not rewarm, f'cache still misses after log edit: {len(rewarm)} metadata processes')
# No valid mentions must remain empty, rather than show implicitly selecting HEAD.
mission('M4', '', ['deadbee ' + blob])
invalid, invalid_calls = snapshot()
check(invalid['M4']['commits'] == [], 'invalid refs selected HEAD')
check(len(invalid_calls) <= 1, f'invalid refs exceeded one metadata process: {len(invalid_calls)}')
_, invalid_warm = snapshot()
check(not invalid_warm, 'empty metadata result was not cached')
print(f'Git metadata processes: cold={len(cold)}, warm={len(warm)}, log-edit={len(edit)}, warm-again={len(rewarm)}')
# Revisiting an earlier input must read objects that arrived while this mission
# displayed a different input, rather than resurrecting an old empty cache.
raw = (f'tree {tree}\nparent {base}\nauthor Test <test@example.com> 1234567890 +0000\n'
       'committer Test <test@example.com> 1234567890 +0000\n\nArrived later\n')
later = git('hash-object', '-t', 'commit', '--stdin', input=raw)
mission('M5', '', [later])
absent, _ = snapshot()
check(absent['M5']['commits'] == [], 'unwritten object unexpectedly exists')
mission('M5', '', [refs[0]])
snapshot()
assert git('hash-object', '-w', '-t', 'commit', '--stdin', input=raw) == later
mission('M5', '', [later])
arrived, _ = snapshot()
check(arrived['M5']['commits'] == commits([later]), 'old empty cache hid an object after input rotation')
# Rotating one mission does not leave one permanent file for each input.
cache = tmp / 'git-budget-state/tmux-agents/board-git'
before = len(list(cache.glob('*.json')))
for ref in refs[:12]:
    mission('M5', '', [ref])
    rotated, _ = snapshot()
    check(rotated['M5']['commits'] == commits([ref]), 'rotation returned stale commit metadata')
after = len(list(cache.glob('*.json')))
check(after == before, f'cache grows for historical inputs: {before} -> {after}')
print(f'Cache files over 12 input rotations: {before} -> {after}')
# Changing branch presence with an unchanged HEAD must refresh this same slot.
# Worktree and branch changes must also replace it, not leave old cache files.
linked = tmp / 'git-budget-linked'
git('worktree', 'add', '-q', '--detach', str(linked), 'topic')
for n in range(12):
    branch = ('topic', '', 'main')[n % 3]
    worktree = (repo, linked)[n % 2]
    mission('M5', branch, [refs[n]], worktree=worktree)
    moved, _ = snapshot()
    expected = ([branch_last, branch_first] if branch == 'topic' else []) + [refs[n]]
    check(moved['M5']['commits'] == commits(expected), 'branch/worktree change reused stale cache')
    check(moved['M2'] == data['M2'] and moved['M3'] == data['M3'],
          'branch/worktree change evicted another mission')
moved_files = len(list(cache.glob('*.json')))
check(moved_files == before, f'cache grows for branch/worktree changes: {before} -> {moved_files}')
_, moved_warm = snapshot()
check(not moved_warm, 'branch/worktree rotation did not leave a warm cache')
print(f'Cache files over 12 branch/worktree rotations: {before} -> {moved_files}')
# Per-item output limits still isolate a huge subject. A combined output limit
# must not drop individually valid subjects from the same mission.
huge = git('commit-tree', tree, '-p', base, input='H' * (1048576 + 20) + '\n')
medium = [git('commit-tree', tree, '-p', base, input=letter * 550000 + '\n') for letter in 'BD']
fallback_counts = {}
for label, mentioned, expected in [
        ('single-limit', [refs[0], huge, refs[1]], [refs[0], refs[1]]),
        ('combined-limit', [refs[0], *medium, refs[1]], [refs[0], *medium, refs[1]])]:
    mission('M5', '', [' '.join(mentioned)])
    limited, processes = snapshot()
    check(limited['M5']['commits'] == commits(expected), f'{label} discarded valid commits')
    check(len(processes) <= len(mentioned) + 2, f'{label} exceeded fallback budget: {len(processes)}')
    fallback_counts[label] = len(processes)
# Both batch stages can fail or time out. The original per-ref path must still
# return good refs on either side of a missing one, in the original order.
for n, (command, mode) in enumerate([('cat-file', 'exit'), ('show', 'exit'),
                                    ('cat-file', 'timeout'), ('show', 'timeout')]):
    mentioned = [refs[n + 2], 'deadbee', refs[n + 10]]
    mission('M5', '', [' '.join(mentioned)])
    recovered, processes = snapshot(BOARD_GIT_FAIL_COMMAND=command, BOARD_GIT_FAIL_MODE=mode)
    check(recovered['M5']['commits'] == commits([mentioned[0], mentioned[2]]),
          f'{command} {mode} discarded valid commits')
    check(len(processes) <= len(mentioned) + 2, f'{command} {mode} exceeded fallback budget')
    fallback_counts[f'{command}-{mode}'] = len(processes)
print(f'Fallback metadata processes: {fallback_counts}')
assert not errors, '\n'.join(errors)
print('PASS: batched Git JSON, ordered/duplicate/missing/non-commit/tag refs, mention/doc caps and independent mission caches')
