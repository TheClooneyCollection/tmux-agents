#!/usr/bin/env python3
"""Cheap offline cases for CI selection; no agents, servers or network."""
import subprocess
import tempfile
import unittest
from pathlib import Path
from changes import heavy_required, git_diff, latest_full_sha


class Changes(unittest.TestCase):
    def select(self, paths, name='push', ref='refs/heads/main', event=None):
        return heavy_required(name, ref, event or {'before': 'a', 'after': 'b'}, lambda *_: paths, lambda: 'a')

    def test_docs_push_and_pr_skip_heavy_jobs(self):
        paths = ['README.md', 'README.zh-CN.md', 'docs/guide.md', 'docs/image.png']
        self.assertFalse(self.select(paths))
        pr = {'pull_request': {'base': {'sha': 'a'}, 'head': {'sha': 'b'}}}
        self.assertFalse(self.select(paths, name='pull_request', event=pr))

    def test_runtime_mixed_and_unknown_paths_run_heavy_jobs(self):
        for path in ['bin/tmux-ask', 'skills/agent-chain/SKILL.md', '.github/workflows/ci.yml',
                     'rust/README.md', 'rust/ported/core', 'docs/example.sh', 'ci/README.md', 'tests/install.sh']:
            with self.subTest(path=path):
                self.assertTrue(self.select(['README.md', path]))

    def test_tags_manual_new_branch_and_empty_diff_run_all(self):
        self.assertTrue(self.select(['README.md'], ref='refs/tags/v3.0.0'))
        self.assertTrue(self.select(['README.md'], name='workflow_dispatch'))
        self.assertTrue(self.select(['README.md'], event={'before': '0' * 40, 'after': 'b'}))
        self.assertTrue(self.select([]))

    def test_unavailable_history_runs_all(self):
        def missing(*_):
            raise subprocess.CalledProcessError(128, 'git')
        self.assertTrue(heavy_required('push', 'refs/heads/main', {'before': 'a', 'after': 'b'}, missing, lambda: 'a'))

    def test_cancelled_failed_and_docs_only_success_do_not_replace_full_baseline(self):
        full_jobs = [{'name': f'suites ({os_name}, {shard})', 'conclusion': 'success'}
                     for os_name in ('macos-latest', 'ubuntu-latest') for shard in range(4)]
        full_jobs += [{'name': name, 'conclusion': 'success'} for name in
                      ('install (macos-latest)', 'install (ubuntu-latest)', 'skills-cli (ubuntu-latest)')]
        rust_jobs = [{'name': f'rust ({os_name})', 'conclusion': 'success'}
                     for os_name in ('macos-latest', 'ubuntu-latest')]
        rust_jobs += [{'name': f'suites-rust ({os_name}, {shard})', 'conclusion': 'success'}
                      for os_name in ('macos-latest', 'ubuntu-latest') for shard in range(4)]
        full_jobs += rust_jobs
        for missing in rust_jobs:
            def partial(endpoint):
                if '/workflows/' in endpoint:
                    return {'workflow_runs': [{'id': 1, 'conclusion': 'success', 'event': 'push',
                                               'head_branch': 'main', 'head_sha': 'partial'}]}
                return {'jobs': [job for job in full_jobs if job != missing]}
            self.assertIsNone(latest_full_sha('owner/repo', 'main', partial))
        for outcome in ('cancelled', 'failure', 'success'):
            with self.subTest(previous=outcome):
                runs = [{'id': 2, 'conclusion': outcome, 'event': 'push',
                         'head_branch': 'main', 'head_sha': 'untested-code'},
                        {'id': 1, 'conclusion': 'success', 'event': 'push',
                         'head_branch': 'main', 'head_sha': 'tested-code'}]
                def api(endpoint):
                    if '/workflows/' in endpoint:
                        return {'workflow_runs': runs}
                    return {'jobs': full_jobs if '/runs/1/' in endpoint else
                            [{'name': job['name'], 'conclusion': 'skipped'} for job in full_jobs]}
                baseline = lambda: latest_full_sha('owner/repo', 'main', api)
                self.assertEqual(baseline(), 'tested-code')
                # The immediate push contains only docs; the last full run did
                # not cover the code from the cancelled/failed/skipped run.
                def diff(base, head):
                    return ['bin/tmux-ask', 'README.md'] if base == 'tested-code' else ['README.md']
                self.assertTrue(heavy_required('push', 'refs/heads/main',
                                               {'before': 'untested-code', 'after': 'docs'}, diff, baseline))
                # The same content comparison covers a force push/rebase.
                self.assertTrue(heavy_required('push', 'refs/heads/main',
                                               {'before': 'unrelated', 'after': 'rewritten'}, diff, baseline))

    def test_no_successful_full_run_or_api_error_runs_heavy(self):
        def failed_api(_):
            raise subprocess.CalledProcessError(1, 'gh')
        for api in (failed_api, lambda _: {'workflow_runs': []}):
            baseline = lambda: latest_full_sha('owner/repo', 'main', api)
            self.assertTrue(heavy_required('push', 'refs/heads/main',
                                          {'before': 'a', 'after': 'b'}, lambda *_: ['README.md'], baseline))

    def test_real_git_diff_covers_multiple_commits_pr_base_and_renames(self):
        # Use a temporary repository so changes and global Git config stay isolated.
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            def git(*args):
                return subprocess.check_output(['git', '-C', folder, *args], stderr=subprocess.DEVNULL).decode().strip()
            def commit():
                git('add', '.')
                git('-c', 'user.name=CI', '-c', 'user.email=ci@example.invalid',
                    '-c', 'commit.gpgsign=false', 'commit', '-m', 'fixture')
                return git('rev-parse', 'HEAD')
            git('init')
            (root / 'script.sh').write_text('echo hi\n')
            base = commit()
            (root / 'script.sh').write_text('echo changed\n')
            commit()
            (root / 'README.md').write_text('Docs\n')
            head = commit()
            import os
            previous = os.getcwd()
            os.chdir(folder)
            try:
                self.assertEqual(set(git_diff(base, head)), {'script.sh', 'README.md'})
                self.assertEqual(set(git_diff(base + '...', head)), {'script.sh', 'README.md'})
                (root / 'script.sh').rename(root / 'moved.md')
                renamed = commit()
                self.assertEqual(set(git_diff(head, renamed)), {'script.sh', 'moved.md'})
                self.assertTrue(heavy_required('push', 'refs/heads/main',
                                              {'before': head, 'after': renamed}, git_diff, lambda: head))
            finally:
                os.chdir(previous)


if __name__ == '__main__':
    unittest.main()
