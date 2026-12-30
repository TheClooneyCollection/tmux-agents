# CI checks

Run from the repository root with Bash 3.2 or newer:

```sh
/bin/bash ci/static.sh
/bin/bash ci/typecheck.sh
python3 ci/docs.py
python3 ci/history.py
python3 ci/test_guards.py
python3 ci/site.py
python3 ci/test_ci_ok.py
/bin/bash ci/rust.sh
TMUX_AGENTS_IMPL=rust /bin/bash ci/suites.sh /tmp/rust-leg </dev/null
/bin/bash ci/suites.sh /tmp/tmux-agents-suite-logs </dev/null
/bin/bash ci/install.sh </dev/null
/bin/bash ci/upgrade.sh </dev/null
/bin/bash ci/skills-cli.sh </dev/null
```

The workflow runs four runtime suite shards and the separate install/upgrade checks on each of macOS and Ubuntu. macOS install retains the v1.9.0 upgrade under Bash 3.2. Only the separate skills CLI job moves to Ubuntu: this drops macOS execution of pinned skills@1.7.0 discovery, real npm installation in symlink/copy modes, and its installer handoff. Those integration flows remain covered on Ubuntu; macOS keeps offline skill discovery, installer and upgrade tests. This tradeoff removes one macOS runner without dropping any suite shard. It pins ShellCheck 0.11.0, fzf 0.65.2 and skills 1.7.0. Local runs need tmux, fzf, Perl, Python 3.9+ (`python3`), Git and `column` (Ubuntu: `bsdextrautils`). The static check also needs ShellCheck. The upgrade check needs the local `v1.9.0` tag. The board web DOM rendering test uses Node.js (no packages or network), skipping with a message when it is unavailable locally; the suites CI job installs Node 22 explicitly. HTTP and JSON tests still run without Node. Only the skills CLI check needs npm and network access.

The socket check in `ci/static.sh` scans direct tmux calls in `tests/*.sh` only. It recognizes explicit `-L` labels and the suites' validated private `TMUX` setup. It cannot see indirect calls through variables or wrappers. Python suites (`tests/*.py`) and `tests/helpers/` are outside this socket check.

Suites use private tmux sockets and stub agents. The runner clears inherited tmux-agent identity, runtime overrides and launch forwarding before suite setup. For the same isolation when running one suite, use `/bin/bash tests/helpers/run.sh tests/ask-streamlined.sh`; suites can still set their own overrides after the reset. CI selectors, log paths and `TMUX_LIST_BUDGET_*` test controls are preserved.

Installation checks use temporary homes. The suite runner retains logs and runs all suites even after one fails. It disables the list's wall-clock budget on shared CI runners while retaining the process-count limits; running `tests/list-budget.sh` directly still checks its time budget.

On each OS, `rust` runs formatting, Clippy, tests and a release build with the toolchain in `rust/rust-toolchain.toml`. Cargo registry and target caches use the OS, architecture, lockfile and toolchain file. Four `suites-rust` shards per OS download the matching binary and run the union of suite names in `rust/ported/*` once each, split by the Rust rows of `ci/shards.txt` (artifacts `suite-logs-rust-<os>-<shard>`). Each marker lists one suite filename per line. For every marker naming a suite, its trace must show the unit (filename up to the first dot) as `handled`. No markers means a successful empty run. Both Rust jobs are required for heavy CI.

CI runs four suite shards per OS with fail-fast disabled and artifacts named `suite-logs-<os>-<shard>`. Locally, `SHARD=0/4 /bin/bash ci/suites.sh /tmp/suite-logs-0` runs one shard; selectors `1/4`, `2/4` and `3/4` run the others. With no `SHARD`, every suite runs. Each invocation needs its own log directory if run concurrently. Unlisted suites warn and run in shard 0, so adding a test cannot silently remove coverage.

`ci/shards.txt` records the assignment. Run `python3 ci/shards.py` to regenerate it after updating `ci/suite-times.json` with measured seconds. The generator sorts longest first by macOS time and assigns each suite to the least-loaded shard (ties use name/shard order). The initial measurements come from CI run 46300727331 on both OSes; the two naming suites initially each use half the original naming suite time as an estimate. Ubuntu timings are retained for comparison. New suites need a macOS measurement before regeneration, but run immediately through the shard-0 fallback. Rows starting with `rust` assign the Rust leg: the generator balances only the suites named in `rust/ported/*`, counting a suite once more for each solo marker (`list`, `render.rows`) that names it, since `ci/suites.sh` runs it again for that unit. After a marker change, `python3 ci/shards.py --rust` rewrites only the Rust rows and keeps the bash rows as committed. A marker suite without a Rust row warns and runs in Rust shard 0.

The static job checks full Git history and installs mypy from `ci/requirements-mypy.txt` on Python 3.12. Every commit reachable from `origin/main` must be reachable from the latest stable release tag (`vX.Y.Z`) or `origin/dev`. This permits approved changes between releases once dev includes them. Missing `origin/dev` skips this check with a message. Missing release tags or `origin/main` fail CI and skip the boundary check locally. The history check also rejects merge commits in the pushed range or PR head range. It checks all reachable commits for new refs, unavailable push bases and manual or local runs.

