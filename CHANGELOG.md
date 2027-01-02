# Changelog

## Unreleased

## v4.0.0-alpha.1 (2027-01-02)

### Rust rewrite

- All commands now run from one Rust binary, `tmux-agents-rs`. Run `./install.sh` to update the command links. For this release, stubs in `bin/` keep older links working.
- On release tags, the installer downloads a prebuilt binary for your platform and verifies its SHA-256. It also installs shell completions and a manual page.
- State format 2 is opt-in. Preview changes with `tmux-agents migrate --dry-run`. Run `tmux-agents migrate` or `TMUX_AGENTS_MIGRATE=1 ./install.sh` to back up and verify the original files before conversion. **Before downgrading to 3.0.x**, [restore the backup and remove `state-version`](docs/guides/install.md). Older versions cannot read the converted files.
- The Bash fallback is gone. The old Rust selection file is ignored, and `tmux-agents rust` and overrides such as `TMUX_AGENTS_RUST=none` only print a migration notice.
- `--version` and the MCP server report the workspace version from `rust/Cargo.toml` and the commit, for example `4.0.0-alpha.1 (abc1234)`.

### Agent names

- **4.0 change:** Pass only the task name to `--name`. `tmux-spawn`, `tmux-agents start AGENT` and `tmux-rename` always add `<kind>-<project>-`. The role's configured agent determines the kind. Use `--exact` for a full name to avoid adding the prefix twice.
- Generated names use one dash per non-ASCII byte on both macOS and Linux. For example, `café` becomes `caf--`.

### Mission tasks

- Workers can claim, finish and release shared tasks with `tmux-agents mission task`. Import dependencies from Markdown and track progress across sub-missions.
- Spawned Codex workers can claim tasks in the project's existing mission directory under workspace-write sandboxing.
- Automatic claims skip titles starting with `Gate:` and exclude them from failure counts. Claim gates by task ID.

### Web board

- Every layout shows agents without missions. Needs you counts their requests, and each project's lane matches its contribution to the banner. Labels use the correct singular and plural forms.
- Running skips idle agents. Projects with only earlier completions show the earlier-done toggle without empty lanes or a timeline until expanded.

## v3.0.1 (2026-12-26)

`tmux-agents mcp`, `tmux-agents run` and `tmux-agents attach` remain **experimental**.

- Live wrapped agents now appear in `tmux-agents --list`, `tmux-peers` and snapshots. Offline wrappers are skipped.
- Wrapped Claude and Codex agents now show when they are working. Claude output that resembles a status line no longer triggers a false working state.
- `tmux-ask` delivers messages from panes to MCP-only agents through their mailboxes. Errors explain missing connections and how to identify the sender.
- `tmux-peek` trims blank rows from wrapped agent previews.
- `tmux-peers` runs faster by skipping Python when no live wrapper is present.

## v3.0.0 (2026-12-25)

### Highlights

`tmux-agents mcp`, `tmux-agents run` and `tmux-agents attach` are **experimental**. They have been tested with stub agents and their behaviour may change.

- A shared Python core gives tmux panes, foreground agents and MCP clients one agent registry and persistent per-agent mailboxes.
- Run an agent outside tmux with `tmux-agents run`. A built-in terminal emulator tracks the screen for previews, status and message delivery.
- Watch a wrapped agent with `tmux-agents attach NAME`, or add `--input` to type into its terminal.
- Use the [MCP server](docs/guides/mcp.md) to send messages and check the inbox on demand.
- Python now handles mission records and dispatch, configuration parsing, the terminal and web board model, agent list snapshots and `tmux-ask` message processing.

### Changes in behaviour / upgrade notes

- The terminal board now opens on running work in the current project. Press `c` in watch mode or pass `--current-all` for the previous full view. Press `p` to return to running work. JSON and web views still default to the full project.
- Put Python 3.9 or later on `PATH` as `python3` before upgrading. Perl is no longer required. The internal Perl scripts and `tmux-agents-records.awk` have been removed.
- The agent list keeps records with a non-numeric `closed=` value.
- `tmux-ask` imports queued messages from the old temporary directory. Delivered messages remain in the mailbox's `cur/` directory.

## v2.11.0 (2026-12-21)

- Install project hooks globally so your existing global tmux hooks keep firing in project sessions.
- Use `name=NAME` in a main-sequence row to give main that exact name in tmux-agents and in Claude's `--name` and `--remote-control` arguments.
- Show Claude's folder trust prompt as a permission request and pause the resume timeout while you decide.
- Share cached snapshots across web board requests to reduce repeated work under load.
- Document the [decision on agents beyond tmux](docs/decisions/2026-12-21-agents-beyond-tmux.md).
- Wait for project hooks in each session, check the dropped-arguments warning during a role override and rebalance CI shards using measured suite times.

- Offer an fzf profile picker with a role-table preview when starting a chain interactively with several saved profiles and no default, profile or role flag. Add `--pick` to force it (preselecting the default) and `--no-pick` to skip it; cancelling creates nothing.
- Leave chain review, tests and CI watching to each project: the agent-chain skill treats reviewer and runner as available roles, with workers running existing tests by default. tmux-agents keeps its own gates in AGENTS.md, and the interface preamble no longer mandates a reviewer or CI runners.
- Start chains in the current interactive pane by default, with `--new-window` for a separate window. Keep target, named window and project-picker launches compatible, and label all chain mains with their main role, adding a suffix only for collisions.

## v2.10.1 (2026-12-09)

- Keep open web board dossiers visible during refresh and validation, preserving scroll and focus while fresh data arrives and closing missions that disappear.

## v2.10.0 (2026-12-09)

- Add a bilingual landing page with a sample mission board and automatic GitHub Pages deployment.

- Preserve landing interfaces and route follow-up work into real sub-missions with independent branches and continuation boards.

- Batch board Git commit lookups, preserve valid commits when a batch fails, and keep one replaceable cache per mission so shared branches and changing inputs do not evict each other or grow the cache.

- Add named chain profiles with complete role and argument presets, a separate default for new chains, and live switching for future role launches; status separates active choices from each agent’s recorded launch settings.

- Let ci-ok tolerate macOS suite shards cancelled before getting a runner, logging each exception while preserving failures for executed shards and all other jobs.

- Mark reports with hoverable dots on board Timeline bars and distinguish mission history log kinds, keeping legacy progress entries styled as status.

- Automatically log mission members’ requests, replies, notes and reports once, with concise summaries and retained-message links; distinguish spawn, status, report, request and note entries while preserving older progress history.

- Warn, log helper usage and quietly notify main when `tmux-spawn --mission` exceeds the helper limit, while allowing the spawn and directing follow-ups through `mission send`.

