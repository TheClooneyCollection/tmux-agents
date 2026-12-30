# T5f: Size cleanup: `store/src/board_git.rs`

- Phase: 1 pure logic
- Depends on: T5
- Size: S
- Switches: none

## Goal

Bring `rust/crates/store/src/board_git.rs` within the size limits without behaviour change (file 520 code lines (limit 300); fns over 50: history 96), then lower `rust/size-baseline.txt` with `python3 ci/rust_sizes.py update`.

## Write

- `rust/crates/store/src/board_git.rs`
- `rust/crates/store/src/board_git/paths.rs`
- `rust/crates/store/src/board_git/process.rs`
- `rust/crates/store/src/board_git/record.rs`
- `rust/size-baseline.txt`

## Acceptance

- `/bin/bash ci/rust.sh` passes, including the size check.
- The baseline loses this file's entries; no allow or expect attributes.

## Notes

One of the cleanup tasks T5 added for the violators it found. A new module file needed the interface's OK for the `mod` list. Done in 2410fb9.

Rules for every task: [task rules](README.md#rules-for-every-task). Plan: [Rust port](../../rust-port.md).
