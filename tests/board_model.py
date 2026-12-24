"""Board model contracts independent of tmux, git and the terminal."""
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import tmux_agents_board as board


class BoardModel(unittest.TestCase):
    def test_family_order_without_root(self) -> None:
        rows = [dict(id=mid, created=str(date)) for mid, date in
                [('M1-10', 40), ('M1-2', 20), ('M2', 25), ('M3', 20)]]
        self.assertEqual([m['id'] for m in board.ordered(rows)], ['M2', 'M3', 'M1-2', 'M1-10'])

    def test_record_and_log_contract(self) -> None:
        with tempfile.TemporaryDirectory() as tmp, patch.dict(board.env, BOARD_HELPER_LIMIT='7'):
            directory = Path(tmp)
            (directory / 'M1.mission').write_text(
                'id=M1\ntitle=任务\nstatus=active\nowner=test\ncreated=1\nupdated=2\nextra=a=b\n')
            log = ['invalid', '1\tx\tspawn\tspawned y (worker)', '2\ty\treport\t{"summary":"ok"}']
            (directory / 'M1.log').write_text('\n'.join(log))
            rows, _ = board.records(directory, '', directory, False)
            m, = rows
            self.assertEqual((m['log'], m['latest'], m['extra']), (log, 'ok', 'a=b'))
            self.assertEqual((m['helpers'], m['helper_limit']), (1, 7))
            self.assertEqual([e['time'] for e in m['entries']], [1, 2])

    def test_created_type_follows_legacy_family_comparison(self) -> None:
        with tempfile.TemporaryDirectory() as tmp, patch('tmux_agents_board_git.history',
                                                         return_value=dict(commits=[], docs=[])):
            directory = Path(tmp)
            for mid, status in [('M1', 'done'), ('M1-1', 'done'), ('M1-2', 'active'),
                                ('M2-10', 'active'), ('M2-2', 'done'), ('M3-1', 'active')]:
                (directory / (mid + '.mission')).write_text(
                    f'id={mid}\ntitle=test\nowner=test\nstatus={status}\ncreated=17\nupdated=23\nturns=4\n')
            (directory / 'M1-1.log').write_text('42\tworker\tdone\tfinished\n')
            rows, _ = board.records(directory, '', directory, True)
            self.assertEqual({m['id']: m['created'] for m in rows}, {
                'M1': '17', 'M1-1': 17, 'M1-2': 17, 'M2-2': '17', 'M2-10': 17, 'M3-1': '17'})
            self.assertTrue(all(m['turns'] == '4' for m in rows))

    def test_updated_type_follows_legacy_done_sort(self) -> None:
        with tempfile.TemporaryDirectory() as tmp, patch('tmux_agents_board_git.history',
                                                         return_value=dict(commits=[], docs=[])):
            directory = Path(tmp)
            snapshot = board.Snapshot([], False, {}, directory)

            def updated() -> dict[str, object]:
                result = snapshot.board(directory, 'other', True)
                assert result is not None
                return {m['id']: m['updated'] for m in result['missions']}

            for mid, status in [('M1', 'active'), ('M2', 'done'), ('M3', 'done')]:
                (directory / (mid + '.mission')).write_text(
                    f'id={mid}\ntitle=test\nowner=test\nstatus={status}\ncreated=1\nupdated=23\n')
                if mid == 'M2':
                    self.assertEqual(updated(), {'M1': '23', 'M2': '23'})
            (directory / 'M3.log').write_text('42\tworker\tdone\tfinished\n')
            self.assertEqual(updated(), {'M1': '23', 'M2': 23, 'M3': '23'})

    def test_cycle_and_hidden_parent(self) -> None:
        def row(pane: str, parent: str, project: str) -> list[str]:
            return ['P', pane, 'worker-' + pane, '0', '-', 'working', parent, 'agents-' + project,
                    '-', '/tmp', '-', '-', '-', '@0', '-', '', '', '', '', '', '', '0', '1',
                    '0', '-', '-', '-', '-', '80', 'worker', 'M1']
        with patch.object(board, 'hidden_locations', return_value={'%1'}), tempfile.TemporaryDirectory() as tmp:
            rows = [row('%1', '%2', 'one'), row('%2', '%1', 'two')]
            snapshot = board.Snapshot(rows, True, {}, Path(tmp))
            self.assertEqual(snapshot.placement['%2'], {'one', 'two'})
            self.assertEqual(snapshot.visible, {'%2'})
            self.assertEqual(snapshot.agents['%2']['parent'], '-')

    def test_web_view_does_not_change_cached_scope(self) -> None:
        projects = dict(view='projects', projects=[dict(project='a', missions=[dict(status='needs-decision')])])
        current = dict(projects=[dict(project='b', missions=[])])
        result = board.web_view('current', '', [projects, current], 42, False)
        self.assertEqual(result['projects'], current['projects'])
        self.assertEqual(result['project_index'], [dict(project='a', active=1, needs_you=1)])
        self.assertEqual(projects['view'], 'projects')
        self.assertNotIn('stale', projects)


if __name__ == '__main__':
    unittest.main()