- Add `mission send --base BRANCH` to override the dispatch base and landing target; `--from-parent` keeps the parent starting commit when combined.

- Honor explicit window and pane `@hidden` markers on mission boards while preserving stored mission records, history and document links.

## v2.9.0 (2026-12-03)

- Show loading and retry states on the web board, keeping existing missions visible during slow refreshes and failures.
- Start agents and chains outside tmux by creating or reusing a project-named session and attaching from a terminal; redirected launches leave the session running and print the pane ID.
- Add `tmux-agents-roles` for configuring chain roles and `tmux-agents-contribute` for contributing agent support.
- Install every bundled skill for Claude automatically, matching Codex skill discovery.
- Silence background tmux hooks so command output does not open a full-screen view over the active pane.
- Send one plan-ready request with the plan path and summary; revisions send an updated summary directly.
- Batch mission landings on `main` or `dev` without per-landing CI waits; one fresh runner checks the final branch heads and failures become fix missions.
- agent-chain: after an interface spawns 5 helpers, route new work to a fresh interface in a separately branched sub-mission with a real child ID such as `M85-1` and a task-derived title. Workers integrate tested parts with atomic ref updates; interface reviews and checks the result.

- Accept `tmux-ask --mission ID` for plain requests, replies and notices, adding the mission label once and logging progress.
- Configure the chain base branch per project for mission dispatch, landing instructions and board Git views; defaults to `main`.
- Add `mission send` as the chain task entry point: start or replace an interface, send it a request, or open a separately branched sub-mission at the helper limit. Landing turns use `--landing` (automatic for `ready-to-push`) and stay with the current interface even at the limit. `mission show` displays `helpers N/LIMIT`; configure the default limit of 5 with `@tmux_agents_interface_limit`.

## v2.8.1 (2026-12-03)

- Keep `main` at the latest stable release and use `dev` for development and pull requests.
- Document linear landing on `dev` and promoting release tags to `main`.
- Run push CI on both `main` and `dev`.

## v2.8.0 (2026-12-02)

- Add read-only `main-sequence diff` with aligned text and JSON output to compare configured windows, order, directories, main agents and resume IDs against the live session group.

## v2.7.0 (2026-12-01)

- Keep terminal watch exits quiet when a quit signal interrupts painting, while preserving ordinary write errors and exit status.
- Show hidden members in the default agent list with their owner, respecting window scope and the configured session prefix. Visible members still require `ctrl-a`; ordinary chip counts and done cleanup continue to exclude members.
- Pick a project from a searchable web board popover, ordered by attention and active missions. Distinguish empty projects from unknown links.
- Share scope, project, layout and open mission in canonical URLs; browser Back/Forward restores the complete board state, including legacy links.
- Read message and spawn input before queue locks, reject missing recipients, and bound stdin reads to two seconds. Positional messages accept idle pipes without waiting and reject conflicting stdin. Identity and queue lock waits fail after five seconds with the lock path.

## v2.6.0 (2026-12-01)

- Resolve mission document and worktree paths from the caller's current directory, reject missing files or directories, and preserve document roots. Register docs during mission creation too; unavailable web docs now explain why and link back to their dossier.

- Show role emoji and short names in web mission chips, explain their status markers in a legend, label dossier timeline entries with author chips, and filter timelines by Team member. Main stays out of mission rows; overflow chips open the full team.

- Keep an empty Needs you lane neutral, infer missing avatar roles from agent names, and show unrecognized roles as a neutral question-mark emoji in the web board.

## v2.5.0 (2026-12-01)

- Tighten web mission rows, fold today’s completions per project, color lanes and agent roles consistently, and clip the agent timeline to the last hour with working-only hatched ends.

- Switch the web board between compact List, status Lanes and an agent Timeline, with a shared Auto/Light/Dark theme, needs-you overview and persistent mission dossiers. Read registered Markdown docs and retained reports directly from the dossier.

- Add mission goals, registered and discovered docs, retained reports, bounded commit history and crew to board JSON; show goals beneath terminal mission titles. Set goals with `mission add/set --goal`, register documents with `mission set --doc`, and attach retained reports with `tmux-ask --summary --mission`.

- agent-chain: send corrections and scope changes as requests even while an agent is working; keep notes for FYI/progress requiring no action.

- Improve board-watch test failures with stderr and output-tail diagnostics; rebalance CI shards to include board-data coverage and missing suite timings.

## v2.4.0 (2026-11-30)

- Migrate bare Claude/Codex project commands to configured role mains, including the home window; native resume command rows also retain their conversation IDs.

- Preserve configured main-sequence projects that have never had a window in the current session; `--add-missing` opens pending projects before saving, while later closing an opened window still removes its row.

- Expand `{name}` in configured Claude role arguments to the final pane name; resume-only role launches retain those defaults for conversation and Remote Control naming.

- Automatically save main-sequence window order, names, directories and current main conversations; restore role-aware mains with a project board and shell, plus configurable web-board and startup integration.

- Launch a configured role directly with `tmux-agents start main` (or another role), using its agent, arguments and exact `<project>-<role>` name. `--name` overrides the name; explicit `-- ARGS` replaces role arguments. `start AGENT --role ROLE` also assigns a role, and exit resume commands retain it.
- Keep same-mission workers nested under their done or idle parent in every terminal and web board view. Done parents with active descendants stay visible and do not contribute to folded done counts.
- Board watch view keys (`p`, `r`, `A`) return to the previous view when pressed for the current view. Before the first switch they leave the current view and selection unchanged.
- Let a relaunched parent dismiss helpers detached by its earlier same-named instance, including their descendants. Unrelated peers remain protected, and `--keep-children` still relinquishes ownership.
- Refuse positional spawn tasks combined with non-empty stdin instead of silently losing the stdin brief. Empty stdin and open idle pipes remain valid.
- Warn in `tmux-agents status` and `tmux-agent-report --needs-you` when a tracked pane lacks launcher hooks or a role, with a command to restore automatic state updates or claim the role. Panes with a role get a shorter `start ROLE` relaunch suggestion.
- `tmux-spawn --role interface` prepends a one-line preamble naming `tmux-spawn` and the agent-chain skill, so interfaces dispatch workers, reviewers and runners instead of implementing. It forbids committing directly on main without prescribing a project-specific landing command.
- Clarify that mission labels such as `[M3 title]` belong in request text; `tmux-ask --mission` is for `--note` progress logging. Using it on a request now explains how to add the text label.
- agent-chain: idle or done agents need a request to act; notes wait until they next work. Author release guidance delegates cross-project follow-ups to those projects' agents.
- Document a known case where needs-you can remain after an answer, with ordinary progress reporting as a workaround; the investigation is recorded without changing state behavior.

## v2.3.0 (2026-11-29)

