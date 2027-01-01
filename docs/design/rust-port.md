# Rust port

Plan for M151. Part of the [design notes](../../DESIGN.md). Baseline: `dev` at `5e15fe9`. The claimable work is in the [task list](rust-port/tasks/README.md).

The user chose Rust over the Python consolidation ranked in the [M92 notes](../research/2026-12-language-and-guards.md). This document plans the port. It changes no behaviour.

## Where the code is today

`bin/` holds about 14.4k lines: bash entry points and `lib.sh` (about 9.2k), Python modules (about 5.0k: core registry and mailbox, mission, config, board, list reader, MCP server, pty wrapper, attach, web board) and one awk renderer (509). Embedded Perl remains inside `lib.sh` for locks and work accounting. `tests/` holds 104 bash suites and 9 Python test files, run in four shards on macOS and Ubuntu.

Three kinds of seam already exist, and the port follows them:

1. **Module calls.** Bash runs `python3 -S bin/tmux_agents_<module>.py ACTION ...` and `awk -f bin/tmux-agents-list.awk`. Each call is a process boundary with an argv, stdin, stdout and exit status contract.
2. **Modes.** Large scripts are entered through separate argv modes (`tmux-ask --deliver`, `--kick`, `--retry`, `tmux-spawn --resume`, `tmux-agents --chip`).
3. **Commands.** Every `bin/tmux-*` file is a separate executable.

## Goals

- One static binary replaces the bash, Python, Perl and awk under `bin/`. Runtime needs become tmux, fzf and the binary.
- Every command keeps its name, arguments, output bytes, exit status, files on disk and lock protocol. The existing suites decide what "the same" means.
- Faster hot paths: the list, the chip and the per-tool report hook stop paying interpreter start-up.
- The crate split matches the [v3 research](../research/v3-backend-adapter.md): a core that never runs tmux, a store, and a tmux adapter. This keeps the [v3 direction](../decisions/2026-11-17-v3-backend-direction.md) open without building it now.

## Non-goals

- No behaviour changes, new features, renames or output clean-ups during the port. A bug found in bash is fixed in bash first on `dev`, with its test, then mirrored.
- No daemon. State stays in files and tmux options, with the same locks.
- No second backend, no v3 product name. The binary is `tmux-agents-rs` until cutover.
- `install.sh`, `tmux/tmux-agents.conf`, `integrations/`, `skills/` and the `ci/*.py` tooling stay as they are. The suites in `tests/` stay bash.
- No Windows support.

## Strangler rollout

Bash stays the default and keeps working until the last unit reaches parity. Rust takes over one unit at a time.

### Units

A unit is the smallest thing that can switch: a module, a mode of a command, or a whole command. The scaffold registers every unit in the binary with a handler that answers `unported`. A task replaces a handler body. Nothing else changes when a unit is ported.

| Kind | Units | Replaces |
| --- | --- | --- |
| Module | `core`, `mission`, `config`, `board`, `list`, `render`, `ask-parse`, `work` | `tmux_agents_*.py`, `tmux-agents-list.awk`, the Perl in `_agent_work` |
| Module | `mcp`, `run`, `attach`, `board-serve` | `tmux-agents-mcp`, `tmux-agents-run`, `tmux-agents-attach`, `tmux-agents-board-serve.py` |
| Command | `read`, `peek`, `peers`, `rename`, `disconnect`, `role`, `connect`, `dismiss`, `open`, `notes`, `report`, `ask`, `spawn`, `start`, `status`, `ci`, `shell`, `shell-run`, `shell-history`, `chain`, `chain-config`, `chain-profile`, `main-sequence`, `project-sync`, `board-ui`, `agents` | the matching `bin/tmux-*` script and the `lib.sh` functions it uses |

### The switch

`bin/impl.sh` is a small sourced file with no forks. Every bash entry point sources it first, and every module call goes through it.

- `rust_switch UNIT "$@"` at the top of a command: if the unit is selected, `exec "$rs" UNIT "$@"`.
- `agents_module UNIT ARGS...` replaces direct `python3 -S ...` and `awk -f ...` calls: it runs `"$rs" UNIT ARGS...` when selected, otherwise the old interpreter line.
- Selection order: `TMUX_AGENTS_RUST` in the environment, then the first line of `${XDG_CONFIG_HOME:-~/.config}/tmux-agents/rust`, then nothing. The value is a space-separated list of units, or `all`, or `none`. The file is read with the `read` builtin.
- The binary is `TMUX_AGENTS_RS` when set, otherwise `tmux-agents-rs` beside the script. A selected unit with no executable binary runs bash, and says so once on stderr only when `TMUX_AGENTS_RUST_STRICT=1`, which also turns it into an error. CI sets strict mode.

