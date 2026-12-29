#!/usr/bin/env python3
"""Aggregate CI results, allowing only macOS shards cancelled before execution."""
import json
import os
import subprocess
import sys


SUITES = {f'suites ({os_name}, {shard})'
          for os_name in ('macos-latest', 'ubuntu-latest') for shard in range(4)}


def check_results(results, jobs, log=print):
    failed = [name for name, job in results.items()
              if job['result'] not in ('success', 'skipped') and name != 'suites']
    if results['changes'].get('outputs', {}).get('heavy') == 'true':
        for name in ('rust', 'suites-rust'):
            if results.get(name, {}).get('result') in (None, 'skipped'):
                failed.append(name)
    if results['suites']['result'] != 'skipped':
        try:
            shards = [job for job in jobs() if job['name'] in SUITES]
            if len(shards) != len(SUITES) or {job['name'] for job in shards} != SUITES:
                raise ValueError('incomplete suite job list')
            for job in shards:
                if job['conclusion'] == 'success':
                    continue
                # Missing fields alone are not proof. Reject any evidence of execution.
                unstarted = ('runner_id' in job and job['runner_id'] in (None, 0)
                             and not job.get('steps'))
                if (job['name'].startswith('suites (macos-latest, ')
                        and job['conclusion'] == 'cancelled' and unstarted):
                    log('Tolerated unstarted macOS shard: ' + job['name'])
                else:
                    failed.append(job['name'])
        except (subprocess.SubprocessError, OSError, ValueError, KeyError, TypeError) as error:
            log('Cannot verify suite jobs: ' + str(error))
            failed.append('suites')
    if failed:
        log('Unsuccessful jobs: ' + ', '.join(failed))
    return not failed


def github_jobs():
    endpoint = (f'repos/{os.environ["GITHUB_REPOSITORY"]}/actions/runs/'
                f'{os.environ["GITHUB_RUN_ID"]}/attempts/{os.environ["GITHUB_RUN_ATTEMPT"]}'
                '/jobs?per_page=100')
    pages = json.loads(subprocess.check_output(
        ['gh', 'api', '--paginate', '--slurp', endpoint], timeout=60))
    return [job for page in pages for job in page['jobs']]


if __name__ == '__main__':
    sys.exit(not check_results(json.loads(os.environ['JOB_RESULTS']), github_jobs))
