# Agents beyond tmux

## Context

Everything is keyed on tmux today. The registry is pane options (`@agent`, `@role`, `@mission`, `@parent`, `@member`, `@state`, ...). `tmux-ask` delivers with load-buffer, paste-buffer and send-keys. The board reads pane options written by hooks and turn events ([turn-state.sh](../../bin/turn-state.sh)), not the screen. The screen is read only by peek/status and by the pre-delivery check `chain_prompt_input` ([lib.sh](../../bin/lib.sh)): cursor on the prompt glyph, no trust dialog, not in copy mode. Messages already queue under `/tmp/tmux-agents-$UID/queue/<socket>`.

The goal is to let an agent outside tmux join the same chain. This is a design only; nothing is implemented.

## Decision

- **Core without tmux.** A file registry (the pane id becomes one field; the address may be a unix socket) and a maildir-style mailbox: one file per message, written to `tmp/` then renamed into `new/`, no database. `tmux-ask` always writes the mailbox first, then a delivery adapter wakes the agent. The board keeps reading state, never the screen.
- **Adapters.**
  1. *tmux paste*: today's behavior, unchanged.
  2. *pty wrapper*, `tmux-agents run codex ...`: Python stdlib `pty`, transparent passthrough (raw mode, SIGWINCH, signal forwarding), a unix socket for injected input sent as bracketed paste, registers on start, cleans up on exit.
  3. *hook pull*, for agents launched elsewhere: the hook drains the mailbox at turn boundaries. It cannot wake an idle agent.
- **Screen in the wrapper.** The wrapper feeds the child's output to a vendored emulator, so peek and the pre-delivery check work like `capture-pane`. The emulator sits behind a tiny interface (`feed(bytes)`, `lines()`, `cursor()`, `mode(n)`), so it can be swapped.
- **Attach.** dtach-style: watch live, optionally take input.
- **Emulator: vendor `libvt` (MIT), pinned.** Keep `pyte` as the fallback behind the same interface.
- **MCP later**, only for agents without a shell.

### 1. Licensing and the emulator choice

`pyte` is LGPLv3 (it also needs `wcwidth`, MIT). Vendoring it into an MIT repo is allowed if: the vendored copy stays an unmodified, separate directory (`vendor/pyte/`) with its `LICENSE` (LGPL text) and a pointer to upstream and the pinned version; users can replace it (the wrapper imports `pyte` from the vendor dir only as a fallback, and prefers an installed `pyte` first); and any change to pyte itself is published under LGPL. Our own code stays MIT. Wrapping it in our adapter is fine, patching it is what triggers the obligations.

MIT Python options: `libvt` (MIT, 0.0.1a15, pre-alpha, Python 3.12+, zero runtime dependencies, has a pure-Python wheel of about 330 KB, so it can be vendored without a build step); `pexpect.ANSI` (ISC, far too weak); the older pyte-likes (vt102, termemulator) are unmaintained and unverified. Rewriting a parser ourselves is out of scope.

Recommendation: **libvt**, pinned to an exact version, with its MIT `LICENSE` vendored. Its docs list the modes we need (below). Its risks are youth and the Python 3.12 floor (the wrapper then needs a python3.12+; macOS system python is older), so keep pyte working behind the interface and cover both with the same fixture tests.

### 2. Can it render the TUIs?

From docs and source only; no real claude/codex run was made.

| Need | libvt | pyte |
| --- | --- | --- |
| Alternate screen (?1049) | Documented: switches primary/alternate buffers | Not implemented. `set_mode` just records the mode and never swaps buffers. Output lands on the one screen, so the last frame is still readable, but exiting the TUI does not restore the old screen |
| Synchronized output (?2026) | Documented: staged frame commits atomically when reset | Ignored, so a read mid-frame can see a half-drawn screen |
| Wide/CJK | Documented, with CJK alignment tests | Via `wcwidth`; width tables can lag the agent's own |
| Bracketed paste (?2004) | Mode can be set and queried; its input encoder honors it | Mode is recorded; the wrapper must add the paste markers itself (it does anyway, as the writer) |

Gaps to close in the implementation mission, because nothing here is verified against real output: (a) record byte streams from Claude Code and Codex once (user-run or fixtures captured by hand) and replay them into the emulator in tests, asserting the prompt row, cursor and glyph that `chain_prompt_input` needs; (b) the wrapper must track ?2026 itself and not answer a screen read while a frame is open (retry briefly), which makes pyte workable too; (c) Claude Code's prompt glyph and Codex's input box must be found by the same rules the tmux path uses, so the Perl check is ported to read emulator rows, not duplicated with new rules; (d) the emulator size must follow the real terminal on SIGWINCH.

