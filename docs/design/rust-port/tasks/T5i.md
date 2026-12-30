# T5i: Size cleanup: `core/src/config/projects.rs`

- Phase: 1 pure logic
- Depends on: T5
- Size: S
- Switches: none

## Goal

Bring `rust/crates/core/src/config/projects.rs` within the size limits without behaviour change (file 439 code lines (limit 300); fns over 50: edit 94, parse_projects 63, words 53), then lower `rust/size-baseline.txt` with `python3 ci/rust_sizes.py update`.

## Write

- `rust/crates/core/src/config/projects.rs`
- `rust/crates/core/src/config/projects/edit.rs`
- `rust/crates/core/src/config/projects/parse.rs`
- `rust/size-baseline.txt`

## Acceptance

- `/bin/bash ci/rust.sh` passes, including the size check.
- The baseline loses this file's entries; no allow or expect attributes.

## Notes

One of the cleanup tasks T5 added for the violators it found. A new module file needed the interface's OK for the `mod` list. Done in 8b32926.

Rules for every task: [task rules](README.md#rules-for-every-task). Plan: [Rust port](../../rust-port.md).
