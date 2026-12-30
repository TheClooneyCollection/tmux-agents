# T5l: Size cleanup: `core/src/state.rs`

- Phase: 1 pure logic
- Depends on: T5
- Size: S
- Switches: none

## Goal

Bring `rust/crates/core/src/state.rs` within the size limits without behaviour change (file 400 code lines (limit 300); fns over 50: apply 157), then lower `rust/size-baseline.txt` with `python3 ci/rust_sizes.py update`.

## Write

- `rust/crates/core/src/state.rs`
- `rust/crates/core/src/state/apply.rs`
- `rust/size-baseline.txt`

## Acceptance

- `/bin/bash ci/rust.sh` passes, including the size check.
- The baseline loses this file's entries; no allow or expect attributes.

## Notes

One of the cleanup tasks T5 added for the violators it found. A new module file needed the interface's OK for the `mod` list. Done in ece9ed3.

Rules for every task: [task rules](README.md#rules-for-every-task). Plan: [Rust port](../../rust-port.md).
