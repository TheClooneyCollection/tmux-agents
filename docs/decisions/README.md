# Product decisions

Decisions the user made about how tmux-agents behaves, one per file, so later changes don't undo them by accident. Technical details live in [DESIGN.md](../../DESIGN.md) and [docs/design](../design/).

Each file: the context, the decision, why, and what was rejected. Name new ones `YYYY-MM-DD-short-title.md` and add them below, newest first.

| Date | Decision |
| --- | --- |
| 2026-12-30 | [Remove the Bash, Python, Perl and awk implementations](2026-12-30-remove-old-implementations.md) |
| 2026-12-30 | [Use Rust by default](2026-12-30-rust-default.md) |
| 2026-12-29 | [Claim gates by task ID](2026-12-29-gate-claims.md) |
| 2026-12-29 | [Port tmux-agents to Rust](2026-12-29-rust-port.md) |
| 2026-12-27 | [Start after a direct Codex wrapper](2026-12-27-wrapper-takeover.md) |
| 2026-12-26 | [MCP server: board, mission, status and notes tools](2026-12-26-mcp-server-tools.md) |
| 2026-12-26 | [Share a Codex daemon across tmux agents](2026-12-26-shared-codex.md) |
| 2026-12-26 | [Show agents without missions in every web layout](2026-12-26-web-board-agents.md) |
| 2026-12-24 | [Start the terminal board with active work in this project](2026-12-24-board-default.md) |
| 2026-12-21 | [Agents beyond tmux](2026-12-21-agents-beyond-tmux.md) |
| 2026-12-20 | [Chain quality gates come from the project](2026-12-20-chain-gates-from-project.md) |
| 2026-12-09 | [Public landing page](2026-12-09-landing-page.md) |
| 2026-12-05 | [Start a chain in the current shell pane](2026-12-05-chain-current-pane.md) |
| 2026-12-04 | [Explicit window and pane markers on mission boards](2026-12-04-board-hidden-markers.md) |
| 2026-12-04 | [Named chain configuration profiles](2026-12-04-named-chain-profiles.md) |
| 2026-12-03 | [Tolerate unstarted macOS suite cancellations](2026-12-03-ci-unqueued-macos.md) |
| 2026-12-03 | [Auto-log mission reports](2026-12-03-auto-log-reports.md) |
| 2026-12-03 | [Skip heavy CI for documentation-only changes](2026-12-03-ci-docs-gate.md) |
| 2026-12-03 | [Warn when a mission spawn exceeds its helper limit](2026-12-03-spawn-helper-limit-warning.md) |
| 2026-12-03 | [Explicit mission dispatch base](2026-12-03-mission-explicit-base.md) |
| 2026-12-03 | [Sub-mission IDs and worker integration](2026-12-03-sub-mission-ids-and-integration.md) |
| 2026-12-03 | [Split the guide into topic guides and reference pages](2026-12-03-split-the-guide.md) |
| 2026-12-03 | [Streamline the setup skill](2026-12-03-setup-skill-streamline.md) |
| 2026-12-03 | [Agent roles at setup and contributing back](2026-12-03-agent-roles-and-contributing.md) |
| 2026-12-03 | [Plan-ready handoff](2026-12-03-plan-ready-handoff.md) |
| 2026-12-03 | [Batch landing](2026-12-03-batch-landing.md) |
| 2026-12-03 | [Mission tags on plain messages](2026-12-03-ask-mission-tag.md) |
| 2026-12-03 | [Project base branch](2026-12-03-project-base-branch.md) |
| 2026-12-03 | [Keep external mission document paths readable](2026-12-03-mission-external-doc-paths.md) |
| 2026-12-03 | [Stable main and development on dev](2026-12-03-stable-main-dev.md) |
| 2026-12-03 | [Multi-line mission dispatch text](2026-12-03-mission-send-text.md) |
| 2026-12-03 | [Show interface helper capacity on the board](2026-12-03-board-helper-count.md) |
| 2026-12-02 | [Continue work in sub-missions after five helpers](2026-12-02-sub-missions.md) |
| 2026-12-01 | [Compare main-sequence config with the live group](2026-12-01-main-sequence-diff.md) |
| 2026-12-01 | [Web board project picker and URL state](2026-12-01-board-project-picker.md) |
| 2026-12-01 | [Read caller input before queue locks](2026-12-01-input-before-queue-locks.md) |
| 2026-12-01 | [Resolve mission paths from the caller](2026-12-01-mission-paths.md) |
| 2026-12-01 | [Empty attention lanes and missing agent roles](2026-12-01-board-attention-and-role-fallback.md) |
| 2026-12-01 | [Polish the three web board views](2026-12-01-web-board-polish.md) |
| 2026-12-01 | [Three web board views and mission dossiers](2026-12-01-web-board-views.md) |
| 2026-12-01 | [Mission dossier data](2026-12-01-board-dossier-data.md) |
| 2026-11-30 | [Send corrections to working agents as requests](2026-11-30-corrections-as-requests.md) |
| 2026-11-30 | [Name Claude conversations and Remote Control sessions after the pane](2026-11-30-claude-role-name.md) |
| 2026-11-30 | [Restore the live main sequence after power loss](2026-11-30-main-sequence-restore.md) |
| 2026-11-30 | [Refuse conflicting spawn briefs](2026-11-30-spawn-brief-conflict.md) |
| 2026-11-30 | [Dismiss helpers after their parent relaunches](2026-11-30-dismiss-orphans.md) |
| 2026-11-30 | [Preserve done parents with active descendants](2026-11-30-board-done-parent.md) |
| 2026-11-30 | [Needs-you stuck in a pane launched without hooks](2026-11-30-needs-you-can-stick.md) |
| 2026-11-30 | [Board view keys return to the previous view](2026-11-30-board-view-toggle.md) |
| 2026-11-30 | [Interface preambles for spawned agents](2026-11-30-role-preamble.md) |
| 2026-11-29 | [Four CI suite shards](2026-11-29-ci-suite-shards.md) |
| 2026-11-29 | [Keep user waits visible](2026-11-29-waiting-user-visible.md) |
| 2026-11-29 | [Logging a decision resumes a blocked mission](2026-11-29-decision-clears-needs.md) |
| 2026-11-29 | [Attach mission agents by tag](2026-11-29-mission-agent-tags.md) |
| 2026-11-29 | [Fold completed board agents](2026-11-29-board-fold-done.md) |
| 2026-11-29 | [Completed missions do not own live trees](2026-11-29-done-mission-trees.md) |
| 2026-11-29 | [Mission-scoped agent names](2026-11-29-mission-agent-names.md) |
| 2026-11-29 | [Separate project boards](2026-11-29-board-project-separators.md) |
| 2026-11-29 | [Board views, mission history and a web board](2026-11-29-board-views-and-web.md) |
| 2026-11-20 | [Recover agent identity when claiming a role](2026-11-20-role-kind.md) |
| 2026-11-19 | [Claim an existing agent's chain role](2026-11-19-role-claim.md) |
| 2026-11-19 | [Toggle completed missions while watching](2026-11-19-board-watch-keys.md) |
| 2026-11-19 | [Mission outcomes and pinned main](2026-11-19-board-outcomes-and-pinned-main.md) |
| 2026-11-17 | [v3 direction: pluggable backends under a new name](2026-11-17-v3-backend-direction.md) |
| 2026-11-17 | [Polish the mission board](2026-11-17-board-visual-polish.md) |
| 2026-11-17 | [Isolate trial installations](2026-11-17-install-isolation.md) |
| 2026-11-17 | [Print the full mission board on every refresh](2026-11-17-board-full-refresh.md) |
| 2026-11-17 | [Streamlined commands and visible role choices](2026-11-17-streamlined-commands.md) |
| 2026-11-17 | [Mission board in a pane](2026-11-17-mission-board.md) |
| 2026-11-17 | [Open a named agent for the user](2026-11-17-agent-open.md) |
| 2026-11-16 | [Rejoin roles and select handoffs after a clear (superseded: wrap-up owns resume)](2026-11-16-clear-rejoin-handoff.md) |
| 2026-11-16 | [Quiet agent notes and idle digests](2026-11-16-quiet-notes.md) |
| 2026-11-15 | [Track manual clears and owned work](2026-11-15-manual-clear-tracking.md) |
| 2026-11-15 | [Show Claude and Codex startup folder trust as permission](2026-11-15-codex-startup-trust.md) |
| 2026-11-15 | [Clear and re-brief an existing chain (superseded: manual clear and re-brief)](2026-11-15-chain-reset.md) |
| 2026-11-15 | [Commands in configured project windows](2026-11-15-project-window-commands.md) |
| 2026-11-15 | [Optional fleet missions for agent chains](2026-11-15-fleet-missions.md) |
| 2026-11-14 | [Retire the request ledger for turn state](2026-11-14-retire-request-ledger.md) |
| 2026-11-14 | [Spawn arguments on resume](2026-11-14-spawn-resume-arguments.md) |
| 2026-11-14 | [Resume only the chain main](2026-11-14-chain-main-resume.md) |
| 2026-11-14 | [Spawn profile inheritance](2026-11-14-spawn-profile-inheritance.md) |
| 2026-11-13 | [Retained messages and tmux-read](2026-11-13-message-pointers.md) |
| 2026-10-30 | [Resumed Codex thread identity](2026-10-30-resumed-codex-thread.md) |
| 2026-10-30 | [Done keeps the last report visible](2026-10-30-done-last-report.md) |
| 2026-10-26 | [Explicit user attention](2026-10-26-explicit-needs-you.md) |
| 2026-10-26 | [Visible sub agents return to a shell](2026-10-26-sub-agent-exit-shell.md) |
| 2026-10-24 | [Request completion and overdue replies](2026-10-24-request-completion-and-overdue.md) |
| 2026-10-16 | [Commands in shell popups](2026-10-16-command-shell-panes.md) |
| 2026-10-16 | [Targeting and naming chain windows](2026-10-16-chain-window-target.md) |
| 2026-10-16 | [Shell panes in project popups](2026-10-16-shell-panes.md) |
| 2026-10-13 | [Limited support for other agents](2026-10-13-other-agents.md) |
| 2026-10-13 | [Configurable chain roles](2026-10-13-configurable-chain-roles.md) |
| 2026-10-07 | [Top-level agents go idle at turn end](2026-10-07-top-level-turn-end-idle.md) |
| 2026-10-06 | [Starting agents through tmux-agents](2026-10-06-launcher.md) |
| 2026-10-05 | [fzf is required for the agent list](2026-10-05-fzf-required.md) |
| 2026-10-05 | [Agent list layout and worked time](2026-10-05-list-layout-and-worked-time.md) |
| 2026-10-05 | [Members: long-lived spawned agents](2026-10-05-members.md) |
| 2026-10-04 | [Skills install with the skills CLI; no Claude Code plugin yet](2026-10-04-skills-cli-install.md) |
| 2026-10-04 | [Agents have hidden ids; names are labels](2026-10-04-agents-have-ids.md) |
| 2026-10-04 | [User settings are tmux options](2026-10-04-settings-are-tmux-options.md) |
| 2026-10-04 | [Given names follow the naming format, with an opt-out](2026-10-04-names-follow-the-format.md) |
| 2026-10-04 | [Renaming an agent](2026-10-04-rename-an-agent.md) |
| 2026-10-04 | [The agent list is built from one snapshot, within a process budget](2026-10-04-list-build-budget.md) |
| 2026-10-04 | [tmux-ask never drops a message](2026-10-04-never-drop-a-message.md) |
| 2026-10-04 | [A message whose receiver is gone goes back to its sender](2026-10-04-bounce-when-the-receiver-is-gone.md) |
| 2026-10-04 | [Messages for a closed sub agent are delivered when it's reopened](2026-10-04-deliver-on-reopen.md) |
| 2026-10-04 | [Queued and undelivered messages can be listed and retried](2026-10-04-pending-and-retry.md) |
| 2026-10-03 | [A sub agent with no task yet shows as idle](2026-10-03-idle-state.md) |
| 2026-10-03 | [An agent can close any of its descendants](2026-10-03-dismiss-descendants.md) |
| 2026-10-03 | [Closing an agent closes its sub agents too](2026-10-03-dismiss-closes-subtree.md) |
| 2026-10-03 | [--keep-children leaves the children unowned](2026-10-03-keep-children-unowned.md) |
| 2026-10-03 | [The agent list shows this window's sub agents](2026-10-03-list-shows-this-window.md) |
| 2026-10-03 | [Agents that need the user are pinned at the top of the list](2026-10-03-needs-you-pinned.md) |
| 2026-10-03 | [The status-bar chip stays global](2026-10-03-chip-stays-global.md) |
| 2026-10-03 | [Sub agents can open in a visible split](2026-10-03-spawn-into-a-split.md) |
| 2026-10-03 | [A reopened sub agent comes back in a hidden window](2026-10-03-resume-reopens-hidden.md) |
| 2026-10-03 | [An agent can spawn a sub agent for another agent](2026-10-03-spawn-for-another-agent.md) |
| 2026-10-03 | [A sub agent spawned for another agent isn't connected to the caller](2026-10-03-not-connected-to-the-caller.md) |
| 2026-10-03 | [Its depth counts from the agent that spawned it](2026-10-03-depth-counts-from-the-caller.md) |
| 2026-10-03 | [Its first message comes from its owner](2026-10-03-first-message-from-the-owner.md) |
| 2026-10-03 | [`tmux-ask --any` is unchanged by it](2026-10-03-any-unchanged.md) |
| 2026-10-03 | [The spawn depth limit stays at 2](2026-10-03-depth-limit-stays-2.md) |
