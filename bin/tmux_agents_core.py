"""Server-scoped registry and mailbox. Python 3.9+, standard library only."""
from __future__ import annotations
import fcntl
import os
import re
import sys
import time
from contextlib import contextmanager, nullcontext
from pathlib import Path
from typing import Any, Iterator, Optional, Sequence, Union, overload, TYPE_CHECKING

if TYPE_CHECKING:
    from socket import socket
    Record = dict[str, Any]
    Rows = list[tuple[str, Record, str]]

ID = re.compile(r'a[0-9a-f]{12}')
META = 'from_id to_id from_pane from_name to_pane to_name kind queued_at message_id'.split()


@contextmanager
def locked(path: Path, wait: bool = True, *, directory: bool = False) -> Iterator[None]:
    """Same stable inode and timeout as lib.sh with_lock."""
    path.parent.mkdir(parents=True, exist_ok=True, mode=0o777 if directory else 0o700)
    # Mission writers (including older shell clients) coordinate via mkdir.
    if directory:
        for attempt in range(21):
            try:
                path.mkdir()
                break
            except OSError as error:
                if not wait or attempt == 20:
                    raise TimeoutError(str(path)) from error
                time.sleep(.1)
        try:
            yield
        finally:
            path.rmdir()
        return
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


class TemporaryRecordError(OSError):
    """Could not create the staging file for an atomic replacement."""