- Put the mission ID before the role in new `tmux-spawn --mission ID` default names, such as `codex-tmux-agents-m23-worker` and `claude-tmux-agents-m22-runner`. Collision suffixes stay last (`codex-tmux-agents-m23-worker-2`); explicit names, live agents and calls without `--mission` are unchanged.

- Run offline CI suites in four balanced shards per OS and split spawn naming coverage into two suites; local full-suite runs remain unchanged.

- Keep the most recently active done agent visible in unfinished missions when all attached agents are done, in terminal and web boards.
- Clarify that agents ending a turn waiting for the user must report needs-you, including plain-text questions.

## v2.2.0

- Logging a mission decision now moves `needs-decision` back to `active`, records the status change and prints it. Other statuses and log kinds stay unchanged.

- Mission boards attach agents by their `--mission` tag, keeping workers and runners with their mission without pulling in main or duplicating agents. Spawning preserves the responsible owner; older untagged owners remain a fallback except main. Terminal, JSON and web share the same grouping.

- Board views fold done agents into dim count summaries by default, retaining pinned mains and ancestors of active or idle descendants. Watch `d` and the web checkbox reveal them; JSON and mission outcome lines stay unchanged.

- Completed missions no longer claim live agents by owner name. Their outcome/history stays visible while agents remain in their parent tree, pinned or unassigned; web project views also exclude agents matched only by a done owner.

- `tmux-spawn --mission ID` keeps the role in mission-specific names such as `codex-tmux-agents-worker-m23` and `claude-tmux-agents-runner-m22`; calls without a role keep `codex-tmux-agents-m23`. Collision suffixes follow the mission ID, explicit names still win, and live agents are not renamed. All roles keep the mission owner.

- Separate project boards with a spaced, dim terminal-width rule or a web divider. Watch keeps the cached spinner animating and accepts keys while a slow snapshot renders.

- `board --running` now shows only active work and its ancestors, hiding idle-only missions and projects consistently in terminal, JSON and web views. Web history uses structured entries, relative timestamps, completion checks and phone-friendly wrapped text. Watch mission rows mark collapsed or expanded history; empty histories show an explicit hint in watch and on the web. Space also toggles history, and expanded logs and footer hints wrap by display width.

## v2.1.0 (2026-11-29)

- **Docs:** add matching Core ideas sections to the English and Chinese READMEs, covering traceability, direct control, role-based coordination and local file storage.

- `board --watch --serve [PORT]` runs the terminal and web boards together, waits for successful server startup, shows the actual address in the footer, and stops the server when watch exits.

- The mission board adds cross-project `--running` and `--projects` views, full-history `--json`, `--log N`, watch view keys and a mission history picker. `--serve [PORT]` provides a read-only phone-friendly board on `127.0.0.1` (Python 3, default port 8765), ready to expose with Tailscale Serve.

- `tmux-agents mission` errors for tab, LF or CR name the flag or argument and show the value escaped.

## v2.0.0 (2026-11-28)

Mission teams: one main agent leads helpers chosen by role, and a live mission board in tmux tracks them. Breaking: Agent Fleet Command integration and the agent-chain clear/rejoin flow are retired.

- `tmux-agents role ROLE [--from ME]` lets an existing named top-level agent claim its chain role, initialize missing tracking and recover a missing agent kind from its process tree (including configured Codex profiles), preserving known kinds and session IDs; conflicting assigned roles are refused. Status hints only for the caller with no parent or claimed role, so mains started outside the chain launcher can join the pinned board tree.
- In `tmux-agents board --watch`, press `a` to toggle all completed missions immediately; a footer shows the toggle and quit keys.
- The mission board pins the project main and its tree, shortens unambiguous names, shows completion outcomes and missing-owner attention, and folds all but the three most recently completed missions (`--all` expands them). Displayed mission owners and their descendants stay under their mission headers; folded completed missions keep their owners pinned.
- The mission board uses status glyphs and terminal colour (`NO_COLOR` disables it), orders missions newest first and sibling agents by attention, and animates working glyphs at the chip frame rate when the full board fits in the pane.
- Retire the agent-chain clear/rejoin flow; the separately maintained wrap-up skill owns resume. Agents with open helpers record `tmux-agents status` in the handoff "Resume steps".
- Retire Agent Fleet Command integration in favor of the local mission board. Mission logging is local only; chain skills no longer mirror missions or check a Fleet inbox.
- `tmux-agents status` (alias `resume`) combines identity, peers, roles, missions, notes, queue and handoff state; `--handoff` explicitly includes the body. Trusted panes can omit `--from` for missions and opening agents; `tmux-peers --me` prints the name only.
- Direct long messages support `tmux-ask --summary TEXT` with stdin or positional bodies, retaining the full text behind a `tmux-read` pointer. Nameless `--reply` answers the latest requester; existing file input stays compatible.
- Role spawns report their resolved agent, args and source, record `@role` and warn about implicit inheritance or dropped role args. `--plain` silences the inheritance warning. All seven roles and their args are snapshotted per chain; new launch flags and `chain-config set` configure them.
- `tmux-spawn --mission ID --open` combines mission ownership, spawn logging and opening the pane. Composite mission status/completion commands can notify peers; notes and reports with `--mission` append local progress. `tmux-agents ci [--watch] [REF]` summarizes GitHub Actions results.
- Claude questions keep their needs-you state when a permission notification arrives while the question is open.
- Add `install.sh --home DIR` for isolated trial installs, filtering inherited outside-home destinations and skipping tmux state migration. Refuse linked-worktree and outside-home installs before writing unless explicitly forced. Installation discovers Codex accounts only from environment variables; runtime account discovery is unchanged. Reject `/` as HOME and compare physical Git directory paths so tarball copies inside another repository remain installable. `--force` also backs up and replaces conflicting real files.
- `tmux-agents board [--watch [SECS]]` shows project missions, live owner trees, saved models, states and progress in a pane, with unassigned agents and a two-second watch default.

## v1.24.1 (2026-11-16)

- Digest notices now suggest `tmux-notes --from NAME --all --keep-unread`, so their already-read notes remain visible and reviewing them does not consume newer unread arrivals.
- After a manual clear, the agent-chain skill accepts "cleared, resume please" or "清完了，继续", restores existing roles through main, secondary and worker, and reviews selected work from wrap-up's temporary `HANDOFF.md`. The file is never committed and is removed when its entries are handled; restoring roles does not automatically restart unselected tasks.
- The rejoining main refreshes its existing main-sequence `resume=` with the verified new conversation ID. Codex waits for its first new-thread turn end before updating; missing or ambiguous project rows are left for clarification.

## v1.24.0 (2026-11-16)

