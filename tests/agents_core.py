"""Called by agents-core.sh with a verified private server."""
import io
import json
import os
import tempfile
from contextlib import redirect_stdout
from unittest.mock import patch
import subprocess
import sys
import unittest
from pathlib import Path

import tmux_agents_core as core
import tmux_agents_ask as ask
from tmux_agents_list import Graph, Pane, build, project, read_records

root = Path(sys.argv.pop())
registry = root / 'registry'
parent, child = 'a000000000001', 'a000000000002'


class AskTests(unittest.TestCase):
    def test_message_templates(self):
        token = 'm123456789abc'
        text = b'100% $HOME\n\xff\n'
        cases = [
            ('request', 'claude', '', "You are b. When done, reply with:\n"
             "tmux-ask --from b --reply a <<'MSG'\n<your reply>\nMSG"),
            ('request', 'codex', '--any ', 'You are b. When done, send a reply as one quoted argument '
             '(multi-line text is allowed): tmux-ask --from b --any  --reply a "answer". '
             'For a long report, use --reply a --summary "short summary" -- "full report" '
             'to retain the body and send only the summary plus a tmux-read pointer.'),
            ('notice', '', '', 'This is a notice. No reply or action is needed; carry on with what you were doing.'),
            ('reply', '', '', 'This is a reply. Do not answer it unless you have a new request.'),
        ]
        for kind, adapter, flags, footer in cases:
            with self.subTest(kind=kind, adapter=adapter):
                expected = (f'[{kind} from a to b via tmux-ask · {token}]\n'.encode() + text
                            + f'\n\n({footer})\n[end of {kind} from a to b]'.encode())
                self.assertEqual(ask.message_body(text, kind, 'a', 'b', token, flags, adapter), expected)
                # Queue-free paths must render the same bytes without Python.
                rendered = subprocess.check_output([
                    '/bin/bash', '-c', '. "$1"; shift; _message_body "$@"', 'test',
                    Path(ask.__file__).with_name('lib.sh'), kind, 'a', text, 'b', token, flags, adapter])
                self.assertEqual(rendered, expected)

    def test_empty_token(self):
        with patch.object(ask.os, 'urandom', return_value=bytes.fromhex('123456789abc')):
            self.assertEqual(ask.message_body(b'answer', 'reply', 'a', 'b', ''),
                             '[reply from a to b via tmux-ask · m123456789abc]\nanswer\n\n'
                             '(This is a reply. Do not answer it unless you have a new request.)\n'
                             '[end of reply from a to b]'.encode())

    def test_mode_and_log(self):
        for mode, kind, log in [([], 'request', 'request'), (['--reply'], 'reply', 'report'),
                                (['--notice'], 'notice', 'note'), (['--note'], 'note', 'note'),
                                (['--notice', '--reply'], 'notice', 'note')]:
            fields = ask.parse_ask(mode + ['peer', '--', 'literal', '--reply\n'])
            self.assertEqual(fields[4:6], [kind, log])
            self.assertEqual(fields[-3], 'literal --reply\n')
            self.assertEqual(fields[-1], '')
        with self.assertRaises(ValueError):
            ask.parse_ask(['--reply', '--note', 'peer'])

    def test_retention(self):
        token = 'm123456789abc'
        with patch.dict(os.environ, TMUX_ASK_MCP_ID=token):
            for args in [['--summary', 'brief', 'peer', 'full'],
                         ['peer', '--message-file', 'path', 'brief']]:
                self.assertEqual(ask.parse_ask(args)[-2:], [token, '\nRead the full message here: tmux-read ' + token])
        with tempfile.TemporaryDirectory() as tmp:
            core.retain_message(Path(tmp), token, b'full\n\n')
            with self.assertRaises(FileExistsError):
                core.retain_message(Path(tmp), token, b'other')
            self.assertEqual((Path(tmp) / (token + '.txt')).read_bytes(), b'full\n\n')

    def test_requester_changes_only_after_successful_request(self):
        with patch.object(core, 'transition') as ack, patch.object(core, 'registry_cli') as update:
            for kind in ('notice', 'reply'):
                core.acknowledge(Path('body'), registry, '%1', kind, parent)
            core.acknowledge(Path('body'), registry, '%1', 'request', '')
            update.assert_not_called()
            core.acknowledge(Path('body'), registry, '%1', 'request', parent)
            update.assert_called_once_with(registry, 'set', '%1', '@last_requester', parent)
            ack.side_effect = OSError
            with self.assertRaises(OSError):
                core.acknowledge(Path('body'), registry, '%1', 'request', child)
            self.assertEqual(update.call_count, 1)


