# T5k: Size cleanup: `cli/src/cmd/config.rs`

- Phase: 1 pure logic
- Depends on: T5
- Size: S
- Switches: none

## Goal

Bring `rust/crates/cli/src/cmd/config.rs` within the size limits without behaviour change (file 406 code lines (limit 300); fns over 50: catalog 55, project 87, transaction 113), then lower `rust/size-baseline.txt` with `python3 ci/rust_sizes.py update`.

## Write

- `rust/crates/cli/src/cmd/config.rs`
- `rust/crates/cli/src/cmd/config/catalog.rs`
- `rust/crates/cli/src/cmd/config/project.rs`
- `rust/size-baseline.txt`

## Acceptance

- `/bin/bash ci/rust.sh` passes, including the size check.
- The baseline loses this file's entries; no allow or expect attributes.

## Notes

One of the cleanup tasks T5 added for the violators it found. A new module file needed the interface's OK for the `mod` list. Done in 9705da0.

Rules for every task: [task rules](README.md#rules-for-every-task). Plan: [Rust port](../../rust-port.md).
