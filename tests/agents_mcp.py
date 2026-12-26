"""Exercise the installed command shape over actual newline-framed pipes."""
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
import json
import os
from pathlib import Path
import subprocess
import sys

import tmux_agents_core as core

root = Path(sys.argv[1])
bin_dir = Path(core.__file__).parent


@contextmanager
def client(**env):
    settings = dict(os.environ)
    settings.pop('TMUX_PANE')
    settings.update(env)
    with subprocess.Popen([bin_dir / 'tmux-agents', 'mcp'], env=settings,
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as p:
        def raw(line):
            print(line, file=p.stdin, flush=True)
            return json.loads(p.stdout.readline())

        def rpc(method, **params):
            reply = raw(json.dumps(dict(jsonrpc='2.0', method=method, id=42, params=params)))
            assert reply['id'] == 42, reply
            return reply

        def call(tool, fail=False, **args):
            result = rpc('tools/call', name=tool, arguments=args)['result']
            assert result['isError'] == fail, result
            if fail:
                return result['content'][0]['text']
            return json.loads(result['content'][0]['text'])

        assert raw('{')['error']['code'] == -32700
        assert raw('[]')['error']['code'] == -32600
        assert rpc('initialize', protocolVersion='2025-06-18')['result']['capabilities'] == {'tools': {}}
        print('{"jsonrpc":"2.0","method":"notifications/initialized"}', file=p.stdin)
        assert {t['name'] for t in rpc('tools/list')['result']['tools']} >= {'send', 'register', 'inbox', 'whoami'}
        assert rpc('unknown')['error']['code'] == -32601
        assert rpc('tools/call', name='bad')['error']['code'] == -32602
        try:
            yield call
        finally:
            p.stdin.close()
            assert p.wait(timeout=5) == 0


def send(call, sender, to, text, kind='request', fail=False):
    return call('send', fail, to=to, text=text, kind=kind, **{'from': sender})


with client(TMUX_PANE='%99', TMUX_AGENTS_NAME='unregistered') as unknown:
    errors = [unknown('whoami', True), unknown('register', True, name='free')]
    for error in errors:
        assert 'unset TMUX_AGENTS_NAME TMUX_PANE' in error, errors


with client(TMUX_PANE='%0', TMUX_AGENTS_NAME='child') as wrong:
    wrong('whoami', True)
    wrong('register', True, name='unused')
with client(TMUX_AGENTS_NAME='missing') as stale:
    stale('whoami', True)
    stale('register', True, name='unused')
with client(TMUX_AGENTS_NAME='child') as impostor:
    impostor('whoami', True)
with client(TMUX_PANE='%0', TMUX_AGENTS_ID='a000000000001') as main, client(
        TMUX_PANE='%1', TMUX_AGENTS_ID='a000000000002', TMUX_AGENTS_NAME='child') as child:
    assert main('whoami')['name'] == 'main'
    assert child('whoami')['address'] == 'tmux:%1'
    mid = send(main, 'main', 'child', 'pane-only', 'notice')['id']
    assert any('message_id=' + mid in f.read_text()
               for f in (root / 'mailbox/a000000000002/cur').glob('*.meta'))
    assert child('inbox') == []
    with client(TMUX_AGENTS_MCP_PEERS='main') as remote:
        remote('whoami', True)
        remote('register', True, name='main')
        aid = remote('register', name='remote')['agent_id']
        ask = bin_dir / 'tmux-ask'
        for target, kind in [('remote', 'request'), (aid, 'reply')]:
            flags = [] if kind == 'request' else ['--reply']
            sent = subprocess.check_output([ask, '--from', 'main', *flags, target, 'from-pane'])
            item, = remote('inbox')
            assert item['id'].encode() in sent and item['text'] == 'from-pane', item
            assert item['kind'] == kind and remote('inbox', ack=item['id']) == []
        denied = subprocess.run([ask, '--from', 'child', aid, 'blocked'], capture_output=True)
        assert denied.returncode and b'not connected' in denied.stderr and not remote('inbox'), denied
        with client(TMUX_AGENTS_NAME='remote') as impostor:
            impostor('whoami', True)
            impostor('inbox', True)
        record = root / 'registry' / (aid + '.json')
        original = record.read_bytes()
        broken = json.loads(original)
        del broken['pid']
        core.replace(record, json.dumps(broken).encode())
        remote('whoami', True)
        core.replace(record, original)
        assert remote('whoami')['agent_id'] == aid
        send(remote, 'main', 'child', 'spoof', fail=True)
        send(remote, 'remote', 'child', 'disconnected', fail=True)
        send(remote, 'remote', 'main', 'quiet-mcp', 'note')
        assert any(b'quiet-mcp' in f.read_bytes() for f in (root / 'notes/a000000000001').glob('*.json'))
        send(remote, 'remote', 'main', 'hello-mcp')
        cur = root / 'mailbox/a000000000001/cur'
        body = next(f for f in cur.glob('*.msg') if 'hello-mcp' in f.read_text())
        assert 'from_id=' + aid in body.with_suffix('.meta').read_text()
        assert b'hello-mcp' in subprocess.check_output(['tmux','capture-pane','-pt','%0'])
        mid = send(main, 'main', 'remote', 'question')['id']
        mail = remote('inbox')
        assert mail[0]['id'] == mid
        assert mail == remote('inbox') and mail[0]['text'] == 'question'
        subprocess.run([bin_dir / 'tmux-ask', '--retry'], check=True)
        assert remote('inbox') == mail
        send(remote, 'remote', 'main', 'answer', 'reply')
        assert remote('inbox') == []
        assert not core.read_record(root / 'registry' / (aid + '.json'))['msg_waiting_since']
        send(main, 'main', 'remote', 'survive restart', 'note')
        mid = remote('inbox')[0]['id']
        with client() as other:
            other('register', True, name='remote')
    with client() as restarted:
        assert restarted('register', name='remote')['agent_id'] == aid
        assert restarted('inbox')[0]['id'] == mid
        restarted('inbox', True, ack='../bad')
        assert restarted('inbox', ack=mid) == restarted('inbox', ack=mid) == []

# Pure stdio clients need no tmux server. A reply leaves unrelated mail pending.
with client(TMUX='') as one, client(TMUX='', TMUX_AGENTS_MCP_PEERS='one') as two:
    one('register', name='one')
    two('register', name='two')
    send(one, 'one', 'two', 'first')
    send(one, 'one', 'two', 'second')
    send(two, 'two', 'one', 'answer', 'reply')
    assert [m['text'] for m in two('inbox')] == ['second']
    assert one('inbox')[0]['text'] == 'answer'

# Race two independent registrations for the same name under the core lock.
with client() as a, client() as b:
    def claim(c):
        try:
            return c('register', name='single')
        except AssertionError as error:
            assert 'name already live' in str(error), error
    with ThreadPoolExecutor(2) as pool:
        assert sum(bool(x) for x in pool.map(claim, [a, b])) == 1
# A pane and its linked wrapper can read each other's screens.
cli = bin_dir / 'tmux-agents'
peek = bin_dir / 'tmux-peek'
env = dict(os.environ, TMUX_AGENTS_NAME='wrapped', TMUX_AGENTS_MCP_PEERS='main')
code = "import os; print(os.environ['TMUX_AGENTS_SOCK'], flush=True); input()"
with subprocess.Popen([cli, 'run', sys.executable, '-c', code], env=env,
                      stdin=subprocess.PIPE, stdout=subprocess.PIPE) as wrapper:
    try:
        assert wrapper.stdout is not None
        path = wrapper.stdout.readline().strip()
        assert path.endswith(b'.sock')
        assert path in subprocess.check_output([peek, '--from', 'main', 'wrapped'])
        assert path in subprocess.check_output([cli, 'status', '--from', 'main', 'wrapped'])
        denied = subprocess.run([peek, '--from', 'child', 'wrapped'], capture_output=True)
        assert denied.returncode and b'not connected' in denied.stderr, denied
        env.pop('TMUX_PANE')
        env['TMUX_AGENTS_SOCK'] = path.decode()
        assert b'hello-mcp' in subprocess.check_output([peek, 'main'], env=env)
    finally:
        wrapper.terminate()
print('PASS: MCP protocol, identity, delivery, acknowledgments and registration lock')