The switch is a file and an environment variable, not a tmux option, because it is read before tmux is known to be running, by commands that work outside tmux (`tmux-read`, `mission`, `mcp`), and on the list's pre-fzf path, where an extra `tmux show-options` would cost a process. This departs from [settings are tmux options](../decisions/2026-10-04-settings-are-tmux-options.md) for this one rollout switch, as [decided](../decisions/2026-12-29-rust-port.md).

`tmux-agents rust status|enable UNIT...|disable UNIT...|all|none` edits the file and prints what the binary reports as ported.

### Fallback inside the binary

A handler may decline: the unit is not ported yet, or this argv mode of it is not. The binary then runs the old implementation for that one call with `TMUX_AGENTS_RUST_SKIP=1`. `impl.sh` sees the variable, unsets it and continues in bash, so only that call falls back and its children are switched normally. `all` is therefore always safe: it means "everything the binary can do".

This is what lets `tmux-ask` move one mode at a time and lets a Rust `board` keep calling the awk renderer until the renderer is ported.

### Markers and the trace

A task that ports a unit, or one mode of it, adds one file: `rust/ported/<unit>` or `rust/ported/<unit>.<part>`. Its content is the list of suites, one per line, that must pass with that unit on. One file per unit means parallel tasks never edit a shared list.

With `TMUX_AGENTS_RUST_TRACE=FILE` set, the binary appends `unit<TAB>handled|fallback` per call. The suite runner fails a Rust-leg suite whose marker unit never appears as `handled`, so a silent fallback cannot pass as parity.

### Shared state

Both implementations run side by side on one machine for the whole rollout, often inside one command. Rust must therefore read and write the same files in the same formats, take the same locks with the same system call (`flock(2)` on the existing lock files, the `mkdir` lock for missions, with the same timeouts), and keep the same lock order. No task may change an on-disk format.

## Crate layout

A Cargo workspace under `rust/`. Crates are split by what they may touch, which is also what keeps parallel tasks in different files.

| Crate | May touch | Holds |
| --- | --- | --- |
| `ta-core` | nothing outside its arguments | key=value and TSV records, Python-compatible JSON writer, ids and names, settings model, mission records and tasks, config parsers, board model and render, list graph and rows, state machine and work accounting, turn rules, message format, roles, launch command building |
| `ta-store` | files under the state root and mission directories, and the `git` executable for board reads | locks, atomic replace, paths, registry, mailbox, session records, retained messages, notes, shell command records, mission store, board git history and documents, SHA-256 |
| `ta-tmux` | the `tmux` executable | command runner, pane snapshot, options, pane lookup and labels, delivery, lifecycle, spawn, prompt checks |
| `ta-term` | ptys and sockets | terminal emulator, cell widths, pty wrapper, injection, attach |
| `ta-mcp` | stdio | protocol, identity, mail tools, board and mission tools |
| `ta-cli` | everything above | `main.rs`, the unit table, one handler file per unit under `src/cmd/` |

Rules that keep tasks apart:

- The scaffold (T1) creates every module file named in the task list as a stub and declares it in its `lib.rs` or `mod.rs`. Later tasks write only the files they own and never edit a `mod` list, `main.rs`, the unit table or `Cargo.toml`.
- Units ported by several tasks get a directory with one file per task: `cmd/core/{registry,mailbox}.rs`, `cmd/render/{board,small,rows}.rs`, `cmd/ask/{deliver,pending,send}.rs`, `cmd/spawn/{parse,create,resume}.rs`, `cmd/start/{plan,launch}.rs`, `cmd/agents/{chip,picker}.rs`.
- Dependencies are limited to the approved crate list in the [decision](../decisions/2026-12-29-rust-port.md) (replaced on 2026-12-31). `ci/rust.sh` checks `Cargo.lock` against it. Any other crate needs the user's approval first.
- Whether `lexopt` or a hand-written parser splits the arguments, it only splits them. Usage text, error messages and exit statuses are written by hand per command, because they are part of the parity bar and a generating parser would fight it. `clap` waits for T99 after cutover.
- Only `ta-tmux` runs tmux. This is the adapter boundary from the v3 research, kept as a compile-time rule.

## Tests and the parity bar

The bash suites are the specification. They run twice.