def replace(path: Path, data: bytes, tmp: Optional[Path] = None, *, mode: Optional[int] = None) -> None:
    stage = (tmp or path.parent) / f'.{path.name}.{os.urandom(8).hex()}'
    try:
        fd = os.open(stage, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    except OSError as error:
        raise TemporaryRecordError(*error.args) from error
    try:
        with os.fdopen(fd, 'wb') as out:
            out.write(data)
            if mode is not None:
                os.fchmod(out.fileno(), mode)
        stage.replace(path)
    finally:
        stage.unlink(missing_ok=True)


def mailbox(root: Path, aid: str) -> Path:
    if not ID.fullmatch(aid):
        raise ValueError('invalid recipient')
    box = root / aid
    for sub in ('tmp', 'new', 'cur'):
        (box / sub).mkdir(mode=0o700, parents=True, exist_ok=True)
    return box


def store(box: Path, stem: str, state: str, body: bytes, metadata: bytes) -> Path:
    dest = box / 'new' / stem
    replace(Path(f'{dest}.meta'), metadata, box / 'tmp')
    path = Path(f'{dest}.{state}')
    replace(path, body, box / 'tmp')
    return path


def publish(root: Path, fields: dict[str, str], body: bytes) -> Path:
    box = mailbox(root, fields['to_id'])
    pane = fields['to_pane'].removeprefix('%')
    if pane and not re.fullmatch('[0-9]+', pane):
        raise ValueError('invalid pane')
    meta = ''.join(f'{k}={fields.get(k, "")}\n' for k in META).encode()
    with locked(box / '.publish.lock'):
        if not pane:
            stem = fields['message_id']
            if not re.fullmatch('m[0-9a-f]{12}', stem):
                raise ValueError('invalid mailbox message id')
            if any((box / sub / (stem + '.msg')).exists() for sub in ('new', 'cur')):
                raise ValueError('duplicate mailbox message id')
            return store(box, stem, 'msg', body, meta)
        while True:
            stem = f'{int(time.time())}-{os.getpid():06d}-{pane}'
            if not (box / 'new' / (stem + '.meta')).exists() and not (box / 'cur' / (stem + '.msg')).exists():
                return store(box, stem, 'msg', body, meta)
            time.sleep(1)


def transition(source: Path, action: str, peer: Optional[str] = None) -> None:
    """Caller owns the pane delivery lock throughout paste and ack."""
    sending = source.with_suffix('.sending')
    if action in ('ack', 'ack-unclaimed'):
        cur = source.parent.parent / 'cur' / source.name
        (sending if action == 'ack' else source).replace(cur)
        meta = source.with_suffix('.meta')
        if meta.exists():
            meta.replace(cur.with_suffix('.meta'))
    elif action == 'recover':
        pane = peer.removeprefix('%') if peer else source.stem.split('-')[-1]
        if not pane.isdecimal():
            raise ValueError('invalid recovery pane')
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


def migrate_one(path: Path, root: Path, held: str) -> Optional[tuple[str, str]]:
    match = re.fullmatch(r'([\w.-]+?)\.(msg|(?:msg\.)?sending|undelivered)', path.name, re.ASCII)
    if not match or not path.is_file():
        return None
    stem, state = match.groups()
    meta = path.parent / (stem + '.meta')
    if not meta.is_file():
        return None
    raw = meta.read_bytes()
    fields = dict(line.split(b'=', 1) for line in raw.splitlines() if b'=' in line)
    aid = os.fsdecode(fields.get(b'to_id', b''))
    if not ID.fullmatch(aid):
        return None
    m = re.fullmatch(r'%([0-9]+)', os.fsdecode(fields.get(b'to_pane', b''))) or re.search(r'-([0-9]+)$', stem)
    if not m and state != 'undelivered':
        return None
    pane = m[1] if m else ''
    guard = locked(path.parent / f'.pane-{pane}.lock', False) if pane and held != '%' + pane else nullcontext()
    with guard:
        if not path.is_file() or meta.read_bytes() != raw:
            return None
        box = mailbox(root, aid)
        state = 'msg' if state.endswith('sending') else state
        dest = box / 'new' / f'{stem}.{state}'
        body = path.read_bytes()
        with locked(box / '.publish.lock'):
            if (box / 'cur' / (stem + '.msg')).exists():
                return None
            for suffix in ('msg', 'sending', 'msg.sending', 'undelivered'):
                other = box / 'new' / f'{stem}.{suffix}'
                if other.exists() and (other != dest or other.read_bytes() != body):
                    return None
            side = dest.with_suffix('.meta')
            if side.exists() and side.read_bytes() != raw:
                return None
            if not dest.exists():
                store(box, stem, state, body, raw)
            path.unlink()
            meta.unlink()
        if state == 'msg':
            return '%' + pane, str(dest.relative_to(root))
    return None


def migrate(queue: Path, root: Path, held: str = '') -> Iterator[tuple[str, str]]:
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


def read_record(path: Path) -> Record:
    import json
    try:
        record = json.loads(path.read_bytes())
        if isinstance(record, dict) and record.get('agent_id') == path.stem:
            return record
    except (FileNotFoundError, ValueError):
        pass
    return {}


def reconcile(root: Path, pane: str, live: Record, ids: dict[str, str],
              changed: dict[str, str], persist: bool = True) -> Record:
    """Writers hold .lock. Convert option references before persisting."""
    import json
    path = root / (ids[pane] + '.json')
    old = read_record(path)
    address = 'tmux:' + pane
    if old.get('address') != address or old.get('pid') != live['pid']:
        old = {}
    # Hooks and older clients still write pane options. Import deltas against
    # the last mirror, preserving independent changes made through the file.
    mirror: Record = {k: live[k] for k in OPTIONS}
    mirror['parent'] = ids.get(live['parent'], '')
    mirror['peers'] = [ids[p] for p in live['peers'].split() if p in ids]
    record = dict(old)
    previous = old.get('_mirror') or {}
    for key, value in mirror.items():
        if key in changed or key not in old or previous.get(key, value) != value:
            record[key] = value
    record.update({k: live[k] for k in PROCESS})
    record.update(address=address, alive=True, _mirror=mirror)
    if persist and record != old:
        replace(path, json.dumps(record).encode())
    return record


def set_options(target: str, changes: Sequence[str], unset: bool) -> dict[str, str]:
    import subprocess
    if not re.fullmatch(r'%[0-9]+', target) or not changes or (not unset and len(changes) % 2):
        raise ValueError('invalid pane or option pairs')
    pairs = [(k, '') for k in changes] if unset else zip(changes[::2], changes[1::2])
    commands: list[str] = []
    updated = {}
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


def clean(value: str) -> str:
    return value.translate({9: 32, 10: 32, 13: 32})


def clean_projection(fmt: str, view: str, unsafe: dict[str, str]) -> str:
    """Clean rendered fields in place without treating a literal tab in one
    field as a column separator or replacing separators in unrelated columns.
    """
    columns = []
    for expr in fmt.split('\t'):
        raw = unsafe.get(expr)
        if raw is not None and view.startswith(raw):
            columns.append(clean(raw))
            view = view[len(raw) + 1:]
        else:
            value, _, view = view.partition('\t')
            columns.append(clean(value))
    return '\t'.join(columns)


def pane_rows(projection: str = '', pane: str = '') -> Rows:
    """Frame fields before cleaning them. A path or option can contain tabs
    and newlines. The caller's format is an opaque final field.
    """
    import subprocess
    sep = os.urandom(12).hex()
    end = 'end-' + sep
    fmt = sep.join('#{' + v + '}' for v in ('pane_id', *FIELDS.values()))
    if projection:
        fmt += sep + projection
    command = ['display-message', '-p', '-t', pane] if pane else ['list-panes', '-a']
    raw = os.fsdecode(subprocess.check_output(['tmux', *command, '-F', fmt + end]))
    if projection and raw.startswith('P\t'):
        # Already projected board input has no registration metadata.
        return [('', {}, line) for line in raw.splitlines()]
    rows = []
    for line in raw.split(end + '\n'):
        if not line.strip():
            continue
        ident, *values = line.split(sep)
        if not re.fullmatch(r'%[0-9]+', ident) or len(values) != len(FIELDS) + bool(projection):
            raise ValueError('invalid pane snapshot')
        view = values.pop() if projection else ''
        live, unsafe = {}, {}
        for key, value in zip(FIELDS, values):
            live[key] = clean(value)
            if view and live[key] != value:
                field = FIELDS[key]
                token = '#{' + field + '}'
                unsafe[token] = value
                unsafe['#{?' + field + ',' + token + ',-}'] = value
        if unsafe:
            view = clean_projection(projection, view, unsafe)
        rows.append((ident, live, view))
    return rows


def snapshot(root: Path, projection: str = '', target: str = '',
             changes: Sequence[str] = (), unset: bool = False, read: str = '',
             links: bool = False, held: bool = False) -> tuple[Rows, dict[str, Record]]:
    """Readers use atomic files. Only writers reconcile and prune under flock."""
    with nullcontext() if read or held else locked(root / '.lock'):
        rows = pane_rows(projection, '' if links else read)
        ids, panes = {}, {}
        for pane, live, _ in rows:
            if not pane:
                return rows, {}
            aid = live['agent_id']
            if ID.fullmatch(aid) and live['dead'] != '1' and live['shell'] != '1':
                ids[pane] = aid
                panes[aid] = pane
        if not read and not target:
            for path in root.glob('a????????????.json'):
                if ID.fullmatch(path.stem) and path.stem not in panes:
                    if not read_record(path).get('address', '').startswith(('mailbox:', 'unix:')):
                        path.unlink()
        updates = set_options(target, changes, unset) if target else {}
        records = {}
        for pane, live, _ in rows:
            if pane not in ids or ((read or target) and pane != (read or target)):
                continue
            if pane not in records:
                changed = updates if pane == target else {}
                live.update(changed)
                records[pane] = reconcile(root, pane, live, ids, changed, persist=not read)
            record = records[pane]
            # Keep display-only edges to retained dead panes in tmux.
            parent = live['parent']
            live.update(record)
            live['parent'] = panes.get(record['parent'], parent if parent not in ids else '')
            live['peers'] = ' '.join(panes[i] for i in record['peers'] if i in panes)
        return rows, records


def registry_rows(root: Path, action: str, projection: str) -> tuple[Rows, dict[str, Record]]:
    with locked(root / '.lock'):
        direct = root.parent.name == 'direct' and not os.getenv('TMUX')
        rows, records = ([], {}) if direct else snapshot(root, projection, held=True)
        if action in ('json', 'board', 'list', 'names'):
            for r in registrations(root, records):
                if not r['address'].startswith('unix:'):
                    continue
                aid = r['agent_id']
                records[aid] = r
                if projection:
                    view = ['-'] * len(projection.split('\t'))
                    view[:4] = ['P', aid, r['name'], '0']
                    view[7:11] = ['direct', '-', clean(r['cwd']), 'direct']
                    view[14], view[23], view[28] = aid, '0', '80' if action == 'board' else '0'
                    rows.append((aid, r, '\t'.join(view)))
    return rows, records


def projected_rows(root: Path, action: str, projection: str) -> Iterator[list[str]]:
    rows, records = registry_rows(root, action, projection)
    for pane, live, row in rows:
        view = row.split('\t')
        if pane in records:
            for idx, key in COLUMNS.items():
                fallback = '0' if idx in (21, 22) else '-' if idx < 15 else ''
                view[idx] = live.get(key) or fallback
            if live.get('address', '').startswith('unix:') and live.get('kind') in ('claude', 'codex'):
                view[22] = '1'
            if action == 'board':
                view[29:31] = [live['role'], live['mission']]
        yield view


def registry_cli(root: Path, action: str, *args: str) -> None:
    import json
    if action in ('set', 'unset'):
        snapshot(root, target=args[0], changes=args[1:], unset=action == 'unset')
        return
    projection = args[0] if action in ('list', 'board') else ''
    if action == 'get':
        links = any(k in ('@parent', '@peers', 'parent', 'peers') for k in args[1:])
        rows, records = snapshot(root, read=args[0], links=links)
    else:
        if projection:
            for view in projected_rows(root, action, projection):
                print('\t'.join(view))
            return
        rows, records = registry_rows(root, action, projection)
    if action == 'names':
        for r in records.values():
            print(r['name'], r['kind'], clean(r['cwd']), sep='\t')
        return
    if action == 'json':
        print(json.dumps(list(records.values())))
    for pane, live, row in rows:
        if action == 'get' and pane == args[0]:
            print('\t'.join(str(live.get(KEYS.get(k, k), '')) for k in args[1:]))
            return
        elif action == 'sweep':
            print(pane)
        elif action == 'ask':
            print('|'.join([pane, live['agent_id'], live['name'], live['mission'],
                            live['last_requester'], live['peers']]))


def acknowledge(source: Path, registry: Path, peer: str, kind: str, sender: str) -> None:
    """Only a successfully delivered request changes the nameless reply target."""
    transition(source, 'ack')
    if kind == 'request' and sender:
        registry_cli(registry, 'set', peer, '@last_requester', sender)


def retain_message(directory: Path, token: str, text: bytes) -> None:
    if not re.fullmatch('m[0-9a-f]{12}', token):
        raise ValueError('invalid message id')
    with (directory / (token + '.txt')).open('xb') as stream:
        stream.write(text)


def message_target(record: Record, target: str) -> bool:
    return bool(record['name'] == target or record['address'] == 'mailbox:' + target)


def wrapper_peers(pane: str, sender: str, ids: str, only_me: str) -> None:
    root = state_root() / 'registry'
    with locked(root / '.lock'):
        panes = snapshot(root, held=True)[1] if os.getenv('TMUX') else {}
        live = registrations(root, panes)
    if pane:
        me = panes.get(pane)
        if not me:
            return
    else:
        address = 'unix:' + os.environ['TMUX_AGENTS_SOCK']
        me = next((r for r in live if r['address'] == address
                   and r['name'] == os.getenv('TMUX_AGENTS_NAME')), None)
        if not me or sender and sender != me['name']:
            sys.exit('invalid wrapper identity')
        if only_me == '1':
            print(me['name'])
            return
        print(f"you: {me['name']} (direct)" + (" ID " + me['agent_id'] if ids == '1' else ''))
    for peer in live:
        address = peer['address']
        if pane and not address.startswith('unix:'):
            continue
        if me['agent_id'] not in peer['peers'] and peer['agent_id'] not in me['peers']:
            continue
        target = address[5:] if address.startswith('tmux:') else '-'
        fields = [peer['agent_id']] if ids == '1' else []
        print(*fields, peer['name'], target, clean(peer['kind']), address.split(':')[0], sep='\t')


def main(action: str, *args: str) -> None:
    os.umask(0o077)
    if action == 'retain':
        try:
            retain_message(Path(args[0]), args[1], sys.stdin.buffer.read())
        except OSError as exc:
            sys.exit(f'cannot save message: {exc.strerror}')
    elif action == 'delivered':
        acknowledge(Path(args[0]), Path(args[1]), *args[2:])
    elif action == 'wrapper-peers':
        wrapper_peers(*args)
    elif action in ('wrapped', 'direct-target'):
        root = Path(args[0]) if args[0] else state_root() / 'registry'
        with locked(root / '.lock'):
            for r in registrations(root, {}):
                if action == 'direct-target' and message_target(r, args[1]):
                    return
                if action == 'wrapped' and r['address'].startswith('unix:') and r['name'] == args[1]:
                    return
            sys.exit(1)
    elif action == 'names':
        registry_cli(state_root() / 'registry', action)
    elif action == 'publish':
        root = Path(args[0])
        metadata = dict(zip(META, args[1:]))
        body = sys.stdin.buffer.read()
        # Retry republishes the original bytes, including legacy headers.
        if len(args) > len(META) + 1:
            from tmux_agents_ask import message_body
            body = message_body(body, metadata['kind'], metadata['from_name'], metadata['to_name'],
                                metadata['message_id'], *args[1 + len(META):])
        path = publish(root, metadata, body)
        print(args[0] + '/' + str(path.relative_to(root)))
    elif action == 'import':
        for row in migrate(Path(args[0]), Path(args[1]), args[2]):
            print(*row, sep='\t')
    elif action == 'mail':
        transition(Path(args[1]), args[0], *args[2:])
    else:
        registry_cli(Path(args[0]), action, *args[1:])


def state_root() -> Path:
    state = Path(os.getenv('XDG_STATE_HOME') or Path.home() / '.local/state')
    return state / 'tmux-agents' / (Path(os.getenv('TMUX', '').split(',')[0]).name or 'direct')


def socket_dir() -> Path:
    import stat
    base = Path(f'/tmp/tmux-agents-{os.getuid()}')
    for path in (base, base / 'run'):
        path.mkdir(mode=0o700, exist_ok=True)
        info = path.lstat()
        if (not stat.S_ISDIR(info.st_mode) or info.st_uid != os.getuid()
                or (path == base and info.st_mode & 0o022)
                or (path != base and stat.S_IMODE(info.st_mode) != 0o700)):
            raise PermissionError(f'unsafe socket directory: {path}')
    return base / 'run'


def same_user(conn: socket) -> bool:
    import socket
    import struct
    if hasattr(socket, 'SO_PEERCRED'):
        uid: int = struct.unpack('iII', conn.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))[1]
    else:
        import ctypes
        user, gid = ctypes.c_uint(), ctypes.c_uint()
        if ctypes.CDLL(None).getpeereid(conn.fileno(), ctypes.byref(user), ctypes.byref(gid)):
            return False
        uid = user.value
    return uid == os.getuid()


