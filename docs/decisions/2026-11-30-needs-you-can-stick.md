# Needs-you stuck in a pane launched without hooks

## Cause

On 2026-11-30, `tmux-agents-main` was running bare `claude --resume <id>` through `tmux-main-sequence` and fish. It had been marked tracked manually, but had none of the per-process hooks supplied by `tmux-agents start`. Its user answer therefore never reached the `UserPromptSubmit` hook that clears explicit needs-you in `turn_begin`.

The queued-prompt hypothesis and proposed `@needs_settled` state-machine fix were ruled out for this incident. With launch hooks, a local prompt already clears explicit needs-you correctly; tool events preserve it deliberately.

## Decision

Relaunch the conversation with `tmux-agents start main -- --resume <id>` (using the configured main agent; this example uses Claude).

Warn in `tmux-agents status` for the caller and on `tmux-agent-report --needs-you` when a tracked pane lacks launch provenance. The report warning goes to stderr and still sets needs-you. For a pane with a role, suggest `tmux-agents start ROLE`; otherwise retain the explicit agent/name form.

The shared Claude/Codex command builder sets `@launch_hooks=1` when it supplies hooks or notify configuration, covering start and spawn. Pane cleanup removes it before shell reuse. Checking this option is cheap and avoids process scans, especially in list and board hot paths, which do not run this check. The marker verifies launcher configuration, not hook execution: older launches and manually configured hooks can warn too. Relaunching establishes provenance; manually marking a pane tracked does not.

## Missing role after relaunch

`start ROLE` resolves the configured agent and arguments, assigns the canonical role and defaults to the exact name `<project>-<role>` (current directory basename). `--name` overrides that name. Explicit arguments after `--` replace configured role arguments; a bare `--` clears them. `start AGENT --role ROLE` also assigns a validated role while keeping the chosen agent. Exit resume hints retain the role.

Both status (caller only) and explicit needs-you warn on stderr when a tracked pane has no role, suggesting `tmux-agents role ROLE --from NAME`. Hook and role warnings are independent and do not change tracking or needs-you behavior.

Keep board owner fallback based on explicit role metadata. Do not infer main from a name: labels are user-controlled, and a main-like label can belong to another role. Relaunch with the role, or claim it explicitly. List and board hot paths gain no checks.
