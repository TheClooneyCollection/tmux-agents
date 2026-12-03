# AGENTS.md

Notes for AI agents working on tmux-agents.

## Testing

- Never run `install.sh` from a worktree against the real home; use `./install.sh --home DIR`.

- **Never touch the user's tmux server.** Test on your own socket: `tmux -L <testname>`.
- Before pointing `TMUX=` at a test socket, check the server is up (`tmux -L <testname> has-session`) and the socket path is non-empty and not `*/default`. A failed test server plus an empty `TMUX` falls back to the user's server.
- Clean up with `tmux -L <testname> kill-server` only. Never run a bare `tmux kill-server`. Suites use `tests/helpers/cleanup.sh` to stop their delivery workers and remove only their own queue directory before deleting temporary state; never remove `default/` or shared flat-root messages.
- Test servers use `set -g default-shell /bin/sh`, so the user's shell config doesn't run in test panes.
- Stub both agents: point `TMUX_SPAWN_BIN` at a directory with `claude` and `codex` scripts that print a marker and `exec cat`, and check the marker before going on. In `tmux-spawn`, the agent type comes before the options.
- **Tests and probes use the stub agents.** A real `claude` or `codex` session uses the user's account and quota, so ask the user first: say what it verifies and roughly how many turns it takes. Afterwards delete the session records (for Claude, under `~/.claude/projects/`) and temp files it left. The one exception is the pre-release `ci/codex-probe.sh` in the release steps, which the release approval covers.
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
  | naming, rename or target lookup (`lib.sh`, `tmux-rename`, `tmux-connect`) | `rename.sh`, `names.sh`, `live-names.sh`, `spawn-names.sh`, `spawn-name-settings.sh`, `ask-queue.sh`, `resume-messages.sh` |

- CI entry points and dependencies are documented in [ci/README.md](ci/README.md). Run `ci/static.sh` and `ci/docs.py` when changing shell scripts or documentation; `ci/suites.sh` runs all offline suites and keeps their logs. Installation, upgrade and pinned skills CLI checks have separate local entry points.
- Every fix gets a test that fails without it; every new workflow gets a case in its suite.
- **A flaky test blocks the release** until its cause is known. Find the cause from the failure output and the code, adding the actual values to the failing assertion's message if needed, and fix it, never with a sleep. Don't rerun suites in loops or under artificial CPU load. Async tests wait for explicit conditions and assert on a message's identity (its body and `.meta`), not on how many files a directory holds.
- Target bash 3.2 (macOS): see [environment](docs/design/environment.md#macos-bash-32) and [pitfalls](docs/design/pitfalls-and-testing.md).

## Rules that keep it fast and correct

- **The list build has a budget:** one `tmux list-panes -a` snapshot and one read of the session records per build, lookups and ancestor walks in memory, never an external command per agent or per ancestor step. A change to the open path measures start→fzf and start→first rows. See [list-build performance](docs/design/list-build-performance.md) and its [decision](docs/decisions/2026-10-04-list-build-budget.md); `tests/list-budget.sh` enforces it.
- **Sub agent states** (working, idle, done, needs you, permission, message waiting): before changing how `@state` or its markers are set, read [docs/design/sub-agents.md](docs/design/sub-agents.md) ("Done state and cleanup") and add a `needs-you.sh` case for the workflow.
- **Decisions first:** record behaviour changes the user decides in [docs/decisions/](docs/decisions/README.md), one file each, indexed in its README, and answer UX questions before building.

## Working together

- Agents may share one checkout. Agree file ownership first and hand over shared files in turn. Commit only your own paths (`git commit -- <paths>`), never `git add -A` while others are working; reread HEAD and your diff before committing; never reset, stash or rebase over others' uncommitted changes (push directly if origin hasn't moved, otherwise coordinate).

## Layout

`bin/` commands, `tmux/tmux-agents.conf` bindings and hooks, `skills/` (one folder per skill, shared by Claude and Codex: `tmux-agents`, whose Codex sandbox section only applies to Codex, `tmux-agents-setup`, `tmux-agents-roles`, `tmux-agents-contribute`, `tmux-agents-perf` and `agent-chain`; keep each at `skills/<name>/SKILL.md` so `npx skills` finds them), `integrations/` per-tool glue, `install.sh`, `tests/`. Docs: README (users), `docs/guide.md` (entry page), `docs/guides/` (how-to), `docs/reference/` (specifications), `docs/reference/configuration/README.md` (user settings and overrides), DESIGN.md and `docs/design/` (how and why), `docs/decisions/` (what the user decided), `docs/guides/performance.md`. Keep them and the skills in sync when behaviour changes. No em dashes; keep the README short and move details to the guide.

