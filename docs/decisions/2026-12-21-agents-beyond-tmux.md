# Agents beyond tmux

## Context

Revised 2026-12-24. Let agents outside tmux join the same chain. Pane options originally held the registry. The board reads state reported by hooks and [turn events](../../bin/turn-state.sh). Peek and status can display screen text. Only startup and resume use [`chain_prompt_input`](../../bin/lib.sh) to check prompt readiness, including the prompt glyph, ghost text and trust dialogs.

Ordinary `tmux-ask` checks `user_busy`, `pane_in_mode`, queue order and pane identity without inspecting screen text. Preserve its load-buffer, paste-buffer and send-keys behavior.

## Decision

Write mail first by renaming a message from `tmp/` into `new/`. Route by registry address. Two terminal paths can inject input. MCP-only agents receive through the mailbox with an optional wake-up.

### Registry and storage

Decided 2026-12-24. Use one [Python 3.9 standard library core](../../bin/tmux_agents_core.py) for the registry and mailbox. Bash is a thin CLI client. The board and picker request one bulk snapshot each. MCP and the pty wrapper can import the same module. Provide atomic multi-key `agent_get`, `agent_set`, `agent_unset` and a bulk `agent_list` snapshot. Map native tmux fields and direct process metadata to common `alive`, `pid`, `kind`, `cwd` and `session` fields.

Under `$XDG_STATE_HOME/tmux-agents/<server>/` (tmux socket name or `direct`), key both stores by stable ID so renaming an agent preserves mail and relationships.

- `registry/<agent_id>.json` holds agent_id, name, peers, role, mission, parent, member, state, address and process metadata. Store peers and the equivalent of `@parent` as agent IDs. Use Python `fcntl.flock` with the existing five-second blocking timeout on a stable lock file across read, modify and atomic replacement.
- `mailbox/<agent_id>/{tmp,new,cur}/` holds each tmux body as `<epoch>-<pid>-<pane>.msg` and a same-stem `.meta` file. The adapter claims a body as `.sending` and keeps bounced mail as `.undelivered`.
- Addresses are `tmux:%12` (live pane), `unix:/path` (live wrapper PID and socket) or `mailbox:<agent_id>` (MCP-only, live server PID). Discard stale registrations on lookup.

Registry files and mail survive reboot. The existing `/tmp/tmux-agents-$UID/queue/<socket>` and short `/tmp/tmux-agents-$UID/run/<id>.sock` paths are transient. macOS can prune `/tmp`. Use a 0700 socket directory, verify peer UID on every socket connection and call Perl `IO::Socket::UNIX` from Bash (`nc -U` is not guaranteed).

### Pty wrapper

`tmux-agents run AGENT ...` uses Python 3.9 stdlib `pty`. Register on start, export `TMUX_AGENTS_NAME` and `TMUX_AGENTS_SOCK`, forward raw I/O, signals and SIGWINCH, then clean up on exit. Track bracketed paste (`?2004`). Serialize injected paste and Enter with the existing delay between them, buffering human keystrokes until both writes finish. Add paste markers only when enabled.

Without an input client, answer cursor position (DSR CSI 6n), DA1, kitty keyboard and OSC 10/11 queries. Otherwise leave replies to that client. Track synchronized output (`?2026`) and defer only snapshots for up to about one second. Keep draining and forwarding pty output throughout.

### Minimal terminal emulator

Use only the Python 3.9 standard library. Decode UTF-8 and escapes incrementally across reads. Track text, cursor and one dim bit per cell. Startup and resume use dim styling to distinguish ghost text from typed input.

- Handle SGR 2/22/0, skipping color arguments for 38/48/58. Discard remaining styling, OSC, DCS/APC/PM/SOS and unsupported CSI sequences including private markers and intermediates.
- Support cursor movement including CHA/VPA/CNL/CPL, HT/BS/CR, save/restore, ED/EL, ICH/DCH/ECH, IL/DL, RI/IND/NEL, SU/SD and DECSTBM scroll regions with origin mode.
- Handle alternate screens and cursor saves (`?47`, `?1047`, `?1048`, `?1049`), pending wrap at the right margin and DECAWM off. Resize without reflow.
- Use `unicodedata` for wide/CJK and combining characters, counting ambiguous widths as one. Python 3.9 uses Unicode 13 and can disagree with tmux tables.

