"""Mission transitions and compatibility with shell directory locks."""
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
