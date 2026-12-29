"""Mission transitions and compatibility with shell directory locks."""
import io
import os
import signal
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import tmux_agents_mission as mission


class MissionState(unittest.TestCase):
    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.path = self.root / 'M1.mission'
        self.log = self.path.with_suffix('.log')
        self.path.write_bytes(b'id=M1\nstatus=needs-decision\nfuture=a=\\b\xff\nupdated=1\n')

    def test_tasks_use_project_lock_and_atomic_publish(self) -> None:
        tasks = self.path.with_suffix('.tasks')
        lock = self.root / '.lock'
        with patch.object(mission, 'shell', return_value=str(self.root)):
            lock.mkdir()
            with patch('time.sleep'), self.assertRaisesRegex(SystemExit, 'busy or stale'):
                mission.run('task', 'add', 'M1', 'First')
            self.assertFalse(tasks.exists())
            lock.rmdir()
            with patch('sys.stdout', new_callable=io.StringIO):
                mission.run('task', 'add', 'M1', 'First')
            before = tasks.read_bytes(), self.log.read_bytes()
            with patch.object(mission, 'replace', side_effect=OSError) as publish, self.assertRaisesRegex(
                    SystemExit, 'cannot publish mission tasks'):
                mission.run('task', 'add', 'M1', 'Second')
            self.assertEqual(publish.call_args.args[0], tasks)
            self.assertEqual(before, (tasks.read_bytes(), self.log.read_bytes()))
            self.assertFalse(lock.exists())

    def test_invalid_import_cannot_publish_a_partial_batch(self) -> None:
        (self.root / 'a.md').write_text('# A: First\n- Depends on: nothing\n- Size: S\n')
        (self.root / 'b.md').write_text('# B: Missing size\n- Depends on: A\n')
        with patch.object(mission, 'shell', return_value=str(self.root)), self.assertRaisesRegex(
                SystemExit, 'invalid or duplicate'):
            mission.run('task', 'import', 'M1', str(self.root))
        self.assertFalse(self.path.with_suffix('.tasks').exists())
        self.assertFalse(self.log.exists())

    def test_delivery_reports_launch_error(self) -> None:
        with patch('subprocess.run', side_effect=FileNotFoundError('missing helper')), \
                patch('sys.stderr', new_callable=io.StringIO) as stderr:
            self.assertFalse(mission.deliver('tmux-ask', 'brief'))
        self.assertEqual(stderr.getvalue(), 'tmux-agents-mission: tmux-ask: missing helper\n')

    def test_unclassified_document_is_rejected(self) -> None:
        with patch('tmux_agents_board_git.document', return_value=None), \
                patch('tmux_agents_board_git.repo_root', return_value=str(self.root)):
            with self.assertRaisesRegex(SystemExit, 'cannot classify document'):
                mission.classify(str(self.path), '')

    def test_decision_resumes_once(self) -> None:
        with patch.object(mission, 'output', return_value='2'):
            change = mission.update(self.path, 'me', kind='decision', body='resume')
            self.assertEqual(change, ('needs-decision', 'active'))
            self.assertEqual(self.path.read_bytes(), b'id=M1\nfuture=a=\\b\xff\nstatus=active\nupdated=2\n')
            mission.update(self.path, 'me', kind='decision', body='again')
            mission.update(self.path, 'me', [('status', 'done')], kind='done', body='finished')
        self.assertEqual(self.log.read_bytes(), b'2\tme\tdecision\tresume\n'
                         b'2\tme\tstatus\tstatus: needs-decision -> active\n'
                         b'2\tme\tdecision\tagain\n2\tme\tdone\tfinished\n')

    def test_foreign_lock_and_cleanup(self) -> None:
        lock = self.root / '.lock'
        lock.mkdir()
        with patch('time.sleep') as sleep, self.assertRaisesRegex(SystemExit, 'busy or stale'):
            with mission.writer(self.root):
                self.fail('entered a foreign lock')
        self.assertEqual(sleep.call_count, 20)
        self.assertTrue(lock.is_dir())
        lock.rmdir()
        before = self.path.read_bytes()
        with patch.object(Path, 'replace', side_effect=OSError), self.assertRaisesRegex(SystemExit, 'publish'):
            with mission.writer(self.root):
                self.assertTrue(lock.is_dir())
                mission.update(self.path, 'me', kind='decision', body='lost')
        self.assertEqual(self.path.read_bytes(), before)
        self.assertEqual(list(self.root.iterdir()), [self.path])

    def test_temporary_record_failure(self) -> None:
        with patch('os.open', side_effect=PermissionError), self.assertRaises(SystemExit) as error:
            mission.write(self.path, [], [('id', 'M1')])
        self.assertEqual(str(error.exception), 'tmux-agents-mission: cannot create temporary record')

    def test_signal_waits_for_dispatch(self) -> None:
        for sig in (signal.SIGINT, signal.SIGTERM):
            with self.subTest(sig=sig):
                completed = []
                def child(*args: object, **kwargs: object) -> subprocess.CompletedProcess[bytes]:
                    os.kill(os.getpid(), sig)
                    completed.append(True)
                    return subprocess.CompletedProcess([], 0)

                original = {s: signal.getsignal(s) for s in (signal.SIGINT, signal.SIGTERM)}
                try:
                    with patch.object(mission, 'run', side_effect=lambda: mission.deliver('stub')), \
                            patch('subprocess.run', side_effect=child), self.assertRaises(SystemExit) as error:
                        mission.main('run')
                    self.assertEqual(error.exception.code, 128 + sig)
                    self.assertEqual(completed, [True])
                finally:
                    for s, handler in original.items():
                        signal.signal(s, handler)

    def test_nested_send_does_not_release_foreign_guard(self) -> None:
        guard = self.root / '.send-M1.lock'
        with mission.locked(guard, directory=True):
            with self.assertRaisesRegex(SystemExit, 'already in progress'):
                mission.send(self.root, 'M1', 'me', 'task', False, '', False)
            self.assertTrue(guard.is_dir())
            self.assertFalse((self.root / '.lock').exists())
        self.assertFalse(guard.exists())


if __name__ == '__main__':
    unittest.main()