class ListGraphTests(unittest.TestCase):
    def setUp(self):
        root = Pane('%0', 'main', False, 'idle', '-', 'work', '@0', 'a', True, False, '-', '-')
        child = root._replace(key='%1', aid='b', name='child', parent='%0',
                              window='@1', session='agents-project')
        leaf = child._replace(key='%2', aid='c', name='leaf', parent='%1', state='working')
        self.panes = {p.key: p for p in (root, child, leaf)}
        self.graph = Graph(self.panes, {'old': {'parent': 'c'}}, 'agents-')

    def test_hidden_ancestors_and_closed_parent(self):
        self.assertEqual(self.graph.record_window('old'), '@0')
        self.assertEqual(self.graph.in_window('@1'), {'%1', '%2'})
        self.assertEqual(self.graph.waits(), {'%1': ['leaf'], '%0': ['leaf']})

    def test_waits_stop_at_working_or_dead_parent(self):
        child = self.panes['%1']
        self.panes['%1'] = child._replace(state='working')
        self.assertEqual(self.graph.waits(), {'%0': ['child']})
        self.panes['%1'] = child._replace(dead=True)
        self.assertEqual(self.graph.waits(), {})

    def test_cycles_stop_and_fall_back_to_original(self):
        self.panes['%1'] = self.panes['%1']._replace(parent='%2')
        self.graph.records['old']['parent'] = 'old'
        self.assertEqual(self.graph.record_window('old'), '')
        self.assertEqual(self.graph.visible(self.panes['%2']).key, '%2')
        self.assertEqual(self.graph.in_window('@1'), {'%1', '%2'})
        self.assertEqual(self.graph.waits(), {'%1': ['leaf']})


class ListRecordTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.sessions = self.root / 'sessions'
        self.sessions.mkdir()

    def test_expiry_and_lock_lifetimes(self):
        for name, at in [('old', '99'), ('edge', '100'), ('unknown', 'bad')]:
            (self.sessions / name).write_text(f'closed={at}\n')
            (self.sessions / f'.record-{name}.lock').touch()
        for key in ('%0', '%1'):
            (self.sessions / f'.work-{key}.lock').touch()
        pane = Pane('%0', 'main', True, 'idle', '-', 'work', '@0', 'a', True, False, '-', '-')
        records, _ = read_records(self.root, {'%0': pane}, 100)
        self.assertEqual(set(records), {'edge', 'unknown'})
        self.assertEqual({p.name for p in self.sessions.iterdir()},
                         {'edge', 'unknown', '.record-edge.lock', '.record-unknown.lock',
                          '.work-%0.lock'})

    def test_unreadable_record_is_skipped(self):
        (self.sessions / 'bad').touch()
        with patch.object(Path, 'read_text', side_effect=PermissionError):
            self.assertEqual(read_records(self.root, {}, 100), ({}, []))

    def test_project_without_home_strips_one_slash(self):
        with patch.dict(os.environ, {}, clear=True):
            self.assertEqual(project('/missing/project/'), 'project')
            self.assertEqual(project('/missing/project//'), '-')

    def test_saved_rows_use_parent_scope_and_hide_live_duplicates(self):
        row = ['P', '%0', 'main'] + ['-'] * 26
        row[7], row[13], row[14], row[25] = 'agents-test', '@0', 'a', 'running'
        for aid, extra in [('a', 'id=live'), ('launcher', 'id=l\nlauncher=1'),
                           ('bridge', ''), ('child', 'id=c\nparent=bridge'),
                           ('away', 'id=z\nparent=missing')]:
            (self.sessions / aid).write_text(f'parent=a\nclosed=100\n{extra}\n')
        commands = self.root / 'commands'
        commands.mkdir()
        for key, parent, origin in [('running', 'a', '@0'), ('local', 'bridge', '@1'),
                                    ('fallback', 'missing', '@0'), ('other', 'missing', '@1')]:
            (commands / (key + '.record')).write_text(
                f'command_id={key}\nparent={parent}\norigin_window={origin}\n')

        def rows(scope):
            output = io.StringIO()
            with patch.object(core, 'projected_rows', return_value=[row]), redirect_stdout(output):
                build(str(self.sessions), '', 'agents', '@0', scope, '100', '1')
            return {tuple(line.split('\t')[:2]) for line in output.getvalue().splitlines()
                    if line.startswith(('R\t', 'C\t'))}

        local = {('R', 'child'), ('C', 'local'), ('C', 'fallback')}
        self.assertEqual(rows('window'), local)
        self.assertEqual(rows('all'), local | {('R', 'away'), ('C', 'other')})


