# tmux-agents: design notes

How the `tmux-*` commands work, why they work that way, and the traps found while building them. For usage, see [README.md](README.md) and [docs/guide.md](docs/guide.md).

## Goals

- Agents (Claude, Codex, anything) in ordinary tmux panes can message each other.
- The user can watch every pane and answer any agent in its own UI. Sub agents start in auto mode (Claude's auto permission mode, Codex's auto review), so they rarely ask; when they do, or need the user, they're flagged.
- Any number of panes, connected ad hoc. No fixed layout is required; `start` launches a tracked agent, and `start chain` starts main in the current pane by default.
- No server to run. Live state is on the panes; the only files are what must outlive a pane (session records for reopening, the message queue) and one background process that animates the chip, restarted on demand.
- Sub agents are real agents in their own panes, hidden by default but one keystroke away, so their full history stays readable.

## Architecture

Live state lives in tmux user options on the panes themselves: a pane's name, its links to other panes, tracking and turn state, and, for sub agents, their parent. Closing a pane cleans up its links. Two things must outlive a pane and are files: session records (`~/.local/state/tmux-agents/<server>/sessions/`), so a closed sub agent can be reopened, and the message queue (`/tmp/tmux-agents-<uid>/queue/<server>/`), so no message is dropped while its receiver is busy or gone. Links are explicit and symmetric, so the user always knows who can reach whom.

A message is text pasted into the receiver's pane and submitted, exactly as if the user had typed it. The sender ends its turn; the answer arrives later as a new prompt in its own pane. Every message carries the sender's and receiver's names and its own reply instructions, so an agent that never loaded the skill can still answer.

`tmux-agents start` launches a tracked top-level agent with per-process hooks, identity pins and profile selection shared with spawning. It preserves permission defaults and returns to the shell on exit, saving work and clearing pane state. Agents without hooks show `-` without worked time; messaging still works. `start chain` starts main in the current shell pane by default, or opens a separate window with `--new-window`, and supplies the initial chain brief to supported agents.

Sub agents are ordinary agents started by `tmux-spawn`, in hidden windows of an `agents-<project>` session by default or in a visible split (`--split`), linked to their owner: whoever spawned them, or the agent named with `--for`. The `prefix + a` switcher lists and opens them, and a second status line (the chip) shows what each one is doing, fed by reports and hooks rather than screen scraping.

State follows running turns: turn end means idle at the top level and done for sub agents. The list computes waiting on nearest working descendants from its pane snapshot. One volatile slot per sub agent warns its latest requester when it stops without an answer; there is no durable request ledger. See [turn state](docs/design/state-and-protocol.md#turn-state).

## Code

Every command runs in one Rust binary, `tmux-agents-rs`, built from the workspace in `rust/`. `install.sh` links each `tmux-*` name to it, and the binary picks the command from `argv[0]`. Run by its own name, `tmux-agents-rs ARGS` is `tmux-agents ARGS`; internal callers reach a unit through the hidden `tmux-agents-rs __unit UNIT ARGS`, which help and completions leave out.

| Crate | Role |
| --- | --- |
| `cli` (`ta-cli`) | The binary: the unit table, argument parsing and one module per command under `src/cmd/`. |
| `core` (`ta-core`) | Pure rules: names, settings, roles, list rows, turn and work accounting, missions, launch plans. |
| `store` (`ta-store`) | Files and locks: registry, session records, identities, mailboxes, notes, mission records, atomic writes. |
| `tmux` (`ta-tmux`) | tmux calls: pane snapshots, options, delivery, spawning, lifecycle and labels. |
| `term` (`ta-term`) | The terminal wrapper behind `tmux-agents run` and `attach`: pty, emulator, input injection. |
| `mcp` (`ta-mcp`) | The MCP server and its tools. |

Bash remains only in `install.sh`, the shell wrappers in `integrations/`, `tests/` and `ci/`. The `bin/tmux-*` stubs are POSIX `sh` that `exec` the binary, so links an older install made into the checkout keep working after a pull. They go in the release after the first Rust release ([decision](docs/decisions/2026-12-30-remove-old-implementations.md)).

## Commands

| Command | Role |
| --- | --- |
| `tmux-connect` | Picker, naming form, linking, popup mode, and agent mode (`--from`). |
| `tmux-rename` | Changes an agent's label while preserving its ID, then notifies it and its peers. |
| `tmux-disconnect` | Removes links. |
| `tmux-peers` | Lists connections. `--refresh` rebuilds labels (used by hooks). |
| `tmux-ask` | Sends a message (request, reply or notice), or queues it while the user is busy in that pane; never drops it (bounces to the sender if the receiver is gone). `--pending` / `--retry` for the backlog. |
| `tmux-peek` | Reads a peer's screen (`capture-pane -J`). |
| `tmux-spawn` | Starts a connected sub agent in a hidden window or a visible split, for the caller or for another agent (`--for`); `--resume` reopens a closed one. `--run` is its in-pane half. |
| `tmux-agent-report` | Sub agent progress, permission and turn-end reports for the chip. |
| `tmux-agents` | Top-level launcher (`start`) and fzf switcher (`prefix + a`). `--list`, `--view`, `--chip` and `--alert` are among its helper modes. |
| `tmux-dismiss` | Closes an agent and its sub agents (the whole subtree; `--keep-children` for just the one); agents may close their descendants. |

## Topics

- [State and protocol](docs/design/state-and-protocol.md): pane options, links, naming, connecting, message format and delivery, long messages.
- [Rust port](docs/design/rust-port.md): how `bin/` moved to one Rust binary, with its [task list](docs/design/rust-port/tasks/README.md).
- [Sub agents](docs/design/sub-agents.md): spawning, the switcher, done state and cleanup, closing, the status chip, alerts.
- [Codex turn-start observability](docs/design/codex-turn-start-proposal.md): superseded proposal and evidence about the missing direct-input start signal.
- [Environment](docs/design/environment.md): macOS bash 3.2 for the bash that remains, Codex's sandbox and shared daemon, permissions, install layout.
- [Pitfalls and testing](docs/design/pitfalls-and-testing.md): traps found while building, how to test without touching the user's server, known limitations.
- [Performance](docs/guides/performance.md): what made it slow, the measurements, and how shell startup affects popups and spawns.
- [Product decisions](docs/decisions/README.md): what the user decided about behaviour, and why, one per file.