- Quiet notes: `tmux-ask --note PEER "progress"` stores an update for any connected receiver without pasting a prompt, starting a turn or changing the reply obligation. Notes form an append-only per-receiver log with increasing ids and one read cursor; `tmux-notes --from ME` prints the unread ones grouped by sender and advances the cursor (`--keep-unread`, `--all`, `--since`, `--count`). `--mission ID` also logs the note to Fleet Command when it is installed.
- Claude agents get a one-line unread summary through the `UserPromptSubmit` hook when the user speaks; it leaves the cursor alone. Codex agents check `tmux-notes` at each turn start.
- Idle digests: any tracked agent that has been idle or done for `@tmux_agents_notes_digest_secs` (default 300, `0` disables) with unread notes gets one notice summarizing them, which marks them read. A later digest carries only newer notes and opens with "Continuing from last update ..." until the user speaks: a real Claude prompt, or a Codex turn whose notify inputs carry no tmux-ask header, resets that marker. No new notes, no digest; working, needs-you and permission states are never interrupted.
- Bare `tmux-notes --count` resolves the agent from `$TMUX_PANE` with one tmux lookup and no Perl, prints just the unread number and `0` on any miss, cheap enough for a status line.
- The "stopped without replying" reminder is a quiet note instead of a chat notice; the reply obligation and its list display are unchanged.
- The agent-chain and tmux-agents skills send progress, handoffs and partial completions as notes; awaited results and anything needing the user (release done, CI failure, push approval, decisions) stay replies, requests or notices.

## v1.23.4 (2026-11-15)

- Clearing a session by hand is supported: after Codex `/new`, a turn end reported with the agent's verified id adopts the new thread for the pane and its record, so tracking and `tmux-spawn --resume` follow the newest conversation instead of leaving the pane working forever. The first turn end after such a switch counts even when its inputs omit the previous delivery token; the owed reply slot is left as is.
- The "stopped without replying" reminder is not sent while a descendant is still working; it fires at a later turn end if the reply is still owed. A new prompt or delivered message clears the previous progress label, so reminders and the agent list no longer show a report from hours ago.
- `tmux-peers` and `tmux-connect --list` show the recorded agent (claude, codex or the Codex profile) for tracked panes, with `(exited)` when that executable is gone from the pane's process tree, instead of the shell that started it. The `claude`/`codex` type shortcuts in `tmux-connect` use the same source.

## v1.23.3 (2026-11-15)

- Spawned Codex helpers and profiles waiting at the startup folder trust confirmation now show permission attention, pause work timing, and notify their parent once. Trust remains a manual user choice.

## v1.23.2 (2026-11-15)

- The `chain-reset` skill and `tmux-clear-context` are removed: the user clears agents by hand and tells the main it is the main of an existing chain. `install.sh` removes the stale `tmux-clear-context` and `chain-reset` links left by v1.23.0 and v1.23.1.
- The agent-chain skill says what a restarted main, secondary or worker does: find its members with `tmux-peers` and re-brief them on their roles and the current goal instead of starting a new chain.
- The Claude session id recorded on turn start (v1.23.0) stays.

## v1.23.1 (2026-11-15)

- `tmux-clear-context` treats Claude and Codex dim prompt suggestions and placeholders as an empty prompt, so an idle agent showing a gray history suggestion or `Ask Codex to do anything` can be cleared; non-dim drafts and a cursor past the input start are still refused.
- A refusal after the command was typed erases it again when the pane still shows exactly that input; otherwise the input is left as is and the error says so. Working refusals show the age of the recorded state.

## v1.23.0 (2026-11-15)

- `tmux-clear-context --from ME PEER` clears a stopped Claude or Codex descendant in place (`/clear` or `/new`), refusing working agents, copy mode, recent typing, queued messages and nonempty prompts; it keeps the pane, names and connections and rebinds the Codex thread on its next turn.
- Claude records its new session id on each turn start, so `tmux-spawn --resume` reopens the conversation that followed a `/clear`.
- New `chain-reset` skill: after the user clears the main, `/chain-reset` collects unfinished work, clears and re-briefs the secondary and worker, and reports the three names and carried work.

## v1.22.0 (2026-11-15)

- Project sequences accept `command=CMD` rows and command-field edits. Commands run in the configured shell at the project directory, then leave an interactive shell even after failure; plain windows ignore resume with a warning.
- Agent chains follow the `missions` skill when `fleet-command` is installed, using missions and inbox replies for fleet instructions while retaining ordinary tmux messages.

## v1.21.2 (2026-11-15)

- Hide stale closed-by-user hints in `tmux-peers` when a connected live agent reuses the closed agent's name, while preserving its saved conversation.
- Mark and order the caller's window correctly in `tmux-connect --list` and the picker when sessions share linked windows.

## v1.21.1 (2026-11-14)

- Write relative install links when both paths are under HOME, preserving existing correct links and absolute targets outside HOME.

## v1.21.0 (2026-11-14)

- **Turn state replaces the request ledger.** Running turns show working; ended turns show idle at the top level or done for sub agents, including background waits. Parents show live nearest-working-descendant `waiting on` text without accruing work. Replies need no request ID, and a one-slot stop notice remembers only the latest requester. Notice-only turns preserve existing needs-you attention. Codex agents explicitly report needs-you before asking the user. Old request-ID and wait/local flags remain accepted with deprecation notes; installation migrates stale ledger state. Message headers carry delivery tokens distinct from archived-message pointers.
- **Pass agent CLI arguments through `tmux-spawn`.** Put arguments after `--`; they follow tmux-agents' injected flags, are saved with the sub-agent session and return on resume. This changes `--`: it no longer introduces task text. Task input keeps its positional, stdin and `--message-file` forms; use stdin or a message file when combining a task with agent args. A lone multi-word value after `--` warns because it commonly meant a task; arbitrary arguments cannot be reliably distinguished from task text.
- **Re-run `./install.sh` after updating.** It links `turn-state.sh`, removes the retired `tmux-request-state` link and, when run inside tmux, migrates that server's ledger state to turn state. Claude settings, Codex rules and the tmux configuration are unchanged. Restart running agents, or start new ones, to pick up the updated `tmux-agents` and `agent-chain` skills.

## v1.20.0 (2026-11-14)

