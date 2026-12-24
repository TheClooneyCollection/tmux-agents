# Agents beyond tmux

## Context

Everything is keyed on tmux today. The registry is pane options (`@agent`, `@role`, `@mission`, `@parent`, `@member`, `@state`, ...). `tmux-ask` delivers with load-buffer, paste-buffer and send-keys. The board reads pane options written by hooks and turn events ([turn-state.sh](../../bin/turn-state.sh)), not the screen. The screen is read only by peek/status and by the pre-delivery check `chain_prompt_input` ([lib.sh](../../bin/lib.sh)): cursor on the prompt glyph, no trust dialog, not in copy mode. Messages already queue under `/tmp/tmux-agents-$UID/queue/<socket>`.

The goal is to let an agent outside tmux join the same chain. Design only, revised 2026-12-24.

## Decision

Keep two terminal delivery adapters for `tmux-ask`. It first writes each message to a maildir-style mailbox, renaming a file from `tmp/` into `new/` so a failed delivery can be retried. The recipient's registry address selects the adapter.

1. **tmux paste** keeps the current checks and delivery unchanged.
2. **pty wrapper** (`tmux-agents run AGENT ...`) uses Python's `pty` module. It registers on startup, forwards raw terminal I/O, signals and resizes, accepts bracketed paste over a Unix socket and cleans up on exit. Owning the pty lets it wake an idle agent.

The board continues to read reported state from the registry. Only peek, screen-based status and delivery checks need a view of the terminal before attach is added.

### Minimal terminal emulator

Build with the Python 3.9 standard library alone. Feed child output incrementally into a text grid and expose rows and cursor position. Reuse the tmux prompt rules for the prompt glyph and trust dialog. Keep the grid and child pty sized together on SIGWINCH.

- Handle cursor movement, save/restore cursor, erase display/line (ED/EL), scroll regions, insert/delete lines (IL/DL) and alternate screen switching (`?1049`).
- Track pending wrap at the right margin so autowrap waits for the next printable character. Use `unicodedata` for wide/CJK cell widths and combining marks.
- Parse and discard SGR, OSC and other modes. The wrapper separately tracks synchronized output (`?2026`) and defers reads until the frame closes.

### Emulator risks and tests

Width differences and partial redraws can move or hide a prompt. Keep messages queued when the screen is incomplete or the prompt check fails.

Use tmux as the oracle. Have a stub emit the same bytes into a pane on an isolated `tmux -L <testname>` server that the emulator receives at the same size. Compare screen text and cursor coordinates at each checkpoint, including margin wraps, CJK, scrolling, alternate screen transitions and resizes. Check delivery decisions on prompts and trust dialogs.

As a separate step, obtain user approval for one real capture run covering Claude Code and Codex. Replay the recorded streams through both paths in tests. Routine tests never launch real agents.

### Attach

After the emulator, add dtach-style `attach`. The wrapper sends a text and cursor snapshot followed by live output. Detaching drops only that client. Multiple clients can watch read-only by default. Only the newest `attach --input` client can type and resize. While a human has input, queue messages if the prompt check fails (`user_busy`).

### Finding the wrapper outside tmux

- The wrapper exports `TMUX_AGENTS_NAME` (the agent name) and `TMUX_AGENTS_SOCK` (its input socket) into the child. Hooks and `tmux-ask --from` run as descendants and read these first, the way they read `$TMUX_PANE` today.
- Env can be wrong: Codex runs commands in a shared app-server daemon, which is why `lib.sh` already distrusts `$TMUX_PANE` there. So the registry is the source of truth; env is a hint that must match a live registry entry (pid and socket exist), else fall back to `--from <name>`, then to a lookup by process ancestry.
- Layout, mirroring the existing `${sock:-default}` split in `tmux-notes`:
  - `$XDG_STATE_HOME/tmux-agents/<server>/registry/<name>.json` with `{name, role, mission, parent, member, state, pid, address, kind}`, where `<server>` is the tmux socket name, or `direct` outside tmux. Written by tmp+rename. `address` is `tmux:%12` or `unix:/path`.
  - `$XDG_STATE_HOME/tmux-agents/<server>/mailbox/<name>/{tmp,new,cur}/<ts>-<id>` for messages.
  - Sockets in `/tmp/tmux-agents-$UID/run/<id>.sock` (mode 0700 directory). Not under XDG_STATE: unix socket paths are capped near 104 bytes on macOS and the state path can be long. The registry entry stores the real path.
- A stale entry (dead pid) is removed on read, the same as a vanished pane today.

### MCP server

Expose the same file registry and mailbox over stdio using only the Python 3.9 standard library. Tools `register` and `whoami` bind and inspect the session identity. `send` uses the CLI's peer checks and mailbox-first path. `inbox` reads pending messages and accepts explicit acknowledgments by message ID. Reading leaves messages pending. The tool alone only receives when called and cannot wake an idle agent.

#### Receive via push

Based on documentation reviewed 2026-12-24, without live probes:

- **Claude Code** uses [channels](https://code.claude.com/docs/en/channels) for a wake-up when enabled. The stdio server declares `capabilities.experimental['claude/channel']: {}`. On new mail, emit `notifications/claude/channel` with `{content, meta}` prompting an inbox read. Keys matching `^[A-Za-z0-9_]+$` become attributes on `<channel>`. Idle sessions wake. Busy sessions receive queued events together next turn. Notifications have no acknowledgment, so the mailbox remains authoritative. Read and acknowledge through `inbox`. A separate reply tool is optional for two-way channels.
- **Codex** has no documented server-initiated wake path in its [MCP guide](https://developers.openai.com/codex/mcp/). Keep MCP pull-only and wake via tmux paste or the pty wrapper. Neither `list_changed` nor elicitation starts a turn. Codex elicitation claims remain unverified.

For a custom [channel server](https://code.claude.com/docs/en/channels-reference), configure `.mcp.json` and launch `claude --dangerously-load-development-channels server:<name>` interactively. Expect confirmation dialogs. The hidden flags are ignored with `-p` or the SDK. `--channels` is for allowlisted plugins only. Use claude.ai or Console authentication. Bedrock, Vertex and Foundry are unsupported. Team, Enterprise and managed Console organizations need `channelsEnabled`.

**Risks and tests.** Research preview flags and protocol support can change. The December findings report that servers negotiating `2026-07-28` fail to register as channels. Recheck the `MCP_PROTOCOL_NEGOTIATION=legacy` workaround before rollout. Keep terminal wake available when channels are disabled. With stub clients, test identity and peer checks, CLI/MCP mailbox interoperability, restart before ack, repeated ack, lost or duplicate nudges, busy-session batches and pull-only operation. Verify a notification never clears mail.

The alternative [MCP events beta](https://code.claude.com/docs/en/mcp) requires `CLAUDE_CODE_EXPERIMENTAL_MCP_EVENTS=1`, v2.1.345+, protocol `2026-07-28` and claude.ai sign-in. We exclude it because responses stop after 20 without a user message.

### Migration order

Preserve tmux behavior and pass the existing suites at each step.

1. Route registry access through `agent_get` and `agent_set` in `lib.sh` with only the tmux backend. No behavior change.
2. Have `tmux-ask` write the mailbox first, then use the existing tmux paste path.
3. Add the file registry and passthrough `tmux-agents run` with an injection socket. Select the adapter by address. Keep deliveries requiring screen checks queued until step 4.
4. Add the emulator, screen comparisons, peek, status and pre-delivery checks.
5. Add read-only `attach`, then `attach --input`.
6. With the mailbox and file registry in place, add MCP tools, then opt-in Claude Code channel wake-ups.
