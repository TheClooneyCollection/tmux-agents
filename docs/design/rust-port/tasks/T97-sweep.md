# T97 sweep: bash still on the Rust runtime path

Inventory from the G6 gate review at 37bb24d (M151). Each task below ports the listed bash (`lib.sh` bodies, `Shell` helpers, python3 and perl calls) to Rust. Rules: [task rules](README.md#rules-for-every-task). No behaviour change; where a unit declines without TMUX, keep that fallback until T97p.

Read first: this file, the files listed for your task, `rust/crates/cli/src/adapters.rs` and `rust/crates/cli/src/turn_state.rs` (shared helpers already native).

## Tasks

- **T97i (L), ask unit:** `cmd/ask/deliver.rs`, `ask/send.rs`, `ask/send/locked.rs`, `ask/send/post.rs` (perl and bash bodies), `ask/pending.rs`, `tmux/src/deliver.rs`.
- **T97j (L), command bodies:** `cmd/role.rs`, `cmd/chain_config.rs`, `cmd/rename.rs`, `cmd/status.rs`, `cmd/status/overview.rs`, `cmd/open.rs`, `cmd/peek.rs`, `cmd/shell.rs`.
- **T97k (L), spawn and start leftovers:** `spawn/run.rs` (ensure_agent_id, agent_start_work, agent_restore_work, turn_message_delivered, mission_directory, PRELUDE), `spawn/run/finish.rs`, `spawn/create/{native,native/records,pane,profile,shell}.rs`, `spawn/resume/reopen.rs`, `start/launch.rs`, `launch/{window,shell,host}.rs` (host.rs always-bash parts).
- **T97l (M), agents UI:** `agents/chip.rs`, `chip/display.rs`, `picker.rs`, `picker/{preview,actions}.rs`, `claim.rs`; drop `require_python3` where the command is Rust.
- **T97m (M), shared adapters:** `adapters.rs` Native host (registry get, ensure_agent_ids, pane_name_kind, agent_name_by_id, sleep), `turn_state.rs:114`, `cmd/board_ui.rs`, `cmd/peers.rs`, `cmd/chain_profile.rs:33`, `cmd/startup.rs`; merge the four `_agent_work` fallback copies (turn_state.rs, startup.rs, start/launch/host.rs, adapters.rs) into one; remove `spawn/create/native.rs` and `connect/target.rs` duplicate helpers.
- **T97n (M), other interpreters:** python3 in `cmd/list_build.rs:83` and `fallback.rs:47`; perl in `core/migrate.rs:254`; bash in `core/migrate.rs:467`, `board/output.rs:91`, `connect.rs:159`, `connect/form.rs:110`.
- **T97o (M), plain no-TMUX mode:** a `Tmux::plain()` (bare `tmux`, default server) in `ta_tmux`, used by every unit that declines without TMUX (peers, role, rename, status, open, dismiss, peek, work, disconnect, startup, spawn, shell, report) and by `start/launch/host.rs` and `chain_profile/main.rs`; replace `Tmux::named("default")` in `cmd/mission.rs:112`. Adds the mode and moves callers; the bash fallbacks stay until T97p.
- **T97p (M), drop the no-TMUX fallbacks:** needs T97o and T97i to T97n. Remove the remaining bash declines and fallbacks.
- **T97q (M), race-injecting suites:** rewrite the failure injection in `tests/chain-snapshot.sh` (PYRACES claim mode) and `tests/chain-target.sh` (identity arriving late) to the tmux PATH stub technique used in T97e2, no assertion change, no `lib.sh` sourcing in the hooks; then port `format_given_name` (`start/launch/claim.rs:110`) and `ensure_agent_ids; migrate_turn_state` (`claim.rs:265`) natively.

## Done when

`grep` finds no `lib.sh`, `bash -c`, python3 or perl call in `rust/crates` on a TMUX-set path, apart from tasks that name a remaining item with a reason in M151. Every suite in the units you touched passes in the Rust leg, one at a time.