- **Project launchers.** `tmux-agents main-sequence` opens configured project windows in order, with optional names, plain shells and sticky main resume IDs; `chain` picks from the current directory, saved projects and an optional Git scan root. There are no built-in project directories or default scan root. Shared config supports `list`, `add --at N`, `set` and `unset`, and reads the legacy project file until the new XDG config file exists. The setup skill offers project selection, ordering, optional shell placement and scan-root configuration without requesting resume IDs.
- **Chain main resume.** `tmux-agents start chain --main-resume ID` resumes only the main conversation. Claude submits `/rc` before the chain brief; Codex and its profiles resume with the brief. Invalid or unavailable IDs and unsupported agents warn and start a fresh main. Secondary and worker remain fresh.
- **Spawn profile inheritance.** Helpers default to the named caller's recorded Codex profile, even when a shared tool process carries another account's environment. Resume retains the recorded profile or falls back to the parent when no kind was recorded; an explicit agent overrides either default. Plain `codex` uses the default home.
- **Re-run `./install.sh`** to link `tmux-agents-main-sequence`, `tmux-agents-chain` and their helpers and to refresh the Codex rules. Merge `Bash(tmux-agents main-sequence:*)` and `Bash(tmux-agents chain:*)` into Claude settings.

## v1.19.0 (2026-11-14)

- **Explicit long messages with `tmux-read`.** Combine a positional summary with `tmux-ask --message-file PATH` to keep the file for 7 days and deliver the summary plus `Read the full message here: tmux-read <id>`. Any agent, or the user in a plain shell, can read it with `tmux-read <id>`; it needs no tmux connection. Ordinary messages and file-only sends paste in full without archiving, and automatic long-message truncation is removed. Relays can reuse the original pointer.
- **Message files for requests and tasks.** `tmux-ask` and `tmux-spawn` accept `--message-file PATH` for literal message text from a readable regular file up to 1 MiB. Symlinks are rejected and stdin is ignored without being read. Positional task text still conflicts with the option in `tmux-spawn`; `tmux-ask` uses it as an explicit summary. `tmux-spawn` does not allow it with resume or list-closed operations.
- **Resume hints and in-place resume.** When a Claude or Codex agent exits back to a shell, the pane prints a ready-to-run resume command: `tmux-agents start ... -- --resume <id>` (Claude) or `... -- resume <id>` (Codex) for top-level agents, falling back to the picker form without a known ID, and `tmux-spawn --resume-id <id> --here` for sub agents and chain members. `tmux-spawn --resume ... --here` reopens a closed sub agent in the current plain shell pane, keeping its membership, conversation and pending requests, and its parent if still live. Without `--here`, resume still opens a hidden window.
- **Unanswered request notice.** When a sub agent ends its turn with another agent's request unanswered and nothing to wait on, the requester gets a notice, such as `worker stopped without replying to your request r1a2b3c4d5e6: running tests`, besides the `◆ needs you`. It is sent once per request until the sub agent does new work. The skills also tell sub agents owned by an agent to ask it rather than open a question tool, to end their turn after replying, to stop after 3 failed attempts, and never to dismiss or retry an agent for silence alone.
- **Claude hook hardening.** A Claude agent's `⚠ permission` now clears on its next tool call, so denying a tool no longer leaves it red until the turn ends. A Claude agent asking you a question (`AskUserQuestion`) shows `◆ needs you` as soon as it asks, until you answer. A turn that ends on an API error (`StopFailure`, such as a rate limit) now ends the turn like `Stop`, instead of leaving the agent working.
- **MCP input dialogs need you.** When an MCP server asks a Claude agent's user for input (a form or a browser URL), the agent shows `◆ needs you` until the dialog is answered, declined or cancelled, like `AskUserQuestion`.
- **Reply overdue removed.** The `◷ reply overdue` list section, row suffix and chip count are gone, and `@tmux_agents_reply_overdue_secs` / `TMUX_AGENTS_REPLY_OVERDUE_SECS` are no longer read. It fired on agents legitimately waiting on others and still needed `tmux-peek`. Request-ID completion, `needs you` and `message waiting` are unchanged; use `tmux-peek` when a reply seems slow.
- **Agent-aware reply guidance.** Requests supply Claude with a quoted heredoc reply, Codex and configured profiles with quoted short arguments or a unique `mktemp` / `--message-file` form, and unknown executables with quoted plain argv for portability. Request ID handling is unchanged. Codex code-mode guidance treats `exec_command` as a shell tool, keeps tmux commands in separate calls and uses narrow escalation if socket permission denial persists. When a command can't reach tmux, it now says whether permission was denied or the server socket is missing or inactive.
- **Resumed Codex tracking.** A Codex conversation resumed through `tmux-agents start codex -- resume` can bind to its new live agent identity even when a closed historical record owns the thread. Completion notifications now update state and worked time; late callbacks and conflicting live owners remain rejected.
- Done agents retain their last report as `done · <text>` in list activity and the status chip. Empty reports keep the existing fallback, and stored activity is unchanged.
- Ownership survives a gone ancestor: a sub agent stays owned by its nearest live owner even if a pane higher up has closed, so `tmux-dismiss` and `--done` cleanup still reach it. Malformed parent IDs and cycles are rejected.
- **Codex compatibility probe.** Add a local, bounded probe for command access after Codex upgrades and before releases; it uses a private tmux server and is not part of CI.
- **Re-run `./install.sh` after updating:** run it from the installed checkout (after checking out the new tag for a tag-pinned install) to link `tmux-read` and refresh the Codex rules copied into each Codex home. For Claude, merge the new `Bash(tmux-read:*)` allow rule from `integrations/claude/settings.json` into your settings. Restart running Claude agents to pick up the new hooks, and restart or start new agents to pick up the updated `tmux-agents` and `agent-chain` skills.

## v1.18.0 (2026-10-29)

- **Request-based completion.** Each `tmux-ask` request now has its own identity and resolves when its reply arrives, whoever the requester is, so a member or helper answering a nonparent no longer stays working or turns `needs you`. Other pending requests, parent tasks, local work and background waits stay outstanding. An agent that ends a turn with unanswered requests and nothing else to wait on needs the user. Requests to panes that are gone no longer block their requester. Local work inferred from a user prompt ends with its turn; only explicit `--local` needs `--local-done`. Answered and cancelled request records are kept for seven days.
- **Visible sub agents return to a shell.** When an agent in a new `tmux-spawn --split` pane exits, its worked time is saved, its record closes, its peers are disconnected and the pane returns to tmux's `default-shell`. The returned shell gets the pane's original environment back, without the agent's `CODEX_HOME`, identity pins, depth or launch `PATH`. Set `@tmux_agents_sub_exit keep` (or `TMUX_AGENTS_SUB_EXIT=keep`) to keep the dead pane as before. Hidden spawns and resumed agents are unchanged. This changes the default behaviour of visible splits.
- **Explicit `needs you`.** `tmux-agent-report --needs-you "reason"` lets any tracked agent, including a top-level main, ask for the user with a reason shown in the chip and list. It never answers or completes a pending request and survives turn end; the next turn start, progress report or new request clears it. Tracked top-level agents in this state now appear in the chip and the default list. Use `--waiting` instead when waiting for agents or background work.
- Running agents keep the skill text they loaded; restart them, or start new ones, to pick up the updated `tmux-agents` and `agent-chain` skills. No rules or Claude settings changed, so `./install.sh` and re-sourcing the tmux configuration are not required for this release.