def wake(address: str) -> None:
    import socket
    with socket.socket(socket.AF_UNIX) as client:
        client.settimeout(1)
        client.connect(address[5:])
        if not same_user(client):
            raise PermissionError('wrong socket owner')


@overload
def registrations(root: Path, panes: dict[str, Record], name: None = ...,
                  peers: Sequence[str] = ..., listener: Optional[socket] = ...,
                  kind: str = ...) -> list[Record]: ...


@overload
def registrations(root: Path, panes: dict[str, Record], name: str,
                  peers: Sequence[str] = ..., listener: Optional[socket] = ...,
                  kind: str = ...) -> Record: ...


def registrations(root: Path, panes: dict[str, Record], name: Optional[str] = None,
                  peers: Sequence[str] = (), listener: Optional[socket] = None,
                  kind: str = 'mcp') -> Union[list[Record], Record]:
    """Caller holds registry .lock. Retain offline records for same-name registration and mailbox reuse."""
    import json
    live = list(panes.values())
    previous = None
    for path in root.glob('a????????????.json'):
        record = read_record(path)
        address = record.get('address', '')
        wrapped = address.startswith('unix:')
        if not ID.fullmatch(path.stem) or not (wrapped or address == 'mailbox:' + path.stem):
            continue
        if record['alive']:
            try:
                os.kill(int(record['pid']), 0)
                if wrapped and not Path(address[5:]).is_socket():
                    raise ProcessLookupError
            except (ProcessLookupError, PermissionError):
                if wrapped and Path(address[5:]) == socket_dir() / (path.stem + '.sock'):
                    Path(address[5:]).unlink(missing_ok=True)
                record.update(alive=False, peers=[], pid=None)
                replace(path, json.dumps(record).encode())
        if record['alive']:
            live.append(record)
        elif name == record['name']:
            previous = record
    if name is None:
        return live
    if any(r['name'] == name for r in live):
        raise ValueError('name already live')
    links = []
    for peer in peers:
        matches = [r['agent_id'] for r in live if r['name'] == peer]
        if len(matches) != 1:
            raise ValueError('missing or ambiguous configured peer: ' + peer)
        links.extend(matches)
    aid = previous['agent_id'] if previous else 'a' + os.urandom(6).hex()
    record = dict(agent_id=aid, address='mailbox:' + aid, alive=True, name=name,
                  peers=links, pid=os.getpid(), kind=kind, cwd=os.getcwd(),
                  session='', role='', mission='', parent='', member='', state='idle')
    if listener is not None:
        sock = socket_dir() / (aid + '.sock')
        sock.unlink(missing_ok=True)
        listener.bind(str(sock))
        listener.listen()
        record.update(address='unix:' + str(sock), started=str(int(time.time())))
    replace(root / (aid + '.json'), json.dumps(record).encode())
    return record


