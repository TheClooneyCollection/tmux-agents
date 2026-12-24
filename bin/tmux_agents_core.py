"""Server-scoped registry and mailbox. Python 3.9+, standard library only."""
import fcntl
import os
import re
import sys
import time
from contextlib import contextmanager
from pathlib import Path

ID = re.compile(r'a[0-9a-f]{12}')
META = 'from_id to_id from_pane from_name to_pane to_name kind queued_at message_id'.split()


@contextmanager
def locked(path, wait=True):
    """Same stable inode and timeout as lib.sh with_lock."""
    path.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    with path.open('a') as handle:
        deadline = time.monotonic() + 5
        while True:
            try:
                fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
                break
            except BlockingIOError:
                if not wait:
                    raise
                if time.monotonic() >= deadline:
                    raise TimeoutError(f'lock timeout after 5 seconds: {path}')
                time.sleep(.01)
        yield


def replace(path, data, tmp=None):
    stage = (tmp or path.parent) / f'.{path.name}.{os.urandom(8).hex()}'
    try:
        with os.fdopen(os.open(stage, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), 'wb') as out:
            out.write(data)
        stage.replace(path)
    finally:
        stage.unlink(missing_ok=True)


def mailbox(root, aid):
    if not ID.fullmatch(aid):
        raise ValueError('invalid recipient')
    box = root / aid
    for sub in ('tmp', 'new', 'cur'):
        (box / sub).mkdir(mode=0o700, parents=True, exist_ok=True)
    return box


def store(box, stem, state, body, metadata):
    dest = box / 'new' / stem
    replace(Path(f'{dest}.meta'), metadata, box / 'tmp')
    path = Path(f'{dest}.{state}')
    replace(path, body, box / 'tmp')
    return path


def publish(root, fields, body):
    box = mailbox(root, fields['to_id'])
    pane = fields['to_pane'].removeprefix('%')
    if not re.fullmatch('[0-9]+', pane):
        raise ValueError('invalid pane')
    meta = ''.join(f'{k}={fields.get(k, "")}\n' for k in META).encode()
    with locked(box / '.publish.lock'):
        while True:
            stem = f'{int(time.time())}-{os.getpid():06d}-{pane}'
            if not (box / 'new' / (stem + '.meta')).exists() and not (box / 'cur' / (stem + '.msg')).exists():
                return store(box, stem, 'msg', body, meta)
            time.sleep(1)


def transition(source, action):
    """Caller owns the pane delivery lock throughout paste and ack."""
    sending = source.with_suffix('.sending')
    if action == 'ack':
        cur = source.parent.parent / 'cur' / source.name
        sending.replace(cur)
        meta = source.with_suffix('.meta')
        if meta.exists():
            meta.replace(cur.with_suffix('.meta'))
    elif action == 'recover':
        pane = source.stem.split('-')[-1]
        for suffix in ('.sending', '.msg.sending'):
            for path in source.parent.glob(f'*-{pane}{suffix}'):
                target = path.with_name(path.name.removesuffix(suffix) + '.msg')
                if not target.exists():
                    path.replace(target)
    elif action == 'claim':
        source.replace(sending)
    elif action == 'release':
        sending.replace(source)
    elif action == 'bounce':
        source.replace(source.with_suffix('.undelivered'))
    elif action == 'retire':
        source.unlink()
        source.with_suffix('.meta').unlink(missing_ok=True)
    else:
        raise ValueError(action)