class RegistryTests(unittest.TestCase):
    def test_lock_free_read_and_timeout(self):
        path = registry / (child + '.json')
        before = path.stat().st_mtime_ns
        cmd = [sys.executable, core.__file__]
        with core.locked(registry / '.lock'):
            output = subprocess.check_output(cmd + ['get', registry, '%1', '@state'], timeout=3)
            self.assertEqual(output.strip(), b'working')
            result = subprocess.run(cmd + ['set', registry, '%1', '@state', 'idle'],
                                    capture_output=True, timeout=10)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(b'lock timeout', result.stderr)
        self.assertNotIn(b'Traceback', result.stderr)
        self.assertEqual(path.stat().st_mtime_ns, before)

    def test_multiline_fields(self):
        cli = Path(core.__file__).with_name('tmux-agents')
        tmux = ['tmux', 'set', '-p', '-t', '%1']
        subprocess.check_call(tmux + ['@role', 'A\tB\nC'])
        subprocess.check_call(tmux + ['@mission', 'M1\tM2'])
        subprocess.check_call(tmux + ['@activity', 'alpha\nbeta\tgamma'])
        core.snapshot(registry, target='%0', changes=['@tracked', '1'])
        row = core.read_record(registry / (child + '.json'))
        self.assertEqual(row['agent_id'], child)
        data = subprocess.check_output([cli, 'board', '--json'])
        self.assertIn(b'alpha beta gamma', data)
        self.assertIn(b'A B C', data)
        self.assertIn(b'M1 M2', data)
        output = subprocess.check_output([sys.executable, core.__file__, 'sweep', registry])
        self.assertEqual(set(output.splitlines()), {b'%0', b'%1'})

    def test_format_is_opaque(self):
        from unittest.mock import patch
        fmt = '#{?@activity,#{@activity},-}'
        with patch('subprocess.check_output', return_value=b'') as call:
            core.pane_rows(fmt)
        arg = call.call_args.args[0][-1]
        self.assertIn(fmt, arg)
        self.assertEqual(core.clean_projection('P\t#{@role}\t#{@mission}', 'P\t\t\tM1',
                                               {'#{@role}': '\t'}), 'P\t \tM1')
        self.assertNotRegex(arg, r'[\r\n]')


    def test_concurrent_updates(self):
        path = registry / (child + '.json')
        inode = (registry / '.lock').stat().st_ino
        writers = [
            subprocess.Popen([sys.executable, core.__file__, 'set', registry, '%1', key, value])
            for key, value in [('@mission', 'M119'), ('@role', 'worker')]
        ]
        self.assertEqual([p.wait() for p in writers], [0, 0])
        row = json.loads(path.read_bytes())
        self.assertEqual((row['mission'], row['role']), ('M119', 'worker'))
        self.assertEqual((row['parent'], row['peers']), (parent, [parent]))
        self.assertEqual(row['address'], 'tmux:%1')
        self.assertEqual((registry / '.lock').stat().st_ino, inode)
        self.assertEqual(subprocess.check_output(
            ['tmux', 'display', '-p', '-t', '%1', '#{@mission} #{@role}']), b'M119 worker\n')

    def test_consumers_read_registry(self):
        path = registry / (child + '.json')
        row = core.read_record(path)
        row['name'] = 'file-child'
        row['mission'] = ''
        core.replace(path, json.dumps(row).encode())
        cli = Path(core.__file__).with_name('tmux-agents')
        self.assertIn(b'file-child', subprocess.check_output([cli, 'board', '--json']))
        self.assertIn(b'file-child', subprocess.check_output(
            ['env', 'FZF_PROMPT=agents · all windows> ', cli, '--list']))
        sent = subprocess.check_output([
            'env', 'TMUX_ASK_ENTER_DELAY=0', 'TMUX_ASK_IDLE_SECS=0', cli.with_name('tmux-ask'),
            '--from', 'renamed', 'file-child', 'registry-message',
        ])
        self.assertIn(b'sent request', sent)
        cur = root / 'mailbox' / child / 'cur'
        self.assertTrue(any(b'to_name=file-child' in p.read_bytes() for p in cur.glob('*.meta')))

    def test_file_and_stale_process(self):
        path = registry / (parent + '.json')
        row = core.read_record(path)
        row['name'] = 'from-file'
        core.replace(path, json.dumps(row).encode())
        self.assertEqual(core.snapshot(registry)[1]['%0']['name'], 'from-file')
        row['pid'] = '0'
        core.replace(path, json.dumps(row).encode())
        self.assertEqual(core.snapshot(registry)[1]['%0']['name'], 'renamed')


