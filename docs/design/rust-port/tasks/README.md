# Rust port tasks

Tasks for the [Rust port](../../rust-port.md) (M151). One file per task. 120 tasks: 113 work tasks and 7 phase gates.

## How to take a task

1. Claim: `tmux-agents mission task claim M151 --next --from ME`, or name a task. The command prints the task file. Until T0 is installed, the interface assigns T0, T1 and T2 by hand.
2. Read the task file, then only what it lists under "Read first".
3. Work in your own worktree on branch `port/T<n>`, started from the `port/rust` tip.
4. Run the acceptance commands. All of them must pass.
5. Rebase onto the current `port/rust` tip, rerun what the rebase touched, and integrate with `git update-ref refs/heads/port/rust NEW OLD`.
6. `tmux-agents mission task done M151 T<n> "summary" --from ME`, report to your interface, end the session.

If you cannot finish, `tmux-agents mission task release M151 T<n> "why" --from ME` and say what you learned. If the task is too big for one session, release it and ask the interface to split it. Do not start a second task in the same session.

## Rules for every task

- **No behaviour change.** Same arguments, output bytes, exit statuses, files, locks and lock order as the code being ported, quirks included. A bug you find goes to the interface; it is fixed in bash on `dev` first.
- **Dependencies.** Only the standard library and `libc`. The [decision](../../../decisions/2026-12-29-rust-port.md) also allows `lexopt`, but the port did not adopt it: commands split arguments with hand-written parsers. Write help text, error messages and exit statuses by hand so they match bash byte for byte. Do not add `clap` or any other crate; `clap` waits for T99 after cutover, and the user approves any other crate one at a time.
- **Own files only.** Write only what the task lists under "Write". Never edit `Cargo.toml`, `Cargo.lock`, `main.rs`, the unit table, a `mod` list, or another task's files. If you need one of them changed, ask the interface.
- **Suites are the bar.** Change a suite only to remove a direct call into the old implementation, never an assertion. A suite you cannot pass without changing an assertion is a finding to report.
- **Both legs.** A parity suite passes without `TMUX_AGENTS_IMPL` (bash) and with `TMUX_AGENTS_IMPL=rust`. The Rust leg needs `cargo build --release --features test-units` in `rust/` first.
- **Cargo.** Run `cargo` only from `rust/` or through `ci/rust.sh`; both use the test runner in `rust/.cargo/config.toml` (`ci/rust-test-runner.sh`), which keeps tests off the user's tmux server.
- **Markers.** A task that switches a unit adds its `rust/ported/` file listing the suites that prove it. One suite name per line.
- **Stubs only.** Private `tmux -L <name>` sockets, stub `claude` and `codex` through `TMUX_SPAWN_BIN`, never the user's tmux server, never a real agent run. Run suites with `</dev/null`. The binary runs its own commands (`tmux-ask`, `tmux-spawn`, `tmux-agents-project-config` and the rest) as itself; to stub one, put an executable of that name in a directory and set `TMUX_AGENTS_STUB_DIR` to it (`ta_core::exe::STUB_DIR`). Shell lines the binary hands to tmux carry the setting along.
- **No loops, no load.** A flaky test is diagnosed from its output and the code. Wait on explicit conditions, never on added sleeps.
- **Bash that remains** targets bash 3.2 and passes `ci/static.sh`.
- **Docs** have no em dashes; run `python3 ci/docs.py` after touching any Markdown. A README change updates `README.zh-CN.md` in the same commit.
- **Commits** use `feat:`, `fix:`, `docs:`, `test:` or `chore:`, one straight history, no merge commits.
- **Sizes.** S is up to about 250 source lines ported, M up to about 450, L up to about 650. Nothing is larger than L.
- **Size limits.** A function has at most 50 lines (`clippy::too_many_lines`, threshold in `rust/clippy.toml`). A non-test `.rs` file has at most 300 code lines; blank lines, comment-only lines and an inline `#[cfg(test)]` module do not count. Test code is an inline `#[cfg(test)]` module, a file its parent declares behind `#[cfg(test)]` (`#[cfg(test)] mod tests;`), or a file in a crate's `tests/` directory; a file named `tests.rs` without that declaration counts. A non-test line over 160 columns fails unless its code outside string literals, after a leading `const` or `static` head, is at most 16 characters: rustfmt leaves such a statement unformatted, so it would count as one line. Give the literal its own line, split it with a backslash continuation, or hoist it into a `const`. `ci/rust.sh` checks both against `rust/size-baseline.txt`, which lists the violators from before the limits and may only shrink: a new or grown violator fails. When you shrink one, run `python3 ci/rust_sizes.py update` from `rust/` with the clippy command in `ci/rust.sh` piped in, and commit the lower baseline. Split code instead of adding to the baseline. Approved exceptions live in `rust/size-allow.txt` with a maximum and a reason; a listed item passes up to its maximum. Workers never add entries: a lead proposes one to main. Any `allow` or `expect` attribute in `rust/`, `cfg_attr` forms and test code included, fails CI.

