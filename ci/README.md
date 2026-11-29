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

The workflow runs runtime and installation checks on macOS and Ubuntu. It pins ShellCheck 0.11.0, fzf 0.65.2 and skills 1.7.0. Local runs need tmux, fzf, Perl, Python 3, Git and `column` (Ubuntu: `bsdextrautils`). The static check also needs ShellCheck. The upgrade check needs the local `v1.9.0` tag. The board web DOM rendering test uses Node.js (no packages or network), skipping with a message when it is unavailable locally; the suites CI job installs Node 22 explicitly. HTTP and JSON tests still run without Node. Only the skills CLI check needs npm and network access.

Suites use private tmux sockets and stub agents. Installation checks use temporary homes. The suite runner retains logs and runs all suites even after one fails. It disables the list's wall-clock budget on shared CI runners while retaining the process-count limits; running `tests/list-budget.sh` directly still checks its time budget.

CI runs four suite shards per OS with fail-fast disabled and artifacts named `suite-logs-<os>-<shard>`. Locally, `SHARD=0/4 /bin/bash ci/suites.sh /tmp/suite-logs-0` runs one shard; selectors `1/4`, `2/4` and `3/4` run the others. With no `SHARD`, every suite runs. Each invocation needs its own log directory if run concurrently. Unlisted suites warn and run in shard 0, so adding a test cannot silently remove coverage.

`ci/shards.txt` records the assignment. Run `python3 ci/shards.py` to regenerate it after updating `ci/suite-times.json` with measured seconds. The generator sorts longest first by macOS time and assigns each suite to the least-loaded shard (ties use name/shard order). The initial measurements come from CI run 46300727331 on both OSes; the two naming suites initially each use half the original naming suite time as an estimate. Ubuntu timings are retained for comparison. New suites need a macOS measurement before regeneration, but run immediately through the shard-0 fallback.

A push to a branch cancels that branch's in-progress CI run (`cancel-in-progress`), so after several quick pushes only the newest commit's run finishes. A cancelled run is not a failure. The newest commit's completed run covers the earlier commits, so watch that one.

The skills check verifies discovery, the real global installation in an isolated home, and handoff to `install.sh --force` in both symlink and copy modes. The pinned skills CLI has no mock or dry-run install; `--list` only discovers skills. `install.sh --dry-run` is separately checked for filesystem changes.

## Real Codex compatibility probe

After upgrading Codex CLI and before a release, run `ci/codex-probe.sh` locally against the installed Codex profiles and rules. By default it tests this checkout's `bin/`; pass `--installed` to test the installed commands after an upgrade. It is not a CI check because it needs real Codex authentication. The script starts one fresh `codex exec` session per selected profile inside its own tmux server, then tests plain argv, heredoc, `--message-file` where supported, and a narrowly escalated heredoc for `tmux-ask`, `tmux-spawn` and `tmux-agent-report`. It reports the exposed tool surface, the model's command result, and independently verified effects on the private server; it exits nonzero when a recommended form fails or the model's report disagrees with observed effects.

By default it probes `~/.codex` and `codex-2nd` when that profile is present in `TMUX_AGENTS_CODEX_HOMES`. Repeat `--profile NAME` to select homes explicitly, and use `--binary PATH`, `--model MODEL` or `--timeout SECONDS` to select the CLI binary, model or per-profile time bound. The header prints the selected `tmux-agents` path and this checkout's `git describe`. It uses only a private `tmux -L` socket, a fake receiver and a harmless stub child; it removes that server, its message queue and temporary files on exit. Codex itself may need network access; the probe does not install, update or contact other agents.

The session runs `codex exec`, whose originator is `codex_exec`. `tmux-spawn` launches an interactive Codex TUI, so its tool surface may differ. Treat this probe as an exec-path check; it does not claim to cover TUI-specific tool availability.

## Release screenshots

Run `python3 ci/release-demo.py /tmp/release-review` before drafting release notes. It builds a backdated demo-studio scene and a second project on a private tmux socket, verifies stub agents, captures a live `--watch --serve` pane with ANSI colour, and renders terminal and web PNGs through `release-shots.py`. It needs Chrome (`CHROME_BIN` overrides the macOS default); it stops the watch and HTTP server and removes demo state on exit. Outputs are `focused-board.ansi`, `focused-board.png` and `web-board.png`.

Extend `Demo.build_scene` for the release's visible changes. Follow v2.1.0's colour and realistic scene; inspect both PNGs and choose an HTML image width that displays each at most about 400px tall. Keep output under TMPDIR, upload the PNGs as release assets only after review, and link those asset URLs in the notes. `CLICOLOR_FORCE` and `FORCE_COLOR` do not enable board colour in redirected output: use the live pane capture.

`python3 ci/release-demo.py --window OUTPUT_DIR` writes `window.ansi` and `window.png`: one full tmux window framed as a macOS terminal, with the main agent's chat on the left, a live `board --watch` top right and a fish prompt bottom right, plus the real pane headers and chip line. A second private tmux server attaches to the demo server so tmux draws the whole window. The chat replays `ci/fixtures/demo-chat.ansi`, so the shot never starts a real agent. `Demo.window_scene` adds the M4 state the chat refers to; keep the two in step.

Rerecord the chat only when Claude Code's UI changes noticeably: `python3 ci/release-demo.py --record OUTPUT_DIR` is the one mode that starts a real `claude`, in a throwaway demo-studio repo on the private server. Attach with the printed command and run four turns: ask for a dark mode toggle in a mission with a worker, wait for the worker's progress notice (the recorder sends it about 20 seconds after the worker appears), ask what is waiting on you, then type an answer without sending it. `touch OUTPUT_DIR/capture-now` captures the chat pane, replaces scratch paths, user and host names, and refuses to write the fixture if private text remains (the raw capture then stays in OUTPUT_DIR for review). Read the fixture before committing it.

Run `RELEASE_DEMO_TEST=1 bash tests/release-shots.sh </dev/null` to check the complete local recipe, including colour, scene content and server cleanup; the default suite checks colour rejection and PNG sizing without starting tmux.
