# CI checks

Run from the repository root with Bash 3.2 or newer:

```sh
/bin/bash ci/static.sh
python3 ci/docs.py
/bin/bash ci/suites.sh /tmp/tmux-agents-suite-logs </dev/null
/bin/bash ci/install.sh </dev/null
/bin/bash ci/upgrade.sh </dev/null
/bin/bash ci/skills-cli.sh </dev/null
```

The workflow runs four runtime suite shards on each of macOS and Ubuntu. Separate install/upgrade and skills CLI jobs run only on Ubuntu; they use portable tools and isolated homes, while the macOS suites retain installation and skill coverage. It pins ShellCheck 0.11.0, fzf 0.65.2 and skills 1.7.0. Local runs need tmux, fzf, Perl, Python 3, Git and `column` (Ubuntu: `bsdextrautils`). The static check also needs ShellCheck. The upgrade check needs the local `v1.9.0` tag. The board web DOM rendering test uses Node.js (no packages or network), skipping with a message when it is unavailable locally; the suites CI job installs Node 22 explicitly. HTTP and JSON tests still run without Node. Only the skills CLI check needs npm and network access.

Suites use private tmux sockets and stub agents. The runner clears inherited tmux-agent identity, runtime overrides and launch forwarding before suite setup. For the same isolation when running one suite, use `/bin/bash tests/helpers/run.sh tests/ask-streamlined.sh`; suites can still set their own overrides after the reset. CI selectors, log paths and `TMUX_LIST_BUDGET_*` test controls are preserved.

Installation checks use temporary homes. The suite runner retains logs and runs all suites even after one fails. It disables the list's wall-clock budget on shared CI runners while retaining the process-count limits; running `tests/list-budget.sh` directly still checks its time budget.

CI runs four suite shards per OS with fail-fast disabled and artifacts named `suite-logs-<os>-<shard>`. Locally, `SHARD=0/4 /bin/bash ci/suites.sh /tmp/suite-logs-0` runs one shard; selectors `1/4`, `2/4` and `3/4` run the others. With no `SHARD`, every suite runs. Each invocation needs its own log directory if run concurrently. Unlisted suites warn and run in shard 0, so adding a test cannot silently remove coverage.

`ci/shards.txt` records the assignment. Run `python3 ci/shards.py` to regenerate it after updating `ci/suite-times.json` with measured seconds. The generator sorts longest first by macOS time and assigns each suite to the least-loaded shard (ties use name/shard order). The initial measurements come from CI run 46300727331 on both OSes; the two naming suites initially each use half the original naming suite time as an estimate. Ubuntu timings are retained for comparison. New suites need a macOS measurement before regeneration, but run immediately through the shard-0 fallback.

The `static` job always runs ShellCheck, `python3 ci/docs.py` and `python3 ci/test_changes.py`. Its change gate skips heavy jobs only when every changed path is a root Markdown file or Markdown/image file under `docs/`. Skills, scripts, CI configuration and unknown paths require full CI. Pushes compare the complete before/after diff; pull requests compare against the merge base. Renames check both old and new paths. Missing history, new branches and empty diffs conservatively run full CI.

Branch pushes to `main`/`dev`, pull requests, all tag pushes and manual dispatch trigger CI. Tags and manual runs always run all jobs, even for documentation commits. There is no separate release-publication event; pushing the release tag runs CI. Job-level conditions preserve completed skipped checks, unlike workflow-level path filters. Ubuntu matrix job names are retained; when landing, update any required `install (macos-latest)` or `skills-cli (macos-latest)` checks to their existing Ubuntu counterparts. The main ruleset observed on 2026-12-03 still requires those removed checks and the older unsharded `suites (macos-latest)` / `suites (ubuntu-latest)` names; align its suite requirements with all eight current shard check names. This workflow change does not modify remote branch rules.

A push to a branch cancels that branch's in-progress CI run (`cancel-in-progress`), so after several quick pushes only the newest commit's run finishes. A cancelled run is not a failure. The newest commit's completed run covers the earlier commits, so watch that one.

The skills check verifies discovery, the real global installation in an isolated home, and handoff to `install.sh --force` in both symlink and copy modes. The pinned skills CLI has no mock or dry-run install; `--list` only discovers skills. `install.sh --dry-run` is separately checked for filesystem changes.

## Real Codex compatibility probe

After upgrading Codex CLI and before a release, run `ci/codex-probe.sh` locally against the installed Codex profiles and rules. By default it tests this checkout's `bin/`; pass `--installed` to test the installed commands after an upgrade. It is not a CI check because it needs real Codex authentication. The script starts one fresh `codex exec` session per selected profile inside its own tmux server, then tests plain argv, heredoc, `--message-file` where supported, and a narrowly escalated heredoc for `tmux-ask`, `tmux-spawn` and `tmux-agent-report`. It reports the exposed tool surface, the model's command result, and independently verified effects on the private server; it exits nonzero when a recommended form fails or the model's report disagrees with observed effects.

By default it probes `~/.codex` and `codex-2nd` when that profile is present in `TMUX_AGENTS_CODEX_HOMES`. Repeat `--profile NAME` to select homes explicitly, and use `--binary PATH`, `--model MODEL` or `--timeout SECONDS` to select the CLI binary, model or per-profile time bound. The header prints the selected `tmux-agents` path and this checkout's `git describe`. It uses only a private `tmux -L` socket, a fake receiver and a harmless stub child; it removes that server, its message queue and temporary files on exit. Codex itself may need network access; the probe does not install, update or contact other agents.

The session runs `codex exec`, whose originator is `codex_exec`. `tmux-spawn` launches an interactive Codex TUI, so its tool surface may differ. Treat this probe as an exec-path check; it does not claim to cover TUI-specific tool availability.

## Release screenshots

`ci/release-demo.py` renders release screenshots from demo state on a private tmux socket, with stub agents only.

- Read [release-shots.md](release-shots.md) before making a release's screenshots.
- Read [release-recording.md](release-recording.md) only when the replayed Claude Code chat looks outdated and needs re-recording.