def migrate_one(path, root, held):
    from contextlib import nullcontext
    match = re.fullmatch(r'([\w.-]+?)\.(msg|(?:msg\.)?sending|undelivered)', path.name, re.ASCII)
    if not match or not path.is_file():
        return
    stem, state = match.groups()
    meta = path.parent / (stem + '.meta')
    if not meta.is_file():
        return
    raw = meta.read_bytes()
    fields = dict(line.split(b'=', 1) for line in raw.splitlines() if b'=' in line)
    aid = os.fsdecode(fields.get(b'to_id', b''))
    if not ID.fullmatch(aid):
        return
    m = re.fullmatch(r'%([0-9]+)', os.fsdecode(fields.get(b'to_pane', b''))) or re.search(r'-([0-9]+)$', stem)
    if not m and state != 'undelivered':
        return
    pane = m[1] if m else ''
    guard = locked(path.parent / f'.pane-{pane}.lock', False) if pane and held != '%' + pane else nullcontext()
    with guard:
        if not path.is_file() or meta.read_bytes() != raw:
            return
        box = mailbox(root, aid)
        state = 'msg' if state.endswith('sending') else state
        dest = box / 'new' / f'{stem}.{state}'
        body = path.read_bytes()
        with locked(box / '.publish.lock'):
            if (box / 'cur' / (stem + '.msg')).exists():
                return
            for suffix in ('msg', 'sending', 'msg.sending', 'undelivered'):
                other = box / 'new' / f'{stem}.{suffix}'
                if other.exists() and (other != dest or other.read_bytes() != body):
                    return
            side = dest.with_suffix('.meta')
            if side.exists() and side.read_bytes() != raw:
                return
            if not dest.exists():
                store(box, stem, state, body, raw)
            path.unlink()
            meta.unlink()
        if state == 'msg':
            return '%' + pane, str(dest.relative_to(root))


def migrate(queue, root, held=''):
    with locked(queue / '.import.lock'):
        for path in sorted(queue.iterdir()):
            try:
                result = migrate_one(path, root, held)
                if result:
                    yield result
            except BlockingIOError:
                continue
            except OSError as error:
                print(f'tmux-ask: cannot import {path}: {error}', file=sys.stderr)


# Common columns of the picker and board. Keep native location fields.
COLUMNS = {
    2: 'name', 4: 'perm_since', 5: 'state', 6: 'parent', 8: 'activity',
    11: 'attention_since', 12: 'msg_waiting_since', 15: 'state_since',
    16: 'worked', 17: 'last_turn', 18: 'turns', 19: 'turn_start',
    20: 'started', 21: 'member', 22: 'tracked',
}
OPTIONS = {k: '@' + k for k in (*COLUMNS.values(), 'role', 'mission', 'peers', 'last_requester')}
OPTIONS['name'] = '@agent'
PROCESS = dict(agent_id='@agent_id', pid='pane_pid', kind='pane_current_command',
               cwd='pane_current_path', session='session_name')
FIELDS = dict(**PROCESS, **OPTIONS, dead='pane_dead', shell='@shell', pane_in_mode='pane_in_mode')
KEYS = {value: key for key, value in FIELDS.items()}


def read_record(path):
    import json
    try:
        record = json.loads(path.read_bytes())
        if isinstance(record, dict) and record.get('agent_id') == path.stem:
            return record
    except (FileNotFoundError, ValueError):
        pass
    return {}


def reconcile(root, pane, live, ids, changed):
    """Caller holds .lock. Convert option references before persisting."""
    import json
    path = root / (ids[pane] + '.json')
    old = read_record(path)
    address = 'tmux:' + pane
    if old.get('address') != address or old.get('pid') != live['pid']:
        old = {}
    # Hooks and older clients still write pane options. Import deltas against
    # the last mirror, preserving independent changes made through the file.
    mirror = {k: live[k] for k in OPTIONS}
    mirror['parent'] = ids.get(live['parent'], '')
    mirror['peers'] = [ids[p] for p in live['peers'].split() if p in ids]
    record = dict(old)
    previous = old.get('_mirror') or {}
    for key, value in mirror.items():
        if key in changed or key not in old or previous.get(key, value) != value:
            record[key] = value
    record.update({k: live[k] for k in PROCESS})
    record.update(address=address, alive=True, _mirror=mirror)
    if record != old:
        replace(path, json.dumps(record).encode())
    return record


def set_options(target, changes, unset):
    import subprocess
    if not re.fullmatch(r'%[0-9]+', target) or not changes or (not unset and len(changes) % 2):
        raise ValueError('invalid pane or option pairs')
    pairs = [(k, '') for k in changes] if unset else zip(changes[::2], changes[1::2])
    commands, updated = [], {}
    for key, value in pairs:
        if key not in OPTIONS.values() or any(c in value for c in '\r\n\t'):
            raise ValueError('invalid registry option')
        if commands:
            commands.append(';')
        commands.extend(['set-option', '-pu' if unset else '-p', '-t', target, key])
        if not unset:
            commands.append(value)
        updated[KEYS[key]] = value
    subprocess.run(['tmux', *commands], check=True)
    return updated