**README.zh-CN.md must always match README.md.** Any change to README.md updates README.zh-CN.md in the same commit: same sections in the same order, same commands, links and code blocks, in natural Chinese rather than word for word.

## Commits and releases

- Commit style: `feat: ...`, `fix: ...`, `docs: ...`, `test: ...`, `chore: ...`.
- **Branches:** `main` is the stable GitHub default branch and moves to release tags. It also takes any change the user approves for `main` (docs, skills or code). Those changes land on `main` with `git merge --ff-only`, then `dev` is rebased onto `main`. Without user approval, changes land on `dev` and reach `main` through a release. Development and pull requests target `dev`. Keep unfinished work on mission or feature branches so `dev` stays releasable. Fix bugs on `dev` and cut a patch release; do not create hotfix branches.
- **History is one straight line.** No merge or squash commits. Rebase finished work onto current `origin/dev`, rerun CI if the base changed, and land with `git merge --ff-only <branch>` on `dev`. Push rebased feature branches with `--force-with-lease`. Confirm `git log --oneline --graph -5 origin/dev` remains one line. Never bypass required CI without explicit user approval.
- Release: for work on `dev`, turn CHANGELOG.md's "Unreleased" entries into the version and retain an empty "Unreleased" section (semver: minor for new options or changed behaviour, patch for fixes and docs). Run every suite, create the release commit and an annotated tag with `git tag -a vX.Y.Z -m "vX.Y.Z"`, then push `dev` and the tag. Fast-forward `main` to the tagged commit with `git push origin vX.Y.Z:main`. A release may instead be tagged directly on `main` without going through `dev`; afterwards rebase `dev` onto `main` and push it with `--force-with-lease`. Publish separately with `gh release create vX.Y.Z --target main --title "vX.Y.Z: <concise summary>"`. Before tagging, check new messages, HEAD and existing tags; a hold on the release must be lifted explicitly.
- Release notes: one or two plain summary sentences, screenshots only for a big visible UI change, with one-line captions (demo data, uploaded as release assets, kept small, close-ups at most about 400px tall as displayed), 3–5 short user-facing bullets, then links to the tagged CHANGELOG.md and previous-tag compare. Keep detailed options and internals in CHANGELOG.md. Before making screenshots, compare with those in the last few releases (`gh release view vX.Y.Z`); skip them when the UI looks essentially the same. When including screenshots, lead with the full-window shot (`python3 ci/release-demo.py --window`), then the board and web close-ups; read [ci/release-shots.md](ci/release-shots.md) before making them, and inspect every PNG before upload.
- After a Codex CLI upgrade and before each release, run `ci/codex-probe.sh` against the installed Codex homes and rules; it needs real Codex authentication and is intentionally outside CI. Unescalated heredoc rows are diagnostic: they may FAIL under the Codex sandbox without blocking the release, while argv, message-file and escalated-heredoc must pass.
- Reply as soon as the release is out; send follow-ups (syncs, announcements) as notices.
- Never move or delete a published tag. If something missed a release, ship a follow-up patch.
- After releasing, update your installed copy (the author: see [Author only](#author-only)). Develop only in this repo, never in an installed copy. When a task says not to release or update, don't, and say in your reply what's left.

## Author only

Steps for the repo's author; contributors skip them.

- After `dev` moves, update the user's own checkout at `~/Source/Projects/tmux-agents` on local `dev`: fetch, then use `git merge --ff-only origin/dev`, or `git reset --hard origin/dev` after a rebase. Proceed only after checking there are no tracked changes and no local commits missing from `origin/dev` (compare patch equivalence after a rebase); preserve all untracked files, and ask otherwise.

- Install every change for the user to test as soon as it is committed and its local checks pass. Don't wait for review, landing, CI or a release: fetch the commit (branch or `dev`) into the installed copy, check it out detached and rerun `install.sh`. Rebase finished work onto `dev` right away; testing and releasing are separate. Preview installs leave the refreshed Codex rules in `~` uncommitted. Release only when the user says release, and a release must not move the installed copy back to its tag while newer work is installed.
- After each release, read the "tmux-agents install" section of `~/AGENTS.md` and follow every step it lists, including the blog timeline entry. Read the file itself: Claude loads it as an ancestor instruction file, but Codex in this repo never does, and its steps change. Don't copy them here. Updating the installed copy is yours. The dotfiles rules commit and the blog timeline entry change other projects: hand each to that project's agent (`tmux-connect --list`), per the cross-project rule.