- **Bash leg.** Unchanged: four shards on macOS and Ubuntu.
- **Rust leg.** `TMUX_AGENTS_IMPL=rust` makes `tests/helpers/environment.sh` set `TMUX_AGENTS_RUST=all`, strict mode, the trace file and `TMUX_AGENTS_RS` to the release build. `ci/suites.sh` then runs only the suites named in `rust/ported/*`. With both units selected, `list-build` fuses `list` and `render` rows and traces only itself, so a suite named in the `list` or `render.rows` marker also runs with `TMUX_AGENTS_RUST_LEG` set to that unit alone, and that leg's trace must show the unit handled. It started as one shard per OS so macOS runner use followed real coverage (see [unqueued macOS jobs](../decisions/2026-12-03-ci-unqueued-macos.md)); from G4 it runs four shards per OS, split by the `rust` rows of `ci/shards.txt`.
- **Rust checks.** `ci/rust.sh` runs `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test` and the release build. CI runs it on both OSes and hands the binary to the Rust leg. `rust/clippy.toml` bans `println!` and `print!`: command output goes through `out!`, `outln!` or `out::write` in `crates/cli/src/out.rs`, which ends the process as `SIGPIPE` would when the reader has closed (`tests/broken-pipe.sh`).

Rules:

- A task changes a suite only to remove a direct dependency on the implementation (for example a test that runs `python3 -S bin/tmux_agents_board.py` goes through `agents_module`). Assertions do not change. A suite that cannot pass under Rust without changing an assertion is a finding for the interface, not something a worker edits around.
- The nine Python test files import the Python modules. Each port task that replaces such a module rewrites those cases as Rust tests in the same change. The Python file keeps running in the bash leg until cutover.
- Library tasks that cannot switch a unit yet take their cases from the bash suites that will later cover them and write them as Rust tests.
- `release-shots.sh`, `skills.sh`, `install.sh` and `install-guard.sh` test tooling and the installer, not a unit. They stay in the bash leg and no marker names them, apart from the installer cases T4 and T95 add.
- Stub agents and private `tmux -L` sockets only. No real `claude` or `codex`, no rerun loops, no load. The one real-agent run in this plan is the existing pre-release Codex probe at cutover, which release approval covers.
- Workers run their task's suites on macOS in both legs. Ubuntu is checked by CI at each phase gate, once per batch, by a fresh runner.

## Performance budget

The [list build budget](../decisions/2026-10-04-list-build-budget.md) stays a hard rule: one `tmux list-panes -a` snapshot and one read of the session records per build, everything else in memory. `tests/list-budget.sh` must pass unchanged in both legs.

Under Rust the budget tightens, enforced in the same suite when the list and renderer units are both on (T33):

- A list build starts at most 3 processes: the binary, one `tmux list-panes -a`, and one `tmux show-options -g` when settings are not cached. The current limit is 20.
- The pre-fzf path keeps its limit of 3 tools and loads no settings.
- Rows are byte-identical to the bash build on the 2-pane and the 50-pane, 100-record fixtures (`list-budget.sh --before`).
- The median of three builds is no slower than the bash and Python build on the same fixture. The target is half. T33 records both numbers in `docs/design/rust-port/perf.md` with the method from the `tmux-agents-perf` skill, with no load loops.

Two more paths get a one-time before and after sample, recorded the same way: the report hook (`tmux-agent-report` runs on every tool call) and the chip refresh.

## Install and distribution

Until cutover the binary is optional. Nothing breaks without it.

- **Now (T4).** `install.sh` links `bin/impl.sh`, and links `tmux-agents-rs` when a release build exists in the checkout. `--home DIR` sandbox rules apply unchanged. `install.sh` never runs `cargo`.
- **Development.** `cargo build --release` in `rust/`, then the normal install. The toolchain is pinned in `rust/rust-toolchain.toml`.
- **Releases (T95, needs the open distribution decision).** Recommended: the release workflow builds `tmux-agents-rs` for macOS arm64 and x86_64 and Linux x86_64 and arm64, and attaches the archives with SHA-256 sums to the GitHub release. `install.sh` downloads the archive that matches the installed tag and verifies the sum, falls back to `cargo build --release` when a toolchain is present, and otherwise leaves bash in charge during the rollout.
- **After cutover (T96, T97).** `tmux-agents` is the binary and the `tmux-*` names are links to it, selected by `argv[0]`. Command names do not change, so the Claude settings and Codex rules that allow them do not change. Python, Perl and awk leave the requirements. Bash stays for `install.sh`, the tmux configuration and the shell wrappers in `integrations/`.

The release steps in `docs/agents/releasing.md` and the install steps the author follows after a release change at T95, not before.

## Branches and the pool

