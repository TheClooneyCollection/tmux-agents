# T5d: Size cleanup: `core/src/config/sequence.rs`

- Phase: 1 pure logic
- Depends on: T5
- Size: M
- Switches: none

## Goal

Bring `rust/crates/core/src/config/sequence.rs` within the size limits without behaviour change (file 681 code lines (limit 300); fns over 50: compare 87, live_windows 60, snapshot 137, windows 58), then lower `rust/size-baseline.txt` with `python3 ci/rust_sizes.py update`.

## Write

- `rust/crates/core/src/config/sequence.rs`
- `rust/crates/core/src/config/sequence/compare.rs`
- `rust/crates/core/src/config/sequence/diff.rs`
- `rust/crates/core/src/config/sequence/snapshot.rs`
- `rust/size-baseline.txt`

## Acceptance

- `/bin/bash ci/rust.sh` passes, including the size check.
- The baseline loses this file's entries; no allow or expect attributes.

## Notes

One of the cleanup tasks T5 added for the violators it found. A new module file needed the interface's OK for the `mod` list. Done in 44882d4.

Rules for every task: [task rules](README.md#rules-for-every-task). Plan: [Rust port](../../rust-port.md).
