# MCP server: board, mission, status and notes tools

## Context

`tmux-agents mcp` ([server](../../bin/tmux-agents-mcp), [guide](../guides/mcp.md)) has been experimental since v3.0.0 with four tools: `whoami`, `register`, `send` and `inbox`. MCP clients could message agents but not see or change the mission board. M146 extends this same server. There is no second server.

## Decision

### Tools

The four existing tools keep their names, arguments and success output.

M148: every tool declares all three hints. Only `whoami`, `board`, `mission` and `agent_status` are read-only and idempotent. All tools set `destructiveHint: false`. Treat `notes` and `inbox` as writes because they can advance the read cursor or acknowledge mail. Registration and sending also change state.

Query tools:

| Tool | Arguments | Same as |
| --- | --- | --- |
| `board` | `project?`, `all?: boolean` | `tmux-agents board --json` |
| `mission` | `id`, `project?`, `log?: integer` | `tmux-agents mission show` |
| `agent_status` | `name?`, `lines?: integer 0-20` | `tmux-agents status` |
| `notes` | `since?`, `keep_unread?: boolean` | `tmux-notes` |

New write tools carry `readOnlyHint: false`, `destructiveHint: false` and `idempotentHint: false`:

| Tool | Arguments | Same as |
| --- | --- | --- |
| `mission_add` | `title`, `goal?`, `owner?`, `status?`, `docs?: string[]` | `mission add` |
| `mission_set` | `id`, `status?`, `owner?`, `title?`, `goal?`, `docs?`, `remove_docs?` | `mission set` |
| `mission_log` | `id`, `text`, `kind?` | `mission log` |
| `mission_done` | `id`, `text` | `mission done` |
| `mission_send` | `id`, `text`, `base?`, `from_parent?: boolean`, `landing?: boolean` | `mission send` |

`mission_send` starts agent panes and branches. The server lists it only when its environment sets `TMUX_AGENTS_MCP_DISPATCH=1`. Otherwise `tools/list` omits it and a call returns `refused`.

Each tool calls the same Python or shell code as its CLI command, so validation, locks, status rules, helper limits and auto-logging stay in one place. Values in an enum (`status`, `kind`) use the CLI's lists.

Successful `mission_set`, `mission_log` and `mission_done` return a one-line confirmation in the JSON `text` field. Pane status prefers the saved session kind, then a recognized agent name prefix, then the current command, as in CLI status.

### Confirmation

Tool annotations plus the client's own approval prompts. The server adds no confirmation step and no write switch beyond the dispatch gate above. MCP is not stricter or looser than the CLI.

### Identity

- **Pane binding.** When `TMUX_PANE` is set, the server requires `TMUX_AGENTS_ID` to equal that pane's live `@agent_id` on the selected socket, the same check as `trusted_pane` in the CLI (M143). A missing or mismatched ID is refused with `untrusted_pane` and a hint to restart via `tmux-agents start claude|codex`. The pane must still match `TMUX_AGENTS_NAME` when both are set.
- **Unnamed panes.** A shell wrapper pins an ID without claiming a name. After ID verification, an unnamed pane gets `unnamed_pane` and a managed launch hint. MCP never chooses a name on first use.
- **Wrappers.** `TMUX_AGENTS_NAME` alone binds only a `unix:` wrapper, as now.
- **Register.** `register` stays limited to clients with neither variable set, and still refuses live names.
- **Authors.** Every write and `send` acts as the bound name. `send` keeps its `from` argument, which must equal the bound name. Mission writes have no author argument. Nothing lets an MCP caller act as another agent.
- **Anonymous reads.** `board`, `mission` and the state fields of `agent_status` need no identity, since the same user can read them through the CLI. `notes`, `inbox`, `send`, all writes and the screen preview in `agent_status` need a bound identity. The screen preview also needs the target to be the caller or a connected peer, as `tmux-peek` does.
- **Project.** Mission tools default `project` to the bound pane's project. Clients with no pane, or anonymous callers, must pass `project`. A missing project returns `invalid_arguments`.

Residual risk is the one recorded in [environment](../design/environment.md): a shared Codex daemon seeded with a full live binding verifies as that agent. MCP inherits it unchanged.

### Errors

- Protocol errors stay JSON-RPC (`-32700`, `-32600`, `-32601`, `-32602`).
- Tool errors return `isError: true` with text `{"code", "message", "hint"}`. Codes: `invalid_arguments`, `register_first`, `untrusted_pane`, `ambiguous_identity`, `not_connected`, `not_found`, `busy` (lock timeout), `refused`. The `message` keeps today's wording, so text matches still work.
- Results return `structuredContent` with an `outputSchema` (protocol 2025-06-18 and later), and the same JSON as text for older clients.
- `serverInfo.version` reports the tmux-agents version instead of `1`.

### Setup

- **Claude Code.** The existing `.mcp.json` entry.
- **Codex.** Add `TMUX_AGENTS_ID` (and `TMUX_AGENTS_MCP_DISPATCH` for dispatch) to `env_vars`.
- **Claude Desktop.** A `claude_desktop_config.json` entry with the absolute path to `tmux-agents`, because Desktop starts servers with a short `PATH`. Set `TMUX` to the tmux socket (`/path/to/socket,0,0`) to see panes, plus `TMUX_AGENTS_MCP_PEERS` to message them. Call `register` before notes, mail or writes. Desktop is pull-only and polls `inbox`.

### Label

The guide stays marked experimental after this extension.

### Tests

Stub agents and stub MCP clients only: schemas and annotations, the dispatch gate, the pane ID check (missing, mismatched, stale), anonymous read limits, project defaulting, error codes, structured output on new and old protocol versions, and unchanged results for the four existing tools. Runs with real Claude Code, Codex or Desktop need separate approval.

## Rejected

- **A second server** for board tools. One server keeps one identity model.
- **Read-only plus send, or writes without dispatch.** The user wants the full mission CLI available, with dispatch behind an explicit gate.
- **A write switch or two-step confirmation token.** Client approval already covers this, and tokens add round trips without adding trust.
- **Identity for every read.** Board and mission files are readable by the same user anyway. Requiring `register` only made Desktop setup harder.
- **Dropping the experimental label now.**
