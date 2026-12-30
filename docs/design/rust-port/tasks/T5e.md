# T5e: Size cleanup: `store/src/registry.rs`

- Phase: 1 pure logic
- Depends on: T5
- Size: M
- Switches: none

## Goal

Bring `rust/crates/store/src/registry.rs` within the size limits without behaviour change (file 608 code lines (limit 300); fns over 50: reconcile 52, snapshot 87), then lower `rust/size-baseline.txt` with `python3 ci/rust_sizes.py update`.

## Write

- `rust/crates/store/src/registry.rs`
- `rust/crates/store/src/registry/rows.rs`
- `rust/crates/store/src/registry/snapshot.rs`
- `rust/crates/store/src/registry/value.rs`
- `rust/size-baseline.txt`

## Acceptance

- `/bin/bash ci/rust.sh` passes, including the size check.
- The baseline loses this file's entries; no allow or expect attributes.

## Notes

One of the cleanup tasks T5 added for the violators it found. A new module file needed the interface's OK for the `mod` list. Done in 4cd25d9.

Rules for every task: [task rules](README.md#rules-for-every-task). Plan: [Rust port](../../rust-port.md).