## v1.17.1 (2026-10-22)

- **Preserve state on pasted notices.** Claude's pasted-content wrapper around rename notices no longer wakes idle helpers or clears background waits, preventing false `needs you` alerts. User text accompanying a wrapped notice still starts work.

## v1.17.0 (2026-10-16)

- **Chain help.** `tmux-agents start chain --help` and `-h` now print usage and succeed without needing a tmux server.

- **Commands in shell popups.** `prefix + C-s` now chooses from saved fish/bash/zsh history or accepts a new command; plain shell mode moves to `prefix + S`. `@tmux_agents_shell_key` keeps its meaning but defaults to `S`; the new `@tmux_agents_command_key` defaults to `C-s`. Re-source the configuration after updating; both shortcuts support environment overrides and `none`. Agents can run `tmux-shell --from NAME --command CMD` directly.
- Successful commands show a configurable countdown (three seconds by default); any key keeps the pane open as an interactive shell. Failures stay open with a shell prompt. Command/status records remain in the panel after the pane exits; `ctrl-x` clears them, and owner dismissal clears owned records. These are not resumable agent sessions. The history picker uses fish for fish history and Perl for bash/zsh history, with fzf for selection; it needs no Python runtime.
- **Faster shell popups.** `tmux-shell` batches its tmux calls (30 to 11 before the shell starts) and opens the popup before refreshing pane labels: about 290ms to 140ms before the shell starts.

## v1.16.0 (2026-10-16)

- **Target and name chain windows.** `tmux-agents start chain [DIR] --target session[:index] --name NAME` creates a detached window in an existing session, including from outside tmux; a bare session selects the next free index. Without a target, the launcher still opens and focuses a window in the current session. The default name remains the directory basename (`root` for `/`). Window renaming is disabled before startup. Flags can appear in any order, all role choices are validated before creation, and success prints exactly the new pane ID plus a newline. These new options are a minor release feature.

## v1.15.0 (2026-10-16)

- **Shell popups.** `prefix + C-s` or `tmux-shell` opens an independent shell in the hidden project session; `prefix + d` detaches it while it keeps running. Browse shells with `prefix + a`, reopen with Enter and close with `ctrl-x`. Agents use `tmux-shell --from NAME` to create owned shells that close with their owner. Shell exit removes the pane without a closed record or resume; history follows the configured shell, with no separate command log. Configure `@tmux_agents_shell_key` before sourcing the tmux configuration (`C-s` by default, `none` to disable; `TMUX_AGENTS_SHELL_KEY` overrides). Re-source to apply changes; the previous key is removed only if it still holds our binding.

- **Re-run `./install.sh` after updating:** run it from the installed checkout (after checking out the new tag for a tag-pinned install) to refresh the Codex rules copied into each Codex home. This adds permission for `tmux-shell --from`. For Claude, merge the new `Bash(tmux-shell --from:*)` allow rule from `integrations/claude/settings.json` into your settings.

## v1.14.0 (2026-10-13)

- **Limited support for other agents.** `start`, `tmux-spawn`, chain roles and `chain-config` accept executable basenames on PATH; configured Codex profiles take precedence. Other agents launch without injected prompts or Claude/Codex flags and have no automatic tracking, worked time, permission setup or resume. Spawn tasks and unknown-main chain requests must be sent manually with `tmux-ask` once the agent is at its prompt. See [agent support](docs/guides/agents.md) for capabilities and limitations. Claude/Codex and configured profiles keep their existing behavior.
- **Behaviour change: `tmux-spawn`'s first bare word is an agent.** A single leading word is now validated as an agent selector (Claude, Codex, a configured profile or an executable on PATH), so `tmux-spawn summarize` fails and `tmux-spawn test` would launch `test`. Previously a word that was not a profile became the task. Put options first or pass the task on stdin.

## v1.13.1 (2026-10-13)

- **`install.sh` keeps links that already point to the install.** A command or skill link that resolves to the right target, such as a relative link tracked in dotfiles, is left as is instead of being rewritten as an absolute path on every upgrade. Links to anything else are still replaced.

## v1.13.0 (2026-10-13)

- **Configurable chain roles.** Choose Claude, Codex or a configured profile independently for main, secondary and worker through settings or `start chain --main/--secondary/--worker`. Inspect choices with the read-only `tmux-agents chain-config --sources`. Defaults stay `claude`/`claude`/`codex`; existing instruction-file preferences and existing mains are preserved. This adds options and is a minor release feature.
- **`chain-config` shows settings, not live members.** It reports what new chains start from; use `tmux-peers` to see a running chain's members.
- **Re-run `./install.sh` after updating:** run it from the installed checkout (after checking out the new tag for a tag-pinned install) to refresh the Codex rules it copies into each Codex home. Without it, Codex mains and secondaries cannot run `tmux-agents chain-config` in the sandbox. For Claude, merge the new `Bash(tmux-agents chain-config:*)` allow rule from `integrations/claude/settings.json` into your settings.

## v1.12.2 (2026-10-07)

Both changes are fixes that bring behaviour in line with the docs, so this is a patch release.

- **Top-level agents finish idle.** A top-level agent with nothing pending goes idle at turn end and clears needs-you attention. Pending delegated or background work keeps it working; sub agents and members retain needs-you behavior.
- **Keep agent kinds in names.** Renaming and automatic naming use a recognised saved agent kind when a launch wrapper is the foreground command; unknown or removed profiles fall back to the current command. Claude keeps `claude-`; Codex profiles use `codex-`, including unnamed starts and spawns.

## v1.12.1 (2026-10-06)

- **`tmux-agents start` takes over a named pane.** Run from the pane's own shell (its terminal), it reuses a pane whose agent has quit: it keeps the name and connections, closes the old record and starts a fresh tracked agent. `--name` renames the pane first, like `tmux-rename`. From anywhere else, such as an agent's own command inside the pane, it still refuses with a clearer message.

## v1.12.0 (2026-10-06)

- **Sub-agent permission preference.** `@tmux_agents_sub_auto` / `TMUX_AGENTS_SUB_AUTO` defaults to `on`; `off` omits auto permission flags for new and resumed agents, including members, and uses agent defaults. Top-level `start` keeps agent defaults regardless of this setting.
- **Tracked top-level launches.** `tmux-agents start claude|codex|PROFILE` supplies identity pins and turn hooks without editing global agent config. It runs in the current pane with optional names and agent arguments; exit saves work, clears pane state and returns to the shell. Agent permission defaults are preserved.
- **Start a chain from the shell.** `tmux-agents start chain [DIR] [--worker AGENT]` opens a window in the chosen directory and gives Claude the initial prompt to create the chain.
- **Honest untracked status.** Agents without hooks show `-`, without worked time or inferred needs-you state; messaging still works. Codex wrappers remain optional identity-only helpers; setup recommends `tmux-agents start`.

