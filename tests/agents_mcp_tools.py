"""Exercise MCP tools over stdio with live private pane IDs and cat agents."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import subprocess
import sys

root = Path(sys.argv[1])
cli = Path(__file__).resolve().parents[1] / 'bin' / 'tmux-agents'
project = os.getcwd()
pane = dict(TMUX_PANE='%0', TMUX_AGENTS_ID='a000000000001')
writes = {'mission_add', 'mission_set', 'mission_log', 'mission_done'}
reads = {'board', 'mission', 'agent_status', 'whoami'}
# --version prints "tmux-agents 4.0.0-dev (abc1234)"; MCP reports the same version.
release = subprocess.check_output([cli, '--version'], text=True).split()[1]


@contextmanager
def client(version='2025-06-18', **env):
    settings = dict(os.environ)
    settings.pop('TMUX_PANE')
    settings.update(env)
    with subprocess.Popen([cli, 'mcp'], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          text=True, env=settings) as p:
        def rpc(method, **params):
            print(json.dumps(dict(jsonrpc='2.0', id=1, method=method, params=params)), file=p.stdin, flush=True)
            return json.loads(p.stdout.readline())['result']

        modern = version >= '2025-06-18'
        info = rpc('initialize', protocolVersion=version)
        assert info['protocolVersion'] == version and info['serverInfo']['version'] == release, info
        tools = {t['name']: t for t in rpc('tools/list')['tools']}
        dispatch = {'mission_send'} if env.get('TMUX_AGENTS_MCP_DISPATCH') == '1' else set()
        assert set(tools) == reads | writes | dispatch | {'notes', 'register', 'send', 'inbox'}
        for name, t in tools.items():
            assert ('outputSchema' in t) == modern
            read = name in reads
            assert t['annotations'] == dict(readOnlyHint=read, destructiveHint=False,
                                            idempotentHint=read), (name, t['annotations'])

        def call(tool, error='', **args):
            result = rpc('tools/call', name=tool, arguments=args)
            value = json.loads(result['content'][0]['text'])
            assert result['isError'] == bool(error), (tool, result)
            if error:
                assert value['code'] == error and value['message'] and value['hint'], value
            elif modern:
                data = result['structuredContent']
                assert data == (dict(messages=value) if tool == 'inbox' else value)
                assert set(tools[tool]['outputSchema']['required']) <= data.keys()
            else:
                assert 'structuredContent' not in result
            return value
        try:
            yield call
        finally:
            p.stdin.close()
            assert p.wait(timeout=5) == 0


with client(TMUX='') as direct:
    direct('register', name='separate')
    direct('notes')
    direct('board', project=project)

with client() as anon:
    anon('board', 'invalid_arguments')
    anon('mission', 'invalid_arguments', id='M1')
    anon('mission_send', 'refused', id='M1', text='disabled')
    anon('agent_status', 'register_first', name='main', lines=1)
    assert anon('agent_status', name='main')['agents'][0]['name'] == 'main'
    anon('agent_status', 'not_found', name='missing')
    for tool, args in [('notes', {}), ('inbox', {}), ('mission_add', dict(title='no')),
                       ('mission_log', dict(id='M1', text='no')), ('mission_set', dict(id='M1', goal='no')),
                       ('mission_done', dict(id='M1', text='no')),
                       ('send', {'from': 'main', 'to': 'child', 'text': 'no', 'kind': 'note'})]:
        anon(tool, 'register_first', **args)
    anon('register', name='desk')
    anon('agent_status', 'not_connected', name='main', lines=1)
    anon('mission_add', 'invalid_arguments', title='missing project')
    anon('notes')
    assert anon('inbox') == []
    assert anon('mission_add', title='Desktop', project=project)['id'] == 'M1'

for aid in ('', 'a000000000002'):
    with client(TMUX_PANE='%0', TMUX_AGENTS_ID=aid) as bad:
        hint = bad('whoami', 'untrusted_pane')['hint']
        assert 'tmux-agents start claude|codex' in hint, hint
        bad('board', 'untrusted_pane', project=project)
        bad('mission', 'untrusted_pane', project=project, id='M1')
        bad('agent_status', 'untrusted_pane', name='main')
wrapper = subprocess.check_output(['tmux', 'new-window', '-dP', '-F', '#{pane_id}', 'cat'], text=True).strip()
subprocess.run([cli, '--codex-pins', 'codex'], env=dict(os.environ, TMUX_PANE=wrapper),
               stdout=subprocess.DEVNULL, check=True)
pin = subprocess.check_output(['tmux', 'show', '-pqv', '-t', wrapper, '@agent_id'], text=True).strip()
with client(TMUX_PANE=wrapper, TMUX_AGENTS_ID=pin) as unnamed:
    for tool in ('whoami', 'board'):
        hint = unnamed(tool, 'unnamed_pane')['hint']
        assert 'tmux-agents start codex' in hint, hint
subprocess.run(['tmux', 'kill-pane', '-t', wrapper], check=True)
with client(**pane, TMUX_AGENTS_NAME='child') as wrong:
    wrong('board', 'ambiguous_identity')
with client(**pane, TMUX_AGENTS_MCP_DISPATCH='1') as main:
    sessions = root / 'sessions'
    sessions.mkdir(exist_ok=True)
    record = sessions / pane['TMUX_AGENTS_ID']
    for kind in ('claude', 'custom-profile'):
        record.write_text(f'kind={kind}\n')
        row = main('agent_status')['agents'][0]
        assert row['kind'] == kind, row
    record.unlink()
    for prefix in ('claude', 'codex'):
        name = f'{prefix}-child'
        subprocess.check_call(['tmux', 'set', '-p', '-t', '%1', '@agent', name])
        row = main('agent_status', name=name)['agents'][0]
        assert row['kind'] == prefix, row
    subprocess.check_call(['tmux', 'set', '-p', '-t', '%1', '@agent', 'child'])
    main('agent_status', 'invalid_arguments', lines=21)
    main('agent_status', 'invalid_arguments', lines=True)
    main('mission_add', 'invalid_arguments', title='bad', status='unknown')
    main('mission_log', 'invalid_arguments', id='M1', text='bad', **{'from': 'child'})
    main('mission', 'not_found', id='M999')
    logged = main('mission_log', id='M1', text='--from child', kind='decision')
    assert logged['text'] == 'M1 logged decision', logged
    assert 'main\tdecision\t--from child' in main('mission', id='M1')['text']
    mid = main('mission_add', title='Test', docs=['README.md'])['id']
    edited = main('mission_set', id=mid, owner='child', status='active', remove_docs=['README.md'], goal='Work')
    assert edited['text'] == f'{mid} updated status=active owner=child goal=Work remove_docs=README.md', edited
    subprocess.check_call(['tmux', 'set', '-p', '-t', '%1', '@role', 'interface'])
    guard = next((root.parent / 'missions').glob('*/M1.mission')).parent / f'.send-{mid}.lock'
    guard.mkdir()
    try:
        main('mission_send', 'busy', id=mid, text='busy')
    finally:
        guard.rmdir()
    assert 'sent to child' in main('mission_send', id=mid, text='Testing', base='dev')['text']
    assert main('agent_status', name='child', lines=20)['agents'][0]['screen']
    with client(TMUX_PANE='%1', TMUX_AGENTS_ID='a000000000002') as child:
        child('send', **{'from': 'child', 'to': 'main', 'text': 'quiet', 'kind': 'note'})
    assert 'quiet' in main('notes', since='1h', keep_unread=True)['text']
    assert 'quiet' in main('notes')['text'] and 'quiet' not in main('notes')['text']
    assert main('mission_done', id=mid, text='finished')['text'] == f'{mid} status=done'
    subprocess.check_call(['tmux', 'set', '-p', '-t', '%0', '@agent_id', 'a000000000003'])
    main('mission_add', 'untrusted_pane', title='stale')

with client() as reader:
    assert 'finished' in reader('mission', project=project, id=mid, log=1)['text']
    assert reader('board', project=project, all=True)['projects']
with client('2025-03-26') as old:
    assert 'owner=desk' in old('mission', project=project, id='M1')['text']
print('PASS: MCP tools, protocol versions, dispatch, identity and anonymous reads')