## Who can start

- At once, in parallel: **T0**, **T1**, **T2**. They touch disjoint files: the mission module, `rust/`, and the bash entry points.
- After T1: T10, T11, T12, T16 (four in parallel), and T3 and T4 once T2 is also done.
- From there the "Depends on" column decides. Phases 1 and 3 keep six workers busy; phase 2 is narrower (T31 and T30 first).

Gates (G0 to G6) are run by the interface with a fresh runner, not claimed by pool workers. A task may start before an earlier phase's gate has passed once its own dependencies are done.

## Tasks

| ID | Title | Phase | Depends on | Size | Switches |
| --- | --- | --- | --- | --- | --- |
| [T0](T0.md) | Mission tasks: claim, done, release | 0 | none | M | none (a tmux-agents feature, built in the current Python) |
| [T1](T1.md) | Workspace scaffold and unit table | 0 | none | M | none |
| [T2](T2.md) | Switch shim and module call routing | 0 | none | M | none (adds the switch; nothing selected by default) |
| [T2a](T2a.md) | Rust leg passes hermetic-env.sh | 0 | T2 | S | none |
| [T3](T3.md) | CI: Rust checks and the Rust suite leg | 0 | T1, T2 | M | none |
| [T3a](T3a.md) | Keep Rust tests off the user's tmux server | 0 | T1 | S | none |
| [T4](T4.md) | Install links a local build | 0 | T1, T2 | S | none |
| [T6](T6.md) | Docs: lexopt exception and clap plan | 0 | none | S | none |
| [G0](G0.md) | Gate: phase 0 | 0 | T0, T1, T2, T3, T4 | S | none |
| [T10](T10.md) | Record primitives: key=value, TSV, JSON, cleaning | 1 | T1 | M | none |
| [T11](T11.md) | Locks, atomic replace and state paths | 1 | T1 | M | none |
| [T11a](T11a.md) | Lock interop test flake: CLOEXEC lock fds | 1 | T11 | S | none |
| [T11b](T11b.md) | Lock interop test flake: WouldBlock after T11a | 1 | T11a | S | none |
| [T12](T12.md) | IDs and names | 1 | T1 | S | none |
| [T13](T13.md) | Registry: records, reconcile, snapshot | 1 | T10, T11, T16, T2 | M | `core` registry actions |
| [T16](T16.md) | tmux command runner and pane snapshot | 1 | T1 | S | none |
| [T16a](T16a.md) | Call tmux exactly as bash does | 1 | T16 | S | none |
| [T17](T17.md) | Mission records, tasks and CLI | 1 | T0, T10, T11, T2 | L | `mission` except `send` |
| [T18](T18.md) | Mission send and sub-missions | 1 | T17 | M | `mission send` |
| [T19](T19.md) | Config: project rows | 1 | T10 | M | none |
| [T20](T20.md) | Config: main sequence snapshot and diff | 1 | T10, T16, T19 | M | none |
| [T21](T21.md) | Config: profiles, chain parse, unit switch | 1 | T11, T19, T20, T2 | M | `config` |
| [T22](T22.md) | Board: git history and documents | 1 | T10, T11 | S | none |
| [T22a](T22a.md) | Share board git atomic replace and SHA-256 in ta-store | 1 | T22 | S | none |
| [T23](T23.md) | Board: model | 1 | T13, T17, T22 | M | none |
| [T24](T24.md) | Board: snapshot, JSON and unit switch | 1 | T23, T2 | L | `board` |
| [T5](T5.md) | Size limits in CI with a shrink-only baseline | 1 | T3 | M | none |
| [T5a](T5a.md) | Size cleanup: `core/src/board/model.rs` | 1 | T5 | M | none |
| [T5b](T5b.md) | Size cleanup: `core/src/launch.rs` | 1 | T5 | M | none |
| [T5c](T5c.md) | Size cleanup: `core/src/board/render.rs` | 1 | T5 | M | none |
| [T5d](T5d.md) | Size cleanup: `core/src/config/sequence.rs` | 1 | T5 | M | none |
| [T5e](T5e.md) | Size cleanup: `store/src/registry.rs` | 1 | T5 | M | none |
| [T5f](T5f.md) | Size cleanup: `store/src/board_git.rs` | 1 | T5 | S | none |
| [T5g](T5g.md) | Size cleanup: `core/src/mission/tasks.rs` | 1 | T5 | S | none |
| [T5h](T5h.md) | Size cleanup: `store/src/mailbox.rs` | 1 | T5 | S | none |
| [T5i](T5i.md) | Size cleanup: `core/src/config/projects.rs` | 1 | T5 | S | none |
| [T5j](T5j.md) | Size cleanup: `core/src/turn.rs` | 1 | T5 | S | none |
| [T5k](T5k.md) | Size cleanup: `cli/src/cmd/config.rs` | 1 | T5 | S | none |
| [T5l](T5l.md) | Size cleanup: `core/src/state.rs` | 1 | T5 | S | none |
| [T5m](T5m.md) | Size cleanup: `store/src/mission_store.rs` | 1 | T5 | S | none |
| [T5n](T5n.md) | Size cleanup: `cli/src/cmd/core/registry.rs` | 1 | T5 | S | none |
| [T5o](T5o.md) | Size cleanup: `cli/src/cmd/shell_history.rs` | 1 | T5 | S | none |
| [T5p](T5p.md) | Size cleanup: `cli/src/cmd/shell_run.rs` | 1 | T5 | S | none |
| [T5q](T5q.md) | Size cleanup: `cli/src/cmd/ask_parse.rs` | 1 | T5 | S | none |
| [T5r](T5r.md) | Size cleanup: `cli/src/cmd/mission.rs` | 1 | T5 | S | none |
| [T5s](T5s.md) | Size cleanup: `cli/src/cmd/render/small.rs` | 1 | T5 | S | none |
| [T5t](T5t.md) | Size cleanup: `cli/src/cmd/work.rs` | 1 | T5 | S | none |
| [T5u](T5u.md) | Size cleanup: `core/src/config/chain.rs` | 1 | T5 | S | none |
| [T5v](T5v.md) | Size cleanup: `core/src/json.rs` | 1 | T5 | S | none |
| [T5w](T5w.md) | Size cleanup: `core/src/list/width.rs` | 1 | T5 | S | none |
| [T5x](T5x.md) | Size cleanup: `core/src/message.rs` | 1 | T5 | S | none |
| [T5y](T5y.md) | Size cleanup: `core/src/mission/cli.rs` | 1 | T5 | S | none |
| [T5z](T5z.md) | Size cleanup: `core/src/roles.rs` | 1 | T5 | S | none |
| [T5aa](T5aa.md) | Size cleanup: `store/src/sha256.rs` | 1 | T5 | S | none |
| [T5ab](T5ab.md) | Size cleanup: `tmux/src/prompt.rs` | 1 | T5 | S | none |
| [T5ac](T5ac.md) | Size cleanup: `tmux/src/snapshot.rs` | 1 | T5 | S | none |
| [T7](T7.md) | Docs: lexopt wording and added task rows | 1 | T6 | S | none |
| [G1](G1.md) | Gate: phase 1 | 1 | T13, T18, T21, T24 | S | none |
| [T25](T25.md) | Board: terminal renderer | 2 | T10, T31, T2 | M | `render` board mode |
| [T30](T30.md) | List: records and graph | 2 | T10, T13, T2 | M | `list` |
| [T31](T31.md) | Renderer: width toolkit, preview and chip modes | 2 | T10, T2 | M | `render` preview and chip modes |
| [T32](T32.md) | Renderer: list rows | 2 | T31 | L | `render` rows mode |
| [T33](T33.md) | List: fused build, budget and measurements | 2 | T30, T32 | M | `list` fused with `render` |
| [G2](G2.md) | Gate: phase 2 | 2 | T25, T33, G1 | S | none |
| [T14](T14.md) | Mailbox: publish, transitions, pending, migration | 3 | T10, T11, T13, T2 | M | `core` mailbox actions |
| [T14a](T14a.md) | Mailbox migration lock test flake | 3 | T14 | S | none |
| [T40](T40.md) | Work accounting and state transitions | 3 | T10, T11, T16, T2 | L | `work` |
| [T41](T41.md) | Turn state rules | 3 | T10 | S | none |
| [T42](T42.md) | Message format, ask arguments, retained messages | 3 | T10, T11, T12, T2 | M | `ask-parse` |
| [T42a](T42a.md) | ask-parse marker suites reach the Rust path | 3 | T42, T3 | S | none |
| [T42b](T42b.md) | Register ask-parse.sh in CI shards | 3 | T42a | S | none |
| [T43](T43.md) | Ask: delivery worker and kick | 3 | T14, T40, T42 | L | `ask` modes `--deliver` and `--kick` |
| [T44](T44.md) | Ask: pending, retry and bounce | 3 | T43 | M | `ask` modes `--pending` and `--retry` |
| [T45](T45.md) | Pane lookup, peers and labels | 3 | T12, T13, T16 | M | none |
| [T46](T46.md) | Identity and state migrations | 3 | T11, T40, T45 | M | none |
| [T46a](T46a.md) | Identity crash-recovery test flake | 3 | T46 | S | none |
| [T47](T47.md) | Settings, chain roles and Codex homes | 3 | T10, T16 | M | none |
| [T48](T48.md) | Launch command building and prompt checks | 3 | T12, T47 | L | none |
| [T49](T49.md) | Lifecycle: close, subtree, rename, sweep, shell records | 3 | T40, T45 | M | none |
| [T50](T50.md) | Notes | 3 | T10, T11, T13, T2 | M | `notes` |
| [G3](G3.md) | Gate: phase 3 | 3 | T14, T41, T44, T46, T48, T49, T50, G2 | S | none |
| [T60](T60.md) | Commands: read, peek, peers | 4 | T42, T45, T2 | S | `read`, `peek`, `peers` |
| [T61](T61.md) | Commands: rename, disconnect, role | 4 | T47, T49 | S | `rename`, `disconnect`, `role` |
| [T61a](T61a.md) | Cover tmux-disconnect in the Rust leg | 4 | T61 | S | none |
| [T62](T62.md) | Command: connect | 4 | T45, T47, T2 | M | `connect` |
| [T63](T63.md) | Commands: dismiss, open | 4 | T49 | M | `dismiss`, `open` |
| [T64](T64.md) | Command: report | 4 | T40, T41, T47, T50 | M | `report` |
| [T65](T65.md) | Ask: send path | 4 | T43, T44, T45, T47 | M | `ask` (all modes) |
| [T65a](T65a.md) | Ask: remaining modes in Rust | 4 | T65 | M | none |
| [T66](T66.md) | Spawn: arguments, names, profiles | 4 | T12, T47, T48 | M | none |
| [T67](T67.md) | Spawn: create path | 4 | T40, T45, T66 | L | `spawn` except `--resume` |
| [T68](T68.md) | Spawn: resume | 4 | T44, T67 | M | `spawn --resume` |
| [T69](T69.md) | Start: plan and checks | 4 | T47, T48 | M | none |
| [T70](T70.md) | Start: launch | 4 | T45, T69, T2 | M | `start` |
| [T71](T71.md) | Commands: status, ci | 4 | T45, T47, T2 | S | `status`, `ci` |
| [T72](T72.md) | Commands: shell, shell-run, shell-history | 4 | T47, T49 | M | `shell`, `shell-run`, `shell-history` |
| [T73](T73.md) | Commands: chain and chain resume | 4 | T48, T70 | M | `chain` |
| [T74](T74.md) | Commands: chain-config, chain-profile | 4 | T21, T47, T2 | M | `chain-config`, `chain-profile` |
| [T75](T75.md) | Commands: main-sequence, projects, project-sync | 4 | T21, T70 | M | `main-sequence`, `project-sync` |
| [T76](T76.md) | Command: board terminal UI | 4 | T24, T25 | M | `board-ui` |
| [T77](T77.md) | Agents: dispatcher, status line, chip | 4 | T33, T47, T49 | M | `agents` except the picker |
| [T78](T78.md) | Agents: picker | 4 | T63, T77 | M | `agents` |
| [G4](G4.md) | Gate: phase 4 | 4 | T60, T61, T62, T64, T65, T68, T71, T72, T73, T74, T75, T76, T78, G3 | S | none |
| [T80](T80.md) | MCP: protocol, identity, mail tools | 5 | T14, T45 | M | `mcp` base tools |
| [T81](T81.md) | MCP: board, mission, status, notes tools and ask hand-off | 5 | T17, T24, T50, T80 | M | `mcp` |
| [G5](G5.md) | Gate: phase 5 | 5 | T81, G4 | S | none |
| [T85](T85.md) | Terminal emulator | 6 | T31 | L | none |
| [T85a](T85a.md) | Static: mypy error in agents_terminal.py | 6 | T85 | S | none |
| [T86](T86.md) | Pty wrapper: run and registration | 6 | T13, T85 | L | none |
| [T87](T87.md) | Pty wrapper: injection, queries, snapshots | 6 | T14, T86, T2 | M | `run` |
| [T88](T88.md) | Attach | 6 | T87, T2 | S | `attach` |
| [T89](T89.md) | Web board: server and snapshot cache | 6 | T24 | M | none |
| [T90](T90.md) | Web board: pages, documents, unit switch | 6 | T89 | L | `board-serve` |
| [T90a](T90a.md) | Sync the Rust board page with dev M163 | 6 | none | S | none |
| [G6](G6.md) | Gate: phase 6 | 6 | T88, T90, G5 | S | none |
| [T95](T95.md) | Release binaries and installer download | 7 | G6 | M | none |
| [T96](T96.md) | Flip the default to Rust | 7 | T95 | S | all units on by default |
| [T97](T97.md) | Remove the old implementations | 7 | T96 | M | none (removes the switch) |
| [T98](T98.md) | Documentation after cutover | 7 | T97 | M | none |
| [T99](T99.md) | Argument parsing with clap | 7 | T97 | L | none |
