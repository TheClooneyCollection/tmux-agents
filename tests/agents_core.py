"""Called by agents-core.sh with a verified private server."""
import json
import subprocess
import sys
import unittest
from pathlib import Path

import tmux_agents_core as core

root = Path(sys.argv.pop())
registry = root / 'registry'
parent, child = 'a000000000001', 'a000000000002'


class RegistryTests(unittest.TestCase):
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