### 3. Attach protocol

What dtach and abduco do:

- A master process owns the pty and a unix socket (dtach: any path you name; abduco: `$HOME/.abduco` or `/tmp/abduco/$USER`, owner-only directory). Clients connect, get output, send input.
- Detach is a client-side key (`^\` by default), which only drops that client; the program keeps running. The master does not read the child until a client attaches (dtach), so a fast exit loses nothing, and abduco keeps the exit status for reattach.
- Several clients may attach. dtach does no arbitration: all input is forwarded. abduco adds read-only attach (`-r`) and lets only the most recently connected non-read-only client resize.
- dtach does not emulate a terminal; on attach it relies on `^L` or SIGWINCH to make the program redraw, and mixed window sizes can garble the view.

Adopt: the master and socket model, a client-side detach key, read-only attach as the default (`attach` watches; `attach --input` takes input), and abduco's resize rule (only the newest writable client resizes). Improve on both by sending the emulator's current screen as a snapshot on attach instead of relying on a redraw, and queue injected `tmux-ask` messages while a human holds input and the prompt check fails (the same `user_busy` idea as copy mode). Not adopted: unarbitrated multi-writer input.

For orientation, Orca (stablyai/orca, MIT) does the same job in Electron with `node-pty` and `@xterm/headless`/`xterm.js` (its `package.json` lists them). Same shape as this design: a pty owner, a headless emulator, viewers on top. We do not take code from it.

### 4. Finding the wrapper outside tmux

- The wrapper exports `TMUX_AGENTS_NAME` (the agent name) and `TMUX_AGENTS_SOCK` (its input socket) into the child. Hooks and `tmux-ask --from` run as descendants and read these first, the way they read `$TMUX_PANE` today.
- Env can be wrong: Codex runs commands in a shared app-server daemon, which is why `lib.sh` already distrusts `$TMUX_PANE` there. So the registry is the source of truth; env is a hint that must match a live registry entry (pid and socket exist), else fall back to `--from <name>`, then to a lookup by process ancestry.
- Layout, mirroring the existing `${sock:-default}` split in `tmux-notes`:
  - `$XDG_STATE_HOME/tmux-agents/<server>/registry/<name>.json` with `{name, role, mission, parent, member, state, pid, address, kind}`, where `<server>` is the tmux socket name, or `direct` outside tmux. Written by tmp+rename. `address` is `tmux:%12` or `unix:/path`.
  - `$XDG_STATE_HOME/tmux-agents/<server>/mailbox/<name>/{tmp,new,cur}/<ts>-<id>` for messages.
  - Sockets in `/tmp/tmux-agents-$UID/run/<id>.sock` (mode 0700 directory). Not under XDG_STATE: unix socket paths are capped near 104 bytes on macOS and the state path can be long. The registry entry stores the real path.
- A stale entry (dead pid) is removed on read, the same as a vanished pane today.

### 5. Migration order

Each slice leaves tmux behavior identical and passes the existing suites before the next starts.

1. Put registry reads and writes behind `agent_get`/`agent_set` in `lib.sh`, tmux backend only. No behavior change; the diff is mechanical.
2. `tmux-ask` writes the mailbox first, then delivers through the tmux adapter (the existing queue directory becomes the mailbox).
3. File registry backend plus `tmux-agents run` as a pure passthrough with an injection socket and no screen; `ask` picks the adapter from `address`. First slice a non-tmux agent can use.
4. Embedded emulator: peek/status and the pre-delivery check on the wrapper, with replay fixtures.
5. `attach` (read-only, then `--input`).
6. Hook pull for agents launched elsewhere.
7. MCP, only if an agent without a shell needs it.

## Why

A mailbox written first means delivery can fail, retry or change adapter without losing the message. The wrapper is the only way to wake an idle agent outside tmux, since it owns the pty. The emulator keeps one implementation of the safety check for both paths. libvt is the only MIT emulator found that lists alternate screen and ?2026, which pyte lacks; keeping the interface narrow limits the cost of its immaturity.

## Rejected

- **pyte as the only emulator:** LGPL obligations and no alternate screen or ?2026.
- **A database or daemon for the registry and mailbox:** files and rename are enough and survive crashes.
- **Hook-pull only:** cannot wake an idle agent.
- **MCP first:** needs the agent to poll or hold a tool open; most targets have a shell.
- **dtach/abduco as the transport:** neither emulates a terminal, so no peek and no prompt check.
- **Unarbitrated multi-writer attach.**
