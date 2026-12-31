# Environment

Part of the [design notes](../../DESIGN.md).

## macOS bash 3.2

Bash remains in `install.sh`, the shell wrappers in `integrations/`, `tests/` and `ci/`; the `bin/` stubs are POSIX `sh`. `#!/usr/bin/env bash` resolves to `/bin/bash` 3.2 on macOS. Avoid:

- associative arrays, `mapfile`, `${var,,}`
- fractional `read -t` (integer timeouts only)

More bash traps are in [pitfalls](pitfalls-and-testing.md#pitfalls-found-while-building).

## Codex sandbox

Codex's seatbelt sandbox denies the tmux socket (`error connecting to /private/tmp/tmux-501/... (Operation not permitted)`). This was confirmed with `codex sandbox`; `--allow-unix-socket` fixes it.

The shipped fix is `integrations/codex/tmux-agents.rules`, which `install.sh` copies into each Codex home's `rules/`. It allows the commands agents use with `prefix_rule(..., decision="allow")`. `codex execpolicy check` confirms the decision, including absolute paths via `--resolve-host-executables`.

In practice the allowed commands run without a prompt. The skill keeps a fallback (ask for escalated permissions) and asks agents to run `tmux-*` commands on their own: prefix rules only match a command's start, so a chained command such as `echo ...; tmux-peers` runs sandboxed, and tmux reports the blocked socket as "no tmux server running". `require_tmux` now says what happened when `$TMUX` is set.

Rules files must be copies, not symlinks: Codex silently ignores symlinked `.rules` files ([openai/codex#32658](https://github.com/openai/codex/issues/32658), open), because `collect_policy_files()` keeps only `is_file()` entries. A symlinked rules file in a second Codex account was skipped, so that account prompted for `tmux-peers`; its log showed the `CommandExecutionRequestApproval`.

Prefix allow rules may still prompt for sandbox escapes ([openai/codex#15298](https://github.com/openai/codex/issues/15298), reported on Windows). If Codex still asks, approving with "don't ask again" writes a rule to that account's `default.rules`, which works.

## Codex runs commands in a shared daemon

Codex sessions sharing a home can run commands through the same app-server. In past incidents a child acted as its parent, an independent agent messaged a peer under another name, and a stale depth defeated the spawn limit. A daemon started outside tmux may have no pane at all. Treat its inherited environment as unrelated to the calling session.

Managed launches use four per-session [shell policy settings](https://developers.openai.com/codex/config-reference). Isolation on a shared daemon depends on per-thread policy delivery. The [live tests](m143-codex-launch-environment.md) did not establish that the clients shared a daemon.

| Setting | Reason |
| --- | --- |
| `TMUX` | Select the socket before looking up a pane. Pane numbers can repeat on different servers. |
| `TMUX_PANE` | Identify the live caller for tmux itself and for commands that accept an implicit sender. |
| `TMUX_AGENTS_ID` | Match the live pane’s `@agent_id` on that socket before inferring a sender. |
| `TMUX_AGENTS_CODEX_HOMES` | Keep account selection local to the launch while allowing a caller to override the map for one invocation. An unconditional record lookup would discard that override. |

The launcher removes the agent ID, depth and kind from the Codex process environment before starting the TUI. A daemon started there cannot pass those values to an unwrapped client. A pinned Codex with a valid ID and no saved role snapshot clears inherited role keys. Launching Claude clears any old Codex snapshot on the reused record.

The registry and mailbox can route a known sender. They cannot establish which session sent the first command. The pane's `@agent_id` selects its session record. Spawn reads recorded depth and kind. The launcher stores role overrides in `codex_preferences` on that record. Spawn and role lookup restore only fixed role keys, preserving missing versus empty arguments. In a managed Codex command this replaces inherited role variables, including inline assignments. Use explicit role flags to override a selection. Named profiles still select future launches through the chain root.

The [Codex MCP setup](../guides/mcp.md#codex) uses a separate child environment. When the active Codex home's `config.toml` contains the literal `[mcp_servers.tmux-agents]` heading, the launcher and direct shell wrappers supply `TMUX`, `TMUX_PANE` and `TMUX_AGENTS_ID` through `-c mcp_servers.tmux-agents.env.KEY=VALUE`. This keeps the ID out of the TUI environment while giving the server the same binding as shell commands. Without that heading the launcher skips the overrides to avoid creating an incomplete server entry.

**Why a bootstrap is still needed.** Local Codex CLI 0.179.0 exposes a thread identifier matching rollout metadata. New launches learn that ID from turn-end notify, after the first commands. The CLI help marks `-c` deprecated but still accepts dotted TOML overrides. Process ancestry leads to the shared daemon, and several agents can use the same working directory. A bare agent ID lacks the socket and cannot direct raw tmux commands. Explicit `--from` supports older clients but supplies a label alone. It cannot prove which pane issued a command. See the [sharing decision](../decisions/2026-12-26-shared-codex.md).

The sh and fish wrappers call `tmux-agents --codex-pins` to reuse or allocate a pane ID, even before naming. They also pin kind for standalone callers without a recorded profile. If pinning fails, for example in a persistent shell pane, the wrappers warn and start Codex unpinned. Use `--from ME` in that session.

Claude exports its own `TMUX_AGENTS_ID` after clearing inherited markers. A missing or mismatched ID, `CLAUDECODE` alone or the legacy `TMUX_AGENTS_PINNED=1` cannot identify an agent. Pass `--from ME` with a known name or relaunch. A plain `tmux-peers` listing warns about an unverified name. Ordinary shell commands can still target their local pane.

**Residual risk.** An unwrapped `command codex` or `codex exec` launched from managed Claude can inherit Claude’s entire `TMUX`, `TMUX_PANE` and `TMUX_AGENTS_ID` binding. If that process starts a shared daemon, another unwrapped client can inherit the same matching values and be mistaken for Claude while the pane is live. The check detects a mismatched ID or a lone legacy marker. It cannot distinguish a complete live binding from the original caller.

## Top-level launch and tracking

`tmux-agents start` runs the agent as a child in the current pane and keeps its own permission defaults. It passes Claude settings hooks or Codex notify per process, with no global settings edits. On exit it saves the session/work record and clears the pane's agent state so the shell can be reused. Records have no parent and are excluded from resumable sub-agent lists. Users can split panes manually before launching another independent agent, or ask an agent to use `tmux-spawn --split` for a connected sub agent.

`@tracked=1` is set before start/spawn launches and by the first turn-start, turn-end or notify report. This also recognizes externally configured hooks. Requests only mark tracked receivers working; untracked panes show `-`, omit worked time and cannot become needs-you from a missing turn end. Messaging remains available. See the [launcher decision](../decisions/2026-10-06-launcher.md).

`start chain` runs main in the current interactive shell pane in the requested directory (default `$PWD`). `--new-window`, a window name or a target creates a separate window; outside tmux the project session is created or reused. The resolved main receives the chain request as its initial prompt through the shared launcher; the skill creates the members without a timed message delivery. All seven roles are resolved and validated before pane or window state changes. The prompt contains a snapshot of role values and sources: CLI choices are explicit, while environment, option and default choices remain subject to applicable instruction-file preferences.

The launcher forwards explicitly supplied role environment overrides and the resolved profile mapping into the new main. The shared builder exports that profile-map snapshot to launched agents so their later helpers and queries use the same accounts. The role snapshot preserves option and default lookup for absent overrides. Resolved role option/default values must not become environment overrides. No role setting uses the legacy tmux global-environment fallback reserved for Codex-home mapping. Internal launch markers are consumed at the launch boundary, not inherited as a helper's chain identity. Cross-window arguments are shell-quoted, and Codex policy values are encoded safely for TOML/JSON.

`chain-config` uses the same resolver without list initialization or identity mutation. The CLI never parses instruction files; the skill passes any applicable role preference as an explicit override. See [the role decision](../decisions/2026-10-13-configurable-chain-roles.md).

Outside tmux, the launcher strips inherited identity markers before opening a new window. The shared builder clears `CLAUDECODE` before starting either client. Claude hooks carry an explicit pane. A spawned plain Codex clears the server's `CODEX_HOME`, while a configured profile selects its own. Returning shells restore the pre-launch environment, including unset and empty values.

Codex main retains identity pins and a stable agent ID for notify even when the initial prompt has no message header. Notify handles turn completion; it does not provide Claude's turn-start hook. Main reports progress at the start of each new user task, and an ended turn shows idle or done even while background work continues. Main keeps agent permission defaults; member auto permissions still follow `sub_auto`.

## Permissions

- **Allowed for agents** (`integrations/claude/settings.json`, `integrations/codex/tmux-agents.rules`): `tmux-ask`, `tmux-peers`, `tmux-peek`, `tmux-spawn`, `tmux-agent-report`, the read-only `tmux-agents chain-config` prefix, and the `--from` forms of `tmux-connect` and `tmux-dismiss`. `tmux-connect --from` is the [agent mode](state-and-protocol.md#agent-mode) used when the user asks an agent to connect; `tmux-dismiss --from` checks the agent spawned what it closes.
- **Left to the user:** interactive `tmux-connect`, `tmux-disconnect`, plain `tmux-dismiss` and `--done`.

## Layout

| Piece | In this repo | Installed to |
| --- | --- | --- |
| Commands | `rust/` (the `tmux-agents-rs` binary) | `~/.local/bin` (`BIN_DIR`): `install.sh` links `tmux-agents-rs` and each `tmux-*` name to the local build or the downloaded release binary |
| Key bindings, hooks, chip settings | `tmux/tmux-agents.conf` | `source-file` it from `~/.tmux.conf` after setting `%hidden TMUX_AGENTS_BIN` |
| Skills | `skills/<name>/` (`tmux-agents`, `tmux-agents-setup`, `tmux-agents-perf`, `agent-chain`) | linked into `~/.claude/skills/` and each Codex home's `skills/` |
| Codex rules | `integrations/codex/tmux-agents.rules` | copied into each Codex home's `rules/` (Codex skips symlinked rules) |
| Codex wrappers | `integrations/fish/`, `integrations/sh/` | your shell config |
| Claude permissions | `integrations/claude/settings.json` | merged into `~/.claude/settings.json` by hand |