class MailTests(unittest.TestCase):
    def test_publish_and_ack(self):
        source = core.publish(root / "mail-test", dict(to_id=child, to_pane='%1'), b'hello\n')
        self.assertEqual(source.read_bytes(), b'hello\n')
        self.assertIn('to_id=' + child, source.with_suffix('.meta').read_text())
        core.transition(source, 'claim')
        core.transition(source, 'recover')
        core.transition(source, 'claim')
        core.transition(source, 'ack')
        cur = source.parent.parent / 'cur' / source.name
        self.assertEqual(cur.read_bytes(), b'hello\n')
        self.assertTrue(cur.with_suffix('.meta').exists())
        self.assertFalse(source.exists())

    def test_recover_for_locked_peer(self):
        box = core.mailbox(root / 'mail-test', child)
        source = box / 'new' / 'old-9.msg'
        for name in ('one-1.sending', 'two-1.msg.sending', 'other-9.sending'):
            (source.parent / name).write_bytes(b'original')
        core.transition(source, 'recover', '%1')
        for name in ('one-1.msg', 'two-1.msg', 'other-9.sending'):
            self.assertEqual((source.parent / name).read_bytes(), b'original')

    def test_locked_migration(self):
        q = root / 'legacy'
        q.mkdir()
        (q / '123-456-1.sending').write_bytes(b'old')
        (q / '123-456-1.meta').write_text(f'to_id={child}\nto_pane=%1\n')
        with core.locked(q / '.pane-1.lock'):
            self.assertEqual(list(core.migrate(q, root / "mail-test")), [])
        self.assertEqual(list(core.migrate(q, root / "mail-test")),
                         [('%1', f'{child}/new/123-456-1.msg')])
        self.assertEqual(list(core.migrate(q, root / "mail-test")), [])


if __name__ == '__main__':
    unittest.main()