The independent Ubuntu `changes` job computes the gate while `static` runs ShellCheck, `ci/typecheck.sh` (mypy 1.18.2, strict for `bin/tmux_*.py`, skipped locally if missing), `python3 ci/docs.py`, `python3 ci/test_changes.py` and `python3 ci/test_ci_ok.py`. Heavy jobs depend only on `changes`, so they start alongside static checks and still run if static fails. They skip only when every changed path is a root Markdown file or Markdown/image file under `docs/`. Skills, scripts, CI configuration and unknown paths require full CI.

For branch pushes, the gate reads the latest successful full CI run on that branch with `gh api` (`actions: read`) and compares its `head_sha` with the pushed head. A successful run qualifies only if all eight suite shards, both Rust checks, all eight Rust suite shards, both install jobs and the Ubuntu skills CLI job succeeded. Cancelled, failed and documentation-only runs cannot advance that baseline, so a later docs push still tests earlier unverified code, including after a force push or rebase. The search is bounded to the latest 100 successful workflow runs and a one-minute search budget; no verified baseline, API errors, unavailable Git history, new branches and empty diffs conservatively run heavy CI. PRs compare against their merge base. Renames check both old and new paths.

Branch pushes to `main`/`dev`, pull requests, `v*` tag pushes and manual dispatch trigger CI. Release tags and manual runs always run all jobs, even for documentation commits. A release that pushes main and a tag runs CI twice, once per ref. There is no separate release-publication event.

Require only `static` and `ci-ok`. The always-running aggregate `ci-ok` needs every other job, rejects failures/cancellations and accepts intentional skips, with one narrow exception: cancelled `suites (macos-latest, N)` jobs that never executed. It reads the current run attempt’s jobs with `GITHUB_TOKEN` (`actions: read`) and logs each tolerated shard. The `runner_id` key must be present and zero/null, and steps must be empty or missing; any assigned runner or recorded step rejects the exception. Missing jobs or API errors fail closed. Executed failures/timeouts, Ubuntu suite cancellations and all other job cancellations still fail. A tolerated run cannot advance the documentation gate’s full-run baseline. See the [decision](../docs/decisions/2026-12-03-ci-unqueued-macos.md). Do not require individual matrix check names, which can remain pending when the matrix is skipped before expansion. Before landing, update main ruleset **24526957**: its observed requirements on 2026-12-03 include the old unsharded suite names and both OS install/skills CLI names. Replace those requirements with `static` and `ci-ok`. This workflow change does not modify remote rules.

A push cancels that branch's in-progress CI run (`cancel-in-progress`). The newest run covers earlier code only when it runs the heavy jobs successfully; the verified full-run baseline prevents a docs-only follow-up from hiding code whose run was cancelled or failed. Watch the newest run through `static` and `ci-ok`.

The skills check verifies discovery, the real global installation in an isolated home, and handoff to `install.sh --force` in both symlink and copy modes. The pinned skills CLI has no mock or dry-run install; `--list` only discovers skills. `install.sh --dry-run` is separately checked for filesystem changes.

## Real Codex compatibility probe

After upgrading Codex CLI and before a release, run `ci/codex-probe.sh` locally against the installed Codex profiles and rules. By default it tests this checkout's `bin/`; pass `--installed` to test the installed commands after an upgrade. It is not a CI check because it needs real Codex authentication. The script starts one fresh `codex exec` session per selected profile inside its own tmux server, then tests plain argv, heredoc, `--message-file` where supported, and a narrowly escalated heredoc for `tmux-ask`, `tmux-spawn` and `tmux-agent-report`. It reports the exposed tool surface, the model's command result, and independently verified effects on the private server; it exits nonzero when a recommended form fails or the model's report disagrees with observed effects.

By default it probes `~/.codex` and `codex-2nd` when that profile is present in `TMUX_AGENTS_CODEX_HOMES`. Repeat `--profile NAME` to select homes explicitly, and use `--binary PATH`, `--model MODEL` or `--timeout SECONDS` to select the CLI binary, model or per-profile time bound. The header prints the selected `tmux-agents` path and this checkout's `git describe`. It uses only a private `tmux -L` socket, a fake receiver and a harmless stub child; it removes that server, its message queue and temporary files on exit. Codex itself may need network access; the probe does not install, update or contact other agents.

The session runs `codex exec`, whose originator is `codex_exec`. `tmux-spawn` launches an interactive Codex TUI, so its tool surface may differ. Treat this probe as an exec-path check; it does not claim to cover TUI-specific tool availability.

## Release screenshots

`ci/release-demo.py` renders release screenshots from demo state on a private tmux socket, with stub agents only.

- Read [release-shots.md](release-shots.md) before making a release's screenshots.
- Read [release-recording.md](release-recording.md) only when the replayed Claude Code chat looks outdated and needs re-recording.

The offline `ci/site.py` check builds the [landing page](../docs/guides/site.md), checks both languages and their local assets, and verifies the demo uses the current board template with sample data.