### Terminal risks and tests

Feed identical bytes to the emulator and a stub writing to an equal-size pane on an isolated `tmux -L <testname>` server. Synchronize checkpoints with an explicit marker and stub-signaled `tmux wait-for`, without sleeps. Compare text and dim bits from `capture-pane -e` plus cursor coordinates. After resize, compare only after the stub redraws.

Cover ghost versus typed input, trust dialogs, scrolling, alternate screens, a wide character at the right margin and overwriting either half. Exclude emoji, VS16 and ZWJ from width comparisons. Split each stream at every byte offset and require the same final grid and cursor. Use a `pty.openpty` harness for signal and resize forwarding, query replies, paste serialization, exit codes and stale socket and registry recovery after `kill -9`.

Separately obtain user approval for one Claude Code and Codex capture run outside tmux with the wrapper's real `TERM`. Scrub paths and prompt text before committing replay fixtures. Routine tests use stubs.

### Attach

After the emulator, dtach-style `attach` sends a snapshot then live output. Detach drops only that client. Watching is read-only by default. Only the newest `attach --input` client can type and resize. Forwarded keystrokes reset the same idle timer as local input.

### MCP server

Use Python 3.9 stdlib over stdio with the shared registry and mailbox.

- `whoami` resolves `TMUX_PANE` or `TMUX_AGENTS_NAME` against live entries. Validate environment hints carefully because Codex can share an app server. Only allow `register` when both are absent and refuse a live name.
- `send` takes CLI-style `--from` and a kind (request, reply, notice or note). Apply the same peer checks and mailbox-first delivery. A reply completes the request and updates `msg_waiting`.
- `inbox` reads pending messages and explicitly acknowledges by ID. Reads alone leave mail pending. The tool only receives when called and cannot wake an idle agent.

#### Receive via push

Based on documentation reviewed 2026-12-24, without live probes:

- **Claude Code** uses [channels](https://code.claude.com/docs/en/channels) for a wake-up when enabled. The stdio server declares `capabilities.experimental['claude/channel']: {}`. Poll the recipient's `new/` every 500 ms for new IDs. On new mail, emit `notifications/claude/channel` with `{content, meta}` to wake the session (payload choice below). Keys matching `^[A-Za-z0-9_]+$` become attributes on `<channel>`. Idle sessions wake. Busy sessions receive queued events together next turn. Notifications have no acknowledgment, so the mailbox remains authoritative. Read and acknowledge through `inbox`. A separate reply tool is optional for two-way channels.
- **Codex** has no documented server-initiated wake path in its [MCP guide](https://developers.openai.com/codex/mcp/). Keep MCP pull-only and wake via tmux paste or the pty wrapper. Neither `list_changed` nor elicitation starts a turn. Codex elicitation claims remain unverified.

For a custom [channel server](https://code.claude.com/docs/en/channels-reference), configure `.mcp.json` and launch `claude --dangerously-load-development-channels server:<name>` interactively. Expect confirmation dialogs. The hidden flags are ignored with `-p` or the SDK. `--channels` is for allowlisted plugins only. Use claude.ai or Console authentication. Bedrock, Vertex and Foundry are unsupported. Team, Enterprise and managed Console organizations need `channelsEnabled`.

**Risks and tests.** Research preview flags and protocol support can change. The December findings report that servers negotiating `2026-07-28` fail to register as channels. Recheck the `MCP_PROTOCOL_NEGOTIATION=legacy` workaround before rollout. Without channels, MCP-only sessions must poll via the inbox tool. With stub clients, test identity and peer checks, CLI/MCP mailbox interoperability, restart before ack, repeated ack, lost or duplicate nudges, busy-session batches and pull-only operation. Verify a notification never clears mail.

The alternative [MCP events beta](https://code.claude.com/docs/en/mcp) requires `CLAUDE_CODE_EXPERIMENTAL_MCP_EVENTS=1`, v2.1.345+, protocol `2026-07-28` and claude.ai sign-in. We exclude it because responses stop after 20 without a user message.

### Migration order

Require Python 3.9+ for tmux installs from step 3a and pass existing suites at each landing.

1. Introduce the registry API with a tmux backend and unchanged behavior.
2. Write the mailbox first in `tmux-ask`, preserving tmux paste.
3. Land direct support in two changes. **3a** adds the file registry. **3b** adds passthrough `run` and socket injection. Outside tmux, `user_busy` means the wrapper forwarded a human keystroke within the idle window. Ordinary delivery needs no emulator.
4. Add the emulator, peek, screen-based status and startup/resume checks.
5. Add read-only attach, then input control.

MCP tools and optional Claude Code channels depend on 3a. Land them before 3b.

## Open decisions

Items marked decided record the user’s choices. Provisional defaults apply where the reviewer made a recommendation. The remaining questions are open.

- **Queue.** Decided 2026-12-24. Replace the temporary queue with the mailbox. Migrate in-flight files once.
- **Step 1.** Decided 2026-12-24. Convert only the keys tmux-ask needs for steps 2 and 3. Measure before and after using tmux-agents-perf without load loops.
- **Retention.** How long should delivered mail stay in `cur/`? It currently has no automatic expiry. Retained originals for `tmux-read` have a separate lifetime.
- **Commands.** (defaulted 2026-12-24, pending user review) Start with tmux-ask send, reply and note, the agent list and the board.
- **Lifetime.** (defaulted 2026-12-24, pending user review) Keep run in the foreground like script(1).
- **Peek parity.** (defaulted 2026-12-24, pending user review) Keep a bounded scrollback ring with a wrap flag per row.
- **Snapshot limits.** (defaulted 2026-12-24, pending user review) Keep 500 physical rows to match peek. Use 80 columns and 24 rows without a usable tty size. Show the last five non-trailing screen rows in wrapper status.
- **Startup gate.** (defaulted 2026-12-24, pending user review) For executables named exactly `claude` or `codex`, check the current prompt before the first paste on each run, including mailbox recovery. Keep mail pending until ready. Custom executables and subsequent sends use the keyboard idle check alone.
- **Duplicate delivery.** (defaulted 2026-12-24, pending user review) Use one wake path per agent. Prefer terminal delivery when available and use channels only for MCP-only agents. Hide pasted messages in the inbox.
- **Wrapper identity.** (defaulted 2026-12-24, pending user review) Default to the executable basename, allow TMUX_AGENTS_NAME and reuse the MCP configured peer policy. A socket wake carries no message content.
- **MCP connections.** (defaulted 2026-12-24, pending user review) Start isolated. At registration resolve the server operator's space-separated `TMUX_AGENTS_MCP_PEERS` to live IDs for two-way messaging. A tool call cannot grant itself peers. Reuse the offline name's mailbox ID on restart and resolve its configured links again.
- **MCP completion.** (defaulted 2026-12-24, pending user review) Reply acknowledges one oldest pending request from that peer. Explicit ack by ID is idempotent. Track the oldest remaining mail in `msg_waiting_since`. Keep pane turn hooks and quiet notes unchanged. See [MCP setup](../guides/mcp.md).
- **Channel payload.** Send a nudge followed by an inbox read, or put the body in channel content?
- **Unattended spawn.** (defaulted 2026-12-24, pending user review) Require a user-approved live probe of confirmation dialogs before enabling unattended spawn at the start of the MCP step.
- **Attach.** (defaulted 2026-12-24, pending user review) Ctrl-] detaches locally. A displaced writer is demoted to read-only for good and must rerun `--input` to take over, so input never resumes by accident. The original terminal keeps typing. A writer's exit restores the original size. Disconnect a client whose backlog exceeds 1 MiB. The snapshot keeps visible text, dim and cursor, not full color or history.
- **Order.** Decided 2026-12-24. Steps 1 and 2, file registry, MCP and channels, wrapper, emulator, then attach.
