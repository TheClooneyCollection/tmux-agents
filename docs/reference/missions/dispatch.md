# Mission dispatch

## Mission send

`tmux-agents mission send ID [TEXT|-] [--from ME] [--from-parent] [--base BRANCH] [--landing]` is main's new-task dispatch entry point. Corrections and scope changes for in-flight work go directly to the live owner through `tmux-ask`. It prints `spawned NAME` when starting or replacing an interface, `N/LIMIT helpers; sent to NAME` for a request to a live interface, or `sub-mission NAME` with the new ID when the limit is reached. A closed interface below the limit gets a takeover brief with the last ten log entries. `show ID` includes `helpers N/LIMIT`; the count uses automatic `spawned NAME (ROLE)` spawn entries (including legacy progress entries) except `interface`. Set `@tmux_agents_interface_limit` to a positive integer (default 5; unreadable or invalid values fall back to 5).

Direct `tmux-spawn --mission ID` still succeeds above the helper limit. After its spawn log entry, a non-interface helper taking the count above the limit prints a warning with `N/LIMIT`, appends a progress log and quietly notes main (the spawner’s parent, falling back to `<project>-main`). Ask main to send follow-ups through `mission send` so a sub-mission takes over. At or below the limit, and for interface spawns, no warning is emitted. This also applies to child IDs such as `M85-1`.

`--landing` sends a landing turn to the current interface regardless of the helper count, without creating a sub-mission. A `ready-to-push` mission selects this behavior automatically.

Send accepts one quoted multi-line TEXT argument, or reads stdin when TEXT is omitted or `-`. Claude can use a quoted heredoc; Codex uses one quoted multi-line argument:

```sh
tmux-agents mission send M5 <<'BRIEF'
Implement the approved plan.
Keep $HOME and other shell syntax literal.
BRIEF
```

Empty bodies and terminal stdin without TEXT fail. Stdin must close within two seconds. The full body, including tabs and trailing newlines, reaches the live or newly spawned interface unchanged. Only the stored continuation goal flattens tab/LF/CR to spaces; mission records and logs remain single-line fields. `add`, `set`, `done` and `log` still reject those characters.

At the limit, send creates a real `M<root>-<n>` mission ID, such as `M21-1`, then `M21-2`. Its title comes from the new task, not the parent title; its goal begins `Continues M21.` followed by the flattened task. The original is M21, without `-0`. If the root already has legacy children titled `M21-1: ...`, new child IDs continue numbering past those children. Main sends subsequent tasks to the new ID printed by `mission send`; sending to the full root again opens another sub-mission, without forwarding to the newest non-full child or creating warn-only over-limit records. It copies the root mission's documents and includes the parent documents in the brief. It records `parent`, `base-branch` (the [project base branch](../configuration/projects.md#project-base-branch), default `main`), and `base-commit` (the parent branch tip with `--from-parent`); it does not create a branch or worktree. The new interface creates its own branch at that starting point. With `--from-parent`, land the parent first; later branches rebase and resolve conflicts before landing. Independent missions follow the [batch landing flow](notifications.md#status-notifications). The old interface finishes its assigned work normally, without a handoff or idle wait.

`--base BRANCH` overrides the project base for this dispatch and is rejected by other mission commands. The name must pass `git check-ref-format`; the branch need not exist yet. It controls independent starts and rebase/landing instructions, and a new sub-mission records it as `base-branch`. With `--from-parent`, `base-commit` still pins the parent tip: the brief names the explicit landing target as Selected base and the parent branch/commit as Selected start. Below the helper limit, `--from-parent` is ignored (existing behavior). Without `--base`, existing project-default and parent-start behavior is unchanged. The override is per send; repeat it for later dispatches that need it.

Unknown or done missions and failed deliveries return nonzero. Spawn failures leave the affected mission marked `needs-decision` with an actionable log; inspect any partially created interface before retrying. A failed sub-mission spawn leaves the child marked `needs-decision`; retry with `mission send <child ID> [TEXT|-]`, which respawns its interface below the limit. Concurrent sends to the same mission are refused while one is in progress. Existing `tmux-ask` behavior is unchanged.
