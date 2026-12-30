#!/usr/bin/env python3
"""Offline CI aggregate scenarios; no agents, servers or network."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from ci_ok import check_results
from changes import latest_full_sha


def results(**overrides):
    return {name: {'result': overrides.get(name, 'success')}
            for name in ('changes', 'static', 'suites', 'rust', 'suites-rust', 'install', 'skills-cli')}


def jobs(**overrides):
    shards = [{'name': f'suites ({os_name}, {shard})', 'conclusion': 'success',
               'runner_id': 123, 'steps': [{'conclusion': 'success'}]}
              for os_name in ('macos-latest', 'ubuntu-latest') for shard in range(4)]
    shards[0].update(overrides)
    return shards


class CiOk(unittest.TestCase):
    def test_full_success_and_intentional_skips(self):
        self.assertTrue(check_results(results(), jobs))
        def unexpected():
            self.fail('Skipped suites must not query jobs')
        self.assertTrue(check_results(results(suites='skipped', rust='skipped', install='skipped',
                                             **{'skills-cli': 'skipped', 'suites-rust': 'skipped'}), unexpected))

    def test_heavy_requires_both_rust_jobs(self):
        for name in ('rust', 'suites-rust'):
            for conclusion in ('failure', 'cancelled', 'skipped'):
                data = results(**{name: conclusion})
                data['changes']['outputs'] = {'heavy': 'true'}
                self.assertFalse(check_results(data, jobs))

    def test_rust_suite_needs_handled_trace(self):
        repo = Path(__file__).resolve().parents[1]
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            markers = root / 'rust/ported'
            markers.mkdir(parents=True)
            (root / 'ci').mkdir()
            (root / 'tests').mkdir()
            shutil.copy(repo / 'ci/suites.sh', root / 'ci')
            shutil.copy(repo / 'tests/rust-switch.sh', root / 'tests')
            (root / 'tests/helpers').symlink_to(repo / 'tests/helpers')
            (root / 'bin').symlink_to(repo / 'bin')

            def run():
                return subprocess.run(['/bin/bash', 'ci/suites.sh', 'logs'], cwd=root,
                                      env=dict(os.environ, TMUX_AGENTS_IMPL='rust', SHARD=''),
                                      stdin=subprocess.DEVNULL, capture_output=True, text=True)

            empty = run()
            self.assertEqual(empty.returncode, 0, empty)
            self.assertIn('nothing is ported yet', empty.stdout)
            marker = markers / 'absent.part'
            marker.write_text('rust-switch.sh\n')
            missing = run()
            self.assertEqual(missing.returncode, 1, missing)
            self.assertIn('trace missing handled unit absent', missing.stdout)
            marker.write_text('probe.sh\n')
            (markers / 'other').write_text('probe.sh\n')
            probe = root / 'tests/probe.sh'
            probe.write_text('printf "absent\thandled\nother\tfallback\n" >>"$TMUX_AGENTS_RUST_TRACE"\n')
            self.assertIn('trace missing handled unit other', run().stdout)
            probe.write_text(probe.read_text().replace('fallback', 'handled'))
            passed = run()
            self.assertEqual(passed.returncode, 0, passed)
            self.assertEqual(passed.stdout.count('RUN  probe.sh'), 1)

    def test_queue_cancellation_passes_and_names_each_tolerated_shard(self):
        for runner in (0, None):
            for aggregate in ('cancelled', 'failure', 'success'):
                with self.subTest(runner=runner, aggregate=aggregate):
                    data = jobs(conclusion='cancelled', runner_id=runner, steps=[])
                    data[1].update(conclusion='cancelled', runner_id=runner, steps=[])
                    messages = []
                    self.assertTrue(check_results(results(suites=aggregate), lambda: data, messages.append))
                    self.assertEqual(messages, ['Tolerated unstarted macOS shard: ' + job['name']
                                                for job in data[:2]])

    def test_explicit_unassigned_runner_required_even_when_steps_are_empty(self):
        data = jobs(conclusion='cancelled', runner_id=0, steps=[])
        del data[0]['runner_id']
        self.assertFalse(check_results(results(suites='cancelled'), lambda: data))

    def test_unassigned_runner_with_missing_steps_is_tolerated(self):
        for runner in (0, None):
            data = jobs(conclusion='cancelled', runner_id=runner, steps=[])
            del data[0]['steps']
            self.assertTrue(check_results(results(suites='cancelled'), lambda: data))

    def test_executed_or_non_cancelled_macos_shards_fail(self):
        cases = [dict(conclusion=conclusion, runner_id=0, steps=[])
                 for conclusion in ('failure', 'timed_out', 'skipped', None)]
        cases += [dict(conclusion='cancelled', runner_id=42, steps=[]),
                  dict(conclusion='cancelled', runner_id=0, steps=[{'name': 'checkout'}]),
                  dict(conclusion='cancelled', runner_id=42, steps=[{'name': 'checkout'}])]
        for case in cases:
            with self.subTest(case=case):
                self.assertFalse(check_results(results(suites='cancelled'), lambda: jobs(**case)))

    def test_ubuntu_cancellation_and_other_failed_dependencies_still_fail(self):
        data = jobs(conclusion='cancelled', runner_id=0, steps=[])
        data[4].update(conclusion='cancelled', runner_id=0, steps=[])
        self.assertFalse(check_results(results(suites='cancelled'), lambda: data))
        for name in ('changes', 'static', 'install', 'skills-cli'):
            for conclusion in ('failure', 'cancelled', 'timed_out'):
                with self.subTest(name=name, conclusion=conclusion):
                    self.assertFalse(check_results(results(**{name: conclusion}), jobs))

    def test_mixed_failed_and_unstarted_shards_still_fail(self):
        for index in (1, 4):
            data = jobs(conclusion='cancelled', runner_id=0, steps=[])
            data[index]['conclusion'] = 'failure'
            self.assertFalse(check_results(results(suites='cancelled'), lambda: data))

    def test_tolerated_run_does_not_advance_full_ci_baseline(self):
        data = jobs(conclusion='cancelled', runner_id=0, steps=[])
        data += [{'name': name, 'conclusion': 'success'} for name in
                 ('install (macos-latest)', 'install (ubuntu-latest)', 'skills-cli (ubuntu-latest)')]
        data += [{'name': f'rust ({os_name})', 'conclusion': 'success'}
                 for os_name in ('macos-latest', 'ubuntu-latest')]
        data += [{'name': f'suites-rust ({os_name}, {shard})', 'conclusion': 'success'}
                 for os_name in ('macos-latest', 'ubuntu-latest') for shard in range(4)]
        def api(endpoint):
            if '/workflows/' in endpoint:
                return {'workflow_runs': [{'id': 1, 'conclusion': 'success', 'event': 'push',
                                           'head_branch': 'dev', 'head_sha': 'partial-coverage'}]}
            return {'jobs': data}
        self.assertTrue(check_results(results(suites='cancelled'), lambda: data))
        self.assertIsNone(latest_full_sha('owner/repo', 'dev', api))

    def test_api_error_missing_duplicate_or_unknown_evidence_fails_closed(self):
        def unavailable():
            raise subprocess.CalledProcessError(1, 'gh')
        self.assertFalse(check_results(results(suites='cancelled'), unavailable))
        data = jobs(conclusion='cancelled')
        del data[0]['runner_id'], data[0]['steps']
        for data in ([], jobs()[:-1], jobs()[:-1] + jobs()[:1], data):
            self.assertFalse(check_results(results(suites='cancelled'), lambda: data))


if __name__ == '__main__':
    unittest.main()
