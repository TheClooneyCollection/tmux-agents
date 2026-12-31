# Testing

- Never run `install.sh` from a worktree against the real home; use `./install.sh --home DIR`.

- **Never touch the user's tmux server.** Test on your own socket: `tmux -L <testname>`.
- Before pointing `TMUX=` at a test socket, check the server is up (`tmux -L <testname> has-session`) and the socket path is non-empty and not `*/default`. A failed test server plus an empty `TMUX` falls back to the user's server.
- Clean up with `tmux -L <testname> kill-server` only. Never run a bare `tmux kill-server`. Suites use `tests/helpers/cleanup.sh` to stop their delivery workers and remove only their own queue directory before deleting temporary state; never remove `default/` or shared flat-root messages.
- Test servers use `set -g default-shell /bin/sh`, so the user's shell config doesn't run in test panes.
- Stub both agents: point `TMUX_SPAWN_BIN` at a directory with `claude` and `codex` scripts that print a marker and `exec cat`, and check the marker before going on. In `tmux-spawn`, the agent type comes before the options.
- **Tests and probes use the stub agents.** A real `claude` or `codex` session uses the user's account and quota, so ask the user first: say what it verifies and roughly how many turns it takes. Afterwards delete the session records (for Claude, under `~/.claude/projects/`) and temp files it left. The one exception is the pre-release `ci/codex-probe.sh` in the release steps, which the release approval covers.
- Suites run the release build: run `cargo build --release --features test-units` in `rust/` (or `/bin/bash ci/rust.sh`) after changing Rust code, before any suite.
- Run every suite before a release; each file's header says what it covers:

  ```sh
  for t in tests/*.sh; do /bin/bash "$t" </dev/null || echo "FAILED $t"; done
  ```

  `</dev/null` matters: `tmux-spawn` reads a task from stdin when given none, so a test without it can hang.
- After touching something, run at least:

  | Touching | Run |
  | --- | --- |
  | working-time counters, state transitions or persistence | `worked-time.sh`, `work-checkpoints.sh`, `list-layout.sh` plus the message and lifecycle suites |
  | `tmux-agent-report`, `tmux-ask`, the skills' messaging rules | `needs-you.sh`, `ask-queue.sh`, `resume-messages.sh` |
  | `tmux-agents` (list, chip, picker) | `list-budget.sh`, `list-scope.sh`, `msg-waiting-ui.sh`, `skill-links.sh`, `preview-header.sh` |
  | spawn role selection (`tmux-spawn --role`) | `tests/spawn-role.sh` |
  | `tmux-spawn` | `spawn-for.sh`, `spawn-split.sh`, `spawn-names.sh`, `spawn-name-settings.sh`, `resume-messages.sh`, `sub-auto.sh` |
  | member lifecycle (spawn, depth, ownership, dismiss, resume; owner A) | `tests/members.sh` |
  | member UI (list, chip, attention; owner B) | `tests/member-ui.sh` |
  | user settings or configuration lookup | `settings.sh`, `spawn-names.sh`, `spawn-name-settings.sh`, `list-budget.sh`, `install.sh`, `install-guard.sh`, `skill-links.sh` |
  | top-level launcher, shared launch hooks or pins | `tests/launcher.sh`, `tests/start-takeover.sh`, `tests/tracking.sh`, `spawn-for.sh`, `spawn-split.sh`, `settings.sh` |
  | tracked state, untracked rows or message transitions | `tests/tracking.sh`, `needs-you.sh`, `worked-time.sh`, `list-budget.sh`, `preview-header.sh` |
  | skills or installer | `skills.sh`, `install.sh`, `install-guard.sh`, `skill-links.sh` |
  | `tmux-dismiss` | `dismiss.sh` |
  | agent IDs, record migration or identity lookup | `agent-ids.sh`, `lifecycle-ids.sh`, `list-ids.sh`, `live-names.sh` plus the message suites |
  | naming, rename or target lookup (`ta-core` `names`, `tmux-rename`, `tmux-connect`) | `rename.sh`, `names.sh`, `live-names.sh`, `spawn-names.sh`, `spawn-name-settings.sh`, `ask-queue.sh`, `resume-messages.sh` |

- CI entry points and dependencies are documented in [ci/README.md](../../ci/README.md). Run `ci/rust.sh` when changing `rust/`, and `ci/static.sh` and `ci/docs.py` when changing shell scripts or documentation; `ci/suites.sh` runs all offline suites and keeps their logs. Installation, upgrade and pinned skills CLI checks have separate local entry points.
- Every fix gets a test that fails without it; every new workflow gets a case in its suite.
- **A flaky test blocks the release** until its cause is known. Find the cause from the failure output and the code, adding the actual values to the failing assertion's message if needed, and fix it, never with a sleep. Don't rerun suites in loops or under artificial CPU load. Async tests wait for explicit conditions and assert on a message's identity (its body and `.meta`), not on how many files a directory holds.
- Bash that remains (`install.sh`, `integrations/`, `tests/`, `ci/`) targets bash 3.2 (macOS): see [environment](../design/environment.md#macos-bash-32) and [pitfalls](../design/pitfalls-and-testing.md).

## Rules that keep it fast and correct

- **The list build has a budget:** one `tmux list-panes -a` snapshot and one read of the session records per build, lookups and ancestor walks in memory, never an external command per agent or per ancestor step. A change to the open path measures start→fzf and start→first rows. See [list-build performance](../design/list-build-performance.md) and its [decision](../decisions/2026-10-04-list-build-budget.md); `tests/list-budget.sh` enforces it.
- **Sub agent states** (working, idle, done, needs you, permission, message waiting): before changing how `@state` or its markers are set, read [docs/design/sub-agents.md](../design/sub-agents.md) ("Done state and cleanup") and add a `needs-you.sh` case for the workflow.