def snapshot(root, projection='', target='', changes=(), unset=False):
    """Take one server snapshot under the same lock as writes and pruning."""
    import subprocess
    fmt = '\t'.join('#{' + v + '}' for v in ('pane_id', *FIELDS.values()))
    if projection:
        fmt += '\t' + projection
    # Activity is also written by earlier hooks, including multiline values.
    fmt = fmt.replace('#{@activity}', '#{s/[\t\r\n]/ /:@activity}')
    with locked(root / '.lock'):
        raw = subprocess.check_output(['tmux', 'list-panes', '-a', '-F', fmt])
        rows, ids, panes = [], {}, {}
        for line in os.fsdecode(raw).split('\n'):
            if not line:
                continue
            # A pre-rendered board row contains no registration information.
            if projection and line.startswith('P\t'):
                rows.append(('', {}, line))
                continue
            pane, *values = line.split('\t', len(FIELDS) + 1)
            if not re.fullmatch(r'%[0-9]+', pane) or len(values) != len(FIELDS) + bool(projection):
                raise ValueError('invalid pane snapshot')
            live = dict(zip(FIELDS, values))
            rows.append((pane, live, values[-1] if projection else ''))
            aid = live['agent_id']
            if ID.fullmatch(aid) and live['dead'] != '1' and live['shell'] != '1':
                ids[pane] = aid
                panes[aid] = pane
        if rows and not rows[0][0]:
            return rows, {}
        for path in root.glob('a????????????.json'):
            if ID.fullmatch(path.stem) and path.stem not in panes:
                path.unlink()
        updates = set_options(target, changes, unset) if target else {}
        records = {}
        for pane, live, _ in rows:
            if pane not in ids:
                continue
            if pane not in records:
                changed = updates if pane == target else {}
                live.update(changed)
                records[pane] = reconcile(root, pane, live, ids, changed)
            record = records[pane]
            # Keep display-only edges to retained dead panes in tmux.
            parent = live['parent']
            live.update(record)
            live['parent'] = panes.get(record['parent'], parent if parent not in ids else '')
            live['peers'] = ' '.join(panes[i] for i in record['peers'] if i in panes)
        return rows, records


def registry_cli(root, action, *args):
    import json
    if action in ('set', 'unset'):
        snapshot(root, target=args[0], changes=args[1:], unset=action == 'unset')
        return
    projection = args[0] if action in ('list', 'board') else ''
    rows, records = snapshot(root, projection)
    if action == 'json':
        print(json.dumps(list(records.values())))
    for pane, live, row in rows:
        if projection:
            view = row.split('\t')
            if pane in records:
                for idx, key in COLUMNS.items():
                    fallback = '0' if idx in (21, 22) else '-' if idx < 15 else ''
                    view[idx] = live[key] or fallback
                if action == 'board':
                    view[29:31] = [live['role'], live['mission']]
            print('\t'.join(view))
        elif action == 'get' and pane == args[0]:
            print('\t'.join(str(live.get(KEYS.get(k, k), '')) for k in args[1:]))
            return
        elif action == 'sweep':
            print(pane)
        elif action == 'ask':
            print('|'.join([pane, live['agent_id'], live['name'], live['mission'],
                            live['last_requester'], live['peers']]))


def main(action, *args):
    os.umask(0o077)
    if action == 'publish':
        root = Path(args[0])
        path = publish(root, dict(zip(META, args[1:])), sys.stdin.buffer.read())
        print(args[0] + '/' + str(path.relative_to(root)))
    elif action == 'import':
        for row in migrate(Path(args[0]), Path(args[1]), args[2]):
            print(*row, sep='\t')
    elif action == 'mail':
        transition(Path(args[1]), args[0])
    else:
        registry_cli(Path(args[0]), action, *args[1:])


if __name__ == '__main__':
    main(*sys.argv[1:])
