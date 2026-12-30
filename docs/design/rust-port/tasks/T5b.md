# T5b: Size cleanup: `core/src/launch.rs`

- Phase: 1 pure logic
- Depends on: T5
- Size: M
- Switches: none

## Goal

Bring `rust/crates/core/src/launch.rs` within the size limits without behaviour change (file 792 code lines (limit 300); fns over 50: build_agent_command 188, pane_agent_command 61), then lower `rust/size-baseline.txt` with `python3 ci/rust_sizes.py update`.

## Write

- `rust/crates/core/src/launch.rs`
- `rust/crates/core/src/launch/claude.rs`
- `rust/crates/core/src/launch/codex.rs`
- `rust/crates/core/src/launch/command.rs`
- `rust/crates/core/src/launch/env.rs`
- `rust/crates/core/src/launch/mcp.rs`
- `rust/crates/core/src/launch/pane.rs`
- `rust/size-baseline.txt`

## Acceptance

- `/bin/bash ci/rust.sh` passes, including the size check.
- The baseline loses this file's entries; no allow or expect attributes.

## Notes

One of the cleanup tasks T5 added for the violators it found. A new module file needed the interface's OK for the `mod` list. Done in 5a5859e.

Rules for every task: [task rules](README.md#rules-for-every-task). Plan: [Rust port](../../rust-port.md).
