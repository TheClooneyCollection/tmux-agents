# Share a Codex daemon across tmux agents

Agents sharing a Codex home should be able to use one command daemon even when they work in the same directory. Its inherited environment may belong to another agent.

Keep the server and trusted pane available from the first command. Use the pane's stable agent ID for recorded kind, launch depth and chain preferences. Preserve per-call account remapping. A pinned caller cannot borrow another agent's depth with `--from`. An unregistered shell can still supply its depth through the environment.

Separate daemons per agent would duplicate account setup. A directory marker collides across agents, and turn completion arrives too late to identify the first command. See [environment](../design/environment.md#codex-runs-commands-in-a-shared-daemon) for the remaining policy settings.

## Verify the selected pane

Codex pins `TMUX_AGENTS_ID` in its command policy. Claude exports it in its process. The sh and fish wrappers allocate an ID if needed. Helpers compare the ID with the live pane’s `@agent_id` on the selected socket. A missing or mismatched ID requires an explicit sender. Old clients must pass `--from ME` or restart. Neither the old boolean nor `CLAUDECODE` grants trust.

This catches accidental marker leaks and pane reuse. IDs are public. A complete matching environment copied from another live agent or deliberate same-user substitution can still pass. The [live comparison](../design/m143-codex-launch-environment.md) did not demonstrate shared execution, so thread binding remains deferred.