## v1.11.0 (2026-10-06)

- **Reload your tmux config after updating** (`tmux source-file ~/.tmux.conf`): new hooks save worked time when a pane dies and mark records of removed panes closed.
- **Long-lived members.** `tmux-spawn --member` keeps chain agents out of the default sub-agent list, ordinary chip counts and bulk cleanup, while preserving attention, ownership, subtree dismissal and resume. Only top-level callers can spawn members, with ordinary caller-based depth and limits; the agent-chain skill uses members for the secondary and worker.
- **Stable list columns.** Names occupy 26 display cells, abbreviate their project prefix within their own group, and compact long labels in the middle. Activity text respects wide characters and stops before the status column.
- **Worked time.** Rows show time in state and accumulated working time. Permission and message waits pause accounting; turn completions and pauses checkpoint the totals, so abrupt pane removal loses at most the active interval. Removal hooks mark saved records closed, and reopening preserves their work. Preview headers show the full name, wrapped activity in three fixed lines, start time, age, last turn and turn count, separated from pane content by a dim line. Closing also saves the last activity. Older agents retain unknown start times and do not invent past work.
- **Preview scrolling.** Mouse-wheel and Shift/Alt-arrow preview scrolling pause follow and automatic refresh, keeping the exact content and offset fixed; `ctrl-f` or selecting another agent refreshes and resumes follow. PageUp/PageDown retain normal list paging. The fixed seven-line header stays visible over long captures.
- **fzf is required for the agent list.** `prefix + a` without fzf shows install instructions until a key is pressed instead of flashing closed; `install.sh` and the setup skill note a missing fzf without failing. Other commands work without it.
- **Docs:** settings moved to [docs/reference/configuration/README.md](docs/reference/configuration/README.md); the quick start now asks your agent to open another agent next to it.

## v1.10.0 (2026-10-05)

- **Re-run `./install.sh` after updating:** run it from the actual installed checkout to repair links that still point to the removed `skills/claude/` and `skills/codex/` folders. The skill now lives at `skills/tmux-agents/`. For a tag-pinned install, check out the chosen new tag in that installed checkout first.
- **Install the skills with `npx skills add TheClooneyCollection/tmux-agents -g`.** Each skill is one folder under `skills/`, shared by Claude and Codex (the Codex-only sandbox notes are a section of the `tmux-agents` skill). The `tmux-agents` skill offers the setup skill when the commands aren't installed yet.
- **Agent chain skill.** Say "start the chain" for a main agent you talk to, a secondary that coordinates and merges, and a worker that implements, side by side in your window. `install.sh` links the new `agent-chain` skill.
- **Safer installation updates.** Extra Codex accounts follow the runtime setting precedence and covered homes are printed. Forced links back up real files and directories first; enabling the chip layout warns about dangling skill links.
- **Continuous integration.** macOS and Ubuntu run the offline suites, installation and upgrade checks, and a pinned skills CLI integration. Static checks cover shell scripts and matching documentation; list process budgets remain enforced on hosted runners.
- **Aligned picker rows.** Searching no longer scrolls rows horizontally or matches status, parent and activity text. Only agent names and projects are searched.
- **Docs:** examples use a generic Codex profile name (`codex-work`, from `@tmux_agents_codex_homes`) instead of the maintainer's own.
- **Docs:** AGENTS.md's release routine ends with updating your installed copy as your local setup describes; the maintainer's dotfiles no longer vendor this repo as a subtree.

## v1.9.0 (2026-10-04)

- **Stable agent identities.** Names are labels; hidden IDs identify records, parentage, waiting lists and queued message destinations. Reusing a closed agent's name preserves its conversation and children, and renaming only changes its label.
- **Choose the conversation to reopen.** `tmux-spawn --list-closed` lists saved agents; `--resume-id` selects one exactly. An ambiguous `--resume NAME` lists candidates instead of guessing. Reopened agents keep their IDs and get a name suffix when needed. `tmux-peers --ids` exposes IDs to agents; the picker hides them in rows and distinguishes same-named history by time, parent and project.
- **Automatic migration.** Existing records and this server's message metadata migrate once under the identity lock, preserving conversation IDs and writing replacements before removing old records. Original record files are kept in `sessions/.pre-ids-v1/` for recovery; shared flat-root legacy queues are left untouched.

## v1.8.0 (2026-10-04)

- **Configuration in tmux.** User settings are `@tmux_agents_*` options, read in one cached snapshot per command. Existing environment overrides still win; defaults and the Codex homes global-environment fallback remain available.
- **Rename agents.** `tmux-rename` updates the pane, saved records, waiting lists, queued message identities and peer labels, and notifies the agent and its peers. Agents may rename themselves or descendants; `tmux-connect --as` uses the same migration for named panes.
- **Consistent given names.** `tmux-spawn --name` and `tmux-rename` sanitise short names and add the agent kind and directory prefix by default, keeping an existing matching prefix. Use `--exact` for a verbatim name, or set `@tmux_agents_name_format` to `exact` in tmux.conf; `TMUX_AGENTS_NAME_FORMAT` overrides that preference for a call.

## v1.7.3 (2026-10-04)

- **Docs:** AGENTS.md is reorganised from what the agents learned building v1.6 and v1.7: a run-all command and a "touching X, run Y" table instead of per-test lines, rules for flaky and async tests, the list-build budget, state changes, shared checkouts, decisions and releases. DESIGN.md's goals, architecture and script table describe the current behaviour (session records and the message queue as the only files, visible splits, --for, subtree closing, never-drop delivery).

## v1.7.2 (2026-10-04)

- **Docs:** the two READMEs are back in sync (the status line lists `○` idle and `✉` message waiting; the duplicate "Slow popup startup" section is folded into "If popups feel slow"), and AGENTS.md requires README.zh-CN.md to change with README.md in the same commit.

## v1.7.1 (2026-10-04)

- **Tests:** resume delivery checks track each original message's metadata separately from bounce notices, avoiding false failures while notices are still queued.

- **Docs:** `docs/guides/performance.md` records what made tmux-agents slow and how your shell's startup affects popups and spawns; the README gets an "If popups feel slow" check; a new `tmux-agents-perf` skill walks an agent through finding where a delay comes from.
- **Show the picker immediately.** The agent list starts fzf before building rows, then loads them asynchronously while preserving the selected agent. Startup avoids a redundant tmux check and defers the preview loop until rows arrive.
- **Popup startup guidance.** Document how slow non-interactive shell configuration can delay tmux popups, and extend the list budget to measure time and tool calls before fzf starts.

