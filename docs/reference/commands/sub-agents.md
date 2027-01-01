# Sub agents and naming

## Sub agents

For the human workflow, see [work with sub agents](../../guides/sub-agents.md); agent coordination follows the [spawn skill](../../../skills/tmux-agents/SKILL.md#sub-agents).

### Start a helper

Explicit agent arguments follow tmux-agents’ injected flags and work with `--split`, `--member` and `--for`; saved arguments are restored on resume.

Without `--role` or an explicit agent, helpers inherit the named caller's recorded agent kind and Codex profile, ahead of the calling process's environment. Without a recorded kind, the pinned agent or configured `CODEX_HOME` supplies the default. Plain `codex` uses its default home. Use a bare agent selector only for a user-requested agent override; `--role R WORD` accepts only `claude`, `codex` or configured profiles; other executables use a leading AGENT selector. For other executables, a supplied spawn task is not sent: use the printed full name and resend the actual brief with `tmux-ask` once the agent is at its prompt. See [manual task delivery](../../guides/agents.md#sending-the-first-task). They open hidden, one window each in a project session such as `agents-api`. Use the full name printed by spawn; [naming rules](../../guides/sub-agents.md#renaming-agents) apply.

`tmux-spawn --role ROLE` selects a role's configured agent, model arguments and name; `--mission ID` puts the mission before the default role name: `<kind>-<project>-m<N>-<role-name>` (for example `codex-tmux-agents-m23-worker` or `claude-tmux-agents-m22-runner`). Without a role name, it uses `<kind>-<project>-m<N>`. Collision suffixes `-2`, `-3`, ... come at the very end of the name. Live agents are not renamed. Explicit `--name` and `--exact` retain precedence. Without `--mission`, naming stays unchanged. A positional agent wins over the role agent and warns when role args are dropped. `-- ARGS` replaces role args; bare `--` clears them. Roles apply only to new helpers, not main or resumed agents. Inspect them with `tmux-agents status` or `tmux-agents chain-config --args --sources`. The new pane records its canonical role in `@role`.

`--` now always separates agent arguments; it no longer introduces task text. Put positional task text before `--`, or use stdin. A lone multi-word value after `--` produces a warning when it looks like the former task form; arbitrary positional arguments cannot be identified reliably.

| Spawn option | Effect |
| --- | --- |
| `--mission ID` | Validate the mission, append its ID to the default role name (or the kind/project prefix without a role) and log `spawned NAME (role)`. Set `@mission` and save the tag for resume, for every role; preserve the existing owner. |
| `--open` | Open the new agent for the user after spawn. |
| `--plain` | Silence the warning about inheriting an agent instead of selecting a role. |
| `--split PEER` | Place the helper visibly beside a named pane, using the caller's directory. |
| `--right` / `--below` | Choose direction with `--split`; right is the default. |
| `--size N%` | Choose its share with `--split`; default 50%. |

### States and worked time

See the [state table](../../guides/sub-agents.md#states-and-worked-time).

Done agents show their last report as `done · <text>` in list activity and the status chip. With no report, the list keeps `no report yet` and the chip shows `done`. The list truncates the combined text to its activity column; tmux clips the chip to available status-line space. Stored activity and preview text stay unchanged.

Manual clearing with Claude `/clear` or Codex `/new` is supported. Tracking and `tmux-spawn --resume` follow the newest conversation when its hooks report it. Only a verified Codex thread switch treats its first turn end as current, drops an absent prior delivery token, and leaves any cross-conversation reply obligation unchanged without sending a stop reminder; later notifications retain the normal stale-delivery guard. Existing pane names, members and connections stay in place.

Helpers report progress with `tmux-agent-report "running tests"`. This starts work from idle or done. Every ended turn returns to idle or done, including a turn waiting for CI, a background command or another agent. A notice-only turn runs as working from idle or done, but preserves existing needs-you attention. Codex has no turn-start hook: directly typed work may show idle until a report or turn-end notification. Codex runtime approval prompts have no permission hook. Spawned Codex helpers and profiles detect the startup `Folder access` / `Trust this folder?` screen, show `⚠ permission` and notify their parent once that the task has not started. Open the pane and make the trust choice yourself; tmux-agents never confirms it. The permission marker clears when the dialog closes.

A non-working parent shows `waiting on <names>` for its nearest working descendants, including members. The walk passes through idle, done and needs-you agents and stops at each working one. Working parents keep their own report. Counts use each agent's own state. Unrelated and cross-project requests do not appear in this suffix. If a member has stopped, inspect its last report or pane and pick up any finished result.

`4m · worked 1h5m` means current-state age and total active working time. Permission, needs-you and message waits pause the same turn; idle/done complete it. Pauses and waits after turn end do not count; `turns` counts actual turns. Reopening retains saved work; abrupt removal can lose the uncheckpointed interval. See [accounting](../../design/state-and-protocol.md#working-time-accounting) and [preview details](../../design/sub-agents.md#browsing-tmux-agents).

### Close and reopen

Parents dismiss finished helpers with `tmux-dismiss --from ME PEER`; users can close any agent. Dismissal closes descendants first, retaining records. After a parent exits or is replaced through the launcher, a relaunched agent with the same exact name can also dismiss its detached helpers and their descendants. This does not re-adopt them or grant other ownership permissions; peer connections alone do not qualify. `--keep-children` leaves direct children unowned. `--done` skips members and any subtree containing members or unfinished work. A done helper may still be waiting for its own background command, so inspect its result before cleanup. Parents see closures in `tmux-peers`, without interruption.

Closed conversations remain listed for [7 days by default](../configuration/README.md). `enter` reopens, `ctrl-o` reopens and jumps, `ctrl-x` forgets. Reopening always uses a hidden window, preserving membership and reconnecting to the original parent if still live; otherwise the [resume rules](../../design/sub-agents.md#closing-and-telling-the-parent) apply.

`tmux-spawn --resume PEER` requires a unique closed match. For duplicate names, use `--list-closed`, then `--resume-id ID`. Resume keeps the recorded agent/profile; records without a kind fall back to the live parent. An explicit agent before the options overrides this choice and is retained for later resumes. Labels may acquire a suffix if taken. Codex must finish a turn before its conversation can be reopened. Saved messages follow the original identity, never another agent reusing its label. Legacy records migrate automatically; see [recovery instructions](../../design/state-and-protocol.md#recovery).

To resume a closed child in the current shell pane, run `tmux-spawn --resume-id ID --here` from a returned or verified interactive shell. The pane is reused, and its saved parent and membership are restored. A missing parent stays disconnected. The default `--resume` form still opens a hidden window. Claude and Codex print a resume command when their pane returns to the shell; top-level agents use `tmux-agents start`, while sub agents include `--here` to resume in place.

### Members and ownership

| Role | Lifecycle |
| --- | --- |
| Ordinary helper | Task-specific; parent dismisses when finished. |
| `--member` | Long-lived; hidden members appear in the default list as `member of <owner>`, scoped through their parent chain by `ctrl-t`. Visible members require `ctrl-a`; attention still appears globally. Excluded from ordinary chip counts and done cleanup. Close explicitly. |

Only top-level callers can create members, including for another owner. Existing agents cannot convert to members; restart the chain.

`tmux-spawn --for PEER "brief"` creates a helper owned by that connected peer, linked only to it and initially idle. The owner receives the brief, introduces itself and sends the first task. Add `--member` for a standing member.

Depth always counts from the caller plus one, including `--for`; default maximum is two. Helpers do not inherit membership. A chain's main creates its interface member at depth 1; interface creates ordinary workers at depth 2, with no further helpers. See [Starting agents](lifecycle.md#starting-agents) and the [chain skill](../../../skills/agent-chain/SKILL.md) for layout and handoff.

## Renaming agents

Suggested names use `<kind>-<dir>-<N>`, with `~` for home. A recognised recorded kind supplies `claude` or `codex` despite launch wrappers; configured Codex profiles use `codex`. Unrecognised kinds or removed profiles fall back to the current command, omitting shell prefixes.

`--name auth-review` always adds that kind/directory prefix, even to a name that already has one, so pass only the task part. Spawn suffixes collisions; rename refuses them. Prefixed mode sanitises characters; exact mode validates them. See [character rules](../../design/state-and-protocol.md#naming) and [configuration](../configuration/README.md).

`tmux-rename --from ME PEER main` renames yourself or a descendant; the user can omit `--from` to rename any agent. `--exact` keeps the supplied name verbatim. The agent and peers receive notices. Use the printed full name thereafter; old names have no aliases. IDs, ownership, queued messages and history survive. Only live labels must be unique. `tmux-connect --as NEW` also renames, keeping its verbatim-name behaviour.
