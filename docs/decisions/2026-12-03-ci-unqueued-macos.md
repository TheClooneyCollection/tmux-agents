# Tolerate macOS suite shards cancelled before execution

## Context

M94 found macOS suite shards cancelled after 15 to 24 minutes waiting for GitHub runners. Runs 47168139437 and 47172176105 showed no runner and no steps, making ci-ok fail without a test failure.

## Decision

Keep all eight suite shards. ci-ok reads the current run attempt's jobs with GITHUB_TOKEN and actions: read. It tolerates only cancelled macos-latest suite shards with evidence they never executed: runner_id is present and zero/null, and steps is empty or missing. Log each tolerated shard. Missing jobs, API failures and unknown execution evidence fail closed.

Ubuntu suites, both install jobs, static, changes and skills-cli retain their existing result rules. Executed macOS failures, timeouts and cancellations still fail. Intentional dependency skips remain accepted. Require static and ci-ok; remote ruleset updates are separate.

## Why

Runner queue cancellation is infrastructure unavailability. This exception accepts reduced macOS coverage for that run while keeping Ubuntu and installation coverage. A user or concurrency cancellation of still-queued macOS shards looks identical, so ci-ok can be green for such a cancelled run when the other jobs passed; this is accepted, the run-level conclusion stays cancelled and the documentation baseline is unaffected. Such a run is still not a successful full-run baseline for the documentation gate, which continues to require every heavy job to succeed.

## Rejected

Do not accept all cancellations, remove macOS shards, tolerate macOS install cancellations or use aggregate matrix status alone to excuse a failed shard. Do not read older run attempts when deciding the current attempt.
