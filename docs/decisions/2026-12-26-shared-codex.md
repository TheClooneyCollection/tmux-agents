# Share a Codex daemon across tmux agents

Agents sharing a Codex home should be able to use one command daemon even when they work in the same directory. Its inherited environment may belong to another agent.

Keep the server and trusted pane available from the first command. Use the pane's stable agent ID for recorded kind, launch depth and chain preferences. Preserve per-call account remapping. A pinned caller cannot borrow another agent's depth with `--from`. An unregistered shell can still supply its depth through the environment.

Separate daemons per agent would duplicate account setup. A directory marker collides across agents, and turn completion arrives too late to identify the first command. See [environment](../design/environment.md#codex-runs-commands-in-a-shared-daemon) for the remaining policy settings.