def pending(root: Path, agent: Record, ack: Optional[str] = None,
            reply_to: Optional[str] = None, read: bool = True) -> list[Record]:
    """Serialize with publication. An answer consumes one matching request."""
    import json
    box = mailbox(root / 'mailbox', agent['agent_id'])
    with locked(box / '.publish.lock'):
        messages: list[Record] = []
        for path in sorted((box / 'new').glob('m*.msg'), key=lambda p: p.stat().st_mtime_ns):
            meta = dict(line.split('=', 1) for line in path.with_suffix('.meta').read_text().splitlines())
            messages.append(dict(id=path.stem, kind=meta['kind'], sender=meta['from_name'],
                                 from_id=meta['from_id'], queued_at=int(meta['queued_at']),
                                 text=path.read_bytes().decode() if read else None))
        if reply_to:
            ack = next((m['id'] for m in messages if m['kind'] == 'request'
                        and m['from_id'] == reply_to), None)
        if ack:
            if not re.fullmatch('m[0-9a-f]{12}', ack):
                raise ValueError('invalid message ID')
            path = box / 'new' / (ack + '.msg')
            if path.exists():
                transition(path, 'ack-unclaimed')
            elif not (box / 'cur' / path.name).exists():
                raise ValueError('unknown message ID')
            messages = [m for m in messages if m['id'] != ack]
        waiting = str(messages[0]['queued_at']) if messages else ''
        if agent.get('msg_waiting_since') != waiting:
            agent['msg_waiting_since'] = waiting
            replace(root / 'registry' / (agent['agent_id'] + '.json'), json.dumps(agent).encode())
        return messages


if __name__ == '__main__':
    try:
        main(*sys.argv[1:])
    except TimeoutError as error:
        sys.exit(f'tmux-agents: {error}')