## v1.7.0 (2026-10-04)

- **Faster agent lists.** List rebuilds share pane and session-record snapshots and resolve each project directory once, speeding up opening the picker and switching window scope. Live rebuilds measured 4.5s to 0.10s for this window and 4.9s to 0.09s for all windows, with identical output. A process-budget test guards against regressions.
- **Durable messages.** Queued messages keep waiting while the receiver lives, with an amber message-waiting indicator after a long delay. Missing receivers leave saved messages and notify their senders.
- **Inspect and recover delivery.** `tmux-ask --pending` lists current and legacy messages; `--retry [--to NAME]` retries available receivers. Reopening an agent delivers its saved messages oldest first.

## v1.6.1 (2026-10-03)

- The skills tell agents to reply as soon as a request's main work is done and send follow-ups (a deploy, a page going live) as notices.

## v1.6.0 (2026-10-03)

- **Idle agents.** Agents spawned without a task show grey `○ idle` in the list and chip until a request or progress report starts work.
- **Closed descendants in this window.** Closed agents follow their recorded ancestry through closed parents to a live ancestor, keeping the whole closed chain discoverable in its window.
- **Parent progress notices.** A sub agent sending its parent a progress notice stays working at turn end. A new request clears the wait, so unanswered work still shows as needs you.
- **Close agent subtrees.** Ancestors can dismiss any descendant and its whole subtree, deepest first, keeping each session available to resume. `--keep-children` leaves direct children unowned; `--done` skips subtrees with unfinished work.

## v1.5.0 (2026-10-03)

- **Window-scoped agent list.** `prefix + a` opens on this window and its descendants. `ctrl-t` switches to all windows; `ctrl-a` still switches between sub agents and every named pane. Returning from a hidden agent keeps the view and scope, and closed agents follow their recorded parent.
- **Pinned attention.** Sub agents needing permission or user input appear first from every window, longest wait first, with their owning window and project (the first visible ancestor for hidden agents). The chip stays global.
- **Tests:** `tests/list-scope.sh` covers membership, pinned order, closed records, empty windows and picker navigation.

## v1.4.0 (2026-10-03)

- **Visible sub agents.** `tmux-spawn --split <name-or-pane-id> [--right | --below] [--size N%]` opens a detached split, including with `--for`. Hidden windows remain the default. Only the new pane keeps its transcript on exit; reopening a closed split still uses a hidden window.
- **Tests:** `tests/spawn-split.sh` covers layout, ownership, environment, shared window settings, listing, messages, dismissal and hidden resume.

## v1.3.2 (2026-10-03)

- **Docs:** the agent chain's middle role is called "secondary" (was "coordinator") in the guide, skills and tests.

## v1.3.1 (2026-10-03)

- **Fix:** a sub agent that reports progress after replying to its parent stays done. The report set it back to working, so the turn end marked it needs you.

## v1.3.0 (2026-10-03)

- **`tmux-spawn --for <owner>`.** Spawn a sub agent for an agent you're connected to: it belongs to the owner, is connected only to it, starts without a task, and gets its first task from the owner, whom you brief. Depth counts from you, so main can spawn a worker for its coordinator that can still start sub agents. Tests: `tests/spawn-for.sh`.
- **Product decisions** are recorded one per file in `docs/decisions/`.
- **Fix:** a name that no longer exists (a closed agent's) is now an error. tmux's loose target matching sent a message for one to the agent in a window with a similar name. Only `%12`, `2`, `2.1`, `work:2` and `work:2.1` are taken as tmux targets.
- The skills tell agents to use the names `tmux-peers` shows now, not remembered ones.
- **Tests:** `tests/names.sh`.

## v1.2.1 (2026-10-03)

- **Fix:** a notice to a Claude sub agent waiting on background work (`--waiting`) no longer clears that and flags it as needs you.
- **Tests:** `tests/needs-you.sh` checks normal workflows don't flag sub agents as needs you, and real cases do.
- **Fix:** agents are told to inform sub agents with `tmux-ask --notice`, not a request. A request saying "no reply needed" put finished sub agents back to working, and they then showed as needs you.

## v1.2.0 (2026-10-03)

- **Connect across windows.** The `prefix + A` picker switches to every window with `ctrl-a` (remembered), shows each pane's project and what it's doing, and previews it. Agents can connect to another window's agent with `codex@<project>` or `claude@<window>`, or find it with `tmux-connect --list`. The agent on the other side gets a notice (`tmux-ask --notice`) saying who connected.

## v1.1.0 (2026-10-02)

- **Reopen closed sub agents.** Each sub agent's session is recorded, so a closed one can come back with its whole conversation for 7 days: from a `closed` section at the bottom of the agent list (`enter`), or by asking its parent (`tmux-spawn --resume NAME`).
- **Agent list:** each agent takes two lines, with what it is doing underneath, grouped into a section per project.
- **tmux-ask:** a pane left in copy mode with no keys for 5 minutes is taken out of it so queued messages go through (`TMUX_ASK_COPY_IDLE_SECS`). Queued messages are kept per tmux server, and the delivery loop now gets the `TMUX_ASK_*` settings.
- **Extra Codex accounts.** When `TMUX_AGENTS_CODEX_HOMES` is unset, `tmux-spawn` reads it from tmux's global environment so agents started earlier can spawn on extra accounts.

## v1.0.0 (2026-10-01)

First release, extracted from a dotfiles repo with its full history.

- **Connect panes.** `tmux-connect` names panes and links them; `prefix + A` connects from a picker. Agents can connect themselves ("connect codex and have it do xyz") with `tmux-connect --from`, which finds the other agent in the same window and names unnamed panes.
- **Messages.** `tmux-ask` pastes fenced requests and replies into a connected pane. Typing or scrolling in the receiver queues the message until you're done. Long messages are saved to a file.
- **Sub agents.** `tmux-spawn` starts Claude or Codex sub agents in hidden per-project sessions, in auto mode, connected to their parent, with a depth limit.
- **Agent list.** `prefix + a` opens `tmux-agents`: status, parent, project, current activity and a live preview. Open hidden agents in a popup, jump, dismiss, or clear finished ones.
- **Status chip.** An animated line above the status bar shows sub agents, with permission waits (red) and "needs you" (amber) taking focus.
- **Needs you detection** that knows when an agent is waiting on sub agents, sent requests, reported background work, or Claude background Bash commands.
- **Codex support.** Identity pinning wrappers for fish, bash and zsh, sandbox rules, and extra Codex accounts with `TMUX_AGENTS_CODEX_HOMES`.
- **Skills** for Claude and Codex, `install.sh`, and a setup skill so an agent can install tmux-agents and give you a quick start.