- `port/rust` is the long-lived integration branch. No worktree keeps it checked out while the pool runs, as in [worker integration](../decisions/2026-12-03-sub-mission-ids-and-integration.md). The planning worktree `../tmux-agents-rust` is detached before the pool starts.
- Six workers (three Claude Opus, three Codex) each own a worktree, `../tmux-agents-rust-w1` to `w6`, and a branch per task, `port/T<n>`, started from the `port/rust` tip at claim time.
- A worker claims a task with the T0 command, does it, runs its acceptance, rebases onto the current tip, integrates with `git update-ref refs/heads/port/rust NEW OLD`, marks the task done and ends its session. A fresh worker takes the next task.
- Interfaces rotate through sub-missions every five helpers as [decided](../decisions/2026-12-02-sub-missions.md). A fresh interface needs no handoff: `tmux-agents mission task list M151` and this document are the whole state.
- `port/rust` is rebased onto `dev` only at a phase gate, when the task list shows nothing claimed. Each passed gate also fast-forwards `dev` to `port/rust`, as [decided](../decisions/2026-12-29-rust-port.md). This is safe because Rust is off by default, and it keeps drift short. T0 lands on `dev` at once.
- From the first such landing, a change on `dev` to a unit that has a marker in `rust/ported/` changes both implementations in the same mission. The Rust leg catches what the tests cover; review catches the rest.

## Phases

There are 67 work tasks and 7 gates. Each phase ends with a gate task: all suites in both legs on both OSes, reviewed, and red becomes a fix task. A task may start before an earlier gate has passed once its own dependencies are done; gates are checkpoints for CI, review and rebasing, not locks on the whole pool.

| Phase | Content | Tasks |
| --- | --- | --- |
| 0 | Claim mechanism, scaffold, switch, CI, install link | T0 to T4, G0 |
| 1 | Pure logic: records, locks, ids, registry, mission state, config, board data | T10 to T13, T16 to T24, G1 |
| 2 | List: graph, renderer (list and board), fused build, budget | T25, T30 to T33, G2 |
| 3 | Messaging, locks and lifecycle: work accounting, turn state, message format, mailbox, delivery, peers, identity, settings, launch, notes | T14, T40 to T50, G3 |
| 4 | CLI entry points, smallest first | T60 to T78, G4 |
| 5 | MCP server | T80, T81, G5 |
| 6 | Pty wrapper, emulator, attach, web board | T85 to T90, G6 |
| 7 | Distribution, default flip, removal of the old code, docs, clap | T95 to T99 |

Phases 1 and 3 are mostly library work behind module units. Phase 4 is where most suites start running against Rust, which is why its tasks are ordered smallest first: `read`, `peek` and `peers` exercise the library on little surface before `ask` and `spawn` do.

## Risks

| Risk | Mitigation |
| --- | --- |
| Drift: `dev` keeps changing bash while the port runs | Short gates, landing each gate on `dev`, the both-implementations rule, the Rust leg in CI |
| Byte parity in output: JSON spacing and escaping, tab and control character cleaning, column widths, wide characters | T10 writes the Python-compatible JSON writer and cleaning helpers once. Version 4.0 uses `unicode-width` for cell widths and tests column positions directly |
| Mixed implementations corrupting shared state | Same formats, same lock files and calls, same lock order; no format changes during the port |
| Most historical bugs were tmux and agent CLI behaviour, which Rust does not prevent | Port behaviour literally, quirks included; the suites carry those lessons; no clean-ups |
| Library phases have no bash suite until an entry point switches | Module units and argv modes switch early; Rust tests are transcribed from the suites; smallest commands first |
| A silent fallback passes as parity | The trace check and strict mode in the Rust leg |
| macOS runner time doubles | The Rust leg runs only suites named by markers; the bash leg is dropped at cutover |
| Task too large for one session | Size cap in the task list; a worker that finds its task too big releases it with a note and the interface splits it |
| bash 3.2 breakage in the remaining bash | `impl.sh` and every touched script stay within the existing guards in `ci/static.sh` |
| Unicode width differs from Python 3.9 tables | In 4.0 the list and terminal count each Unicode scalar with `unicode-width` (M165 S9c). For example, 🖥 (U+1F5A5) takes one cell and ☰ (U+2630) takes two. Emoji sequences can still differ from a terminal that measures whole grapheme clusters. |

## Decisions

The user settled five of the six choices this plan raised. They are recorded in [Port tmux-agents to Rust](../decisions/2026-12-29-rust-port.md): the `mission task` command shape, the environment and config file switch, the dependency policy (since replaced by an approved crate list), landing on `dev` at each gate, and porting the web board server.

One stays open:

- **Distribution.** Default until decided: prebuilt binaries on GitHub releases with checksums, `cargo build` as fallback. Alternative: build from source only, which makes a Rust toolchain a user requirement. Needed by T95, not before.
