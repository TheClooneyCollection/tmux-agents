# T5s: Size cleanup: `cli/src/cmd/render/small.rs`

- Phase: 1 pure logic
- Depends on: T5
- Size: S
- Switches: none

## Goal

Bring `rust/crates/cli/src/cmd/render/small.rs` within the size limits without behaviour change (fns over 50: preview_header 64), then lower `rust/size-baseline.txt` with `python3 ci/rust_sizes.py update`.

## Write

- `rust/crates/cli/src/cmd/render/small.rs`
- `rust/size-baseline.txt`

## Acceptance

- `/bin/bash ci/rust.sh` passes, including the size check.
- The baseline loses this file's entries; no allow or expect attributes.

## Notes

One of the cleanup tasks T5 added for the violators it found. A new module file needed the interface's OK for the `mod` list. Done in 3976335.

Rules for every task: [task rules](README.md#rules-for-every-task). Plan: [Rust port](../../rust-port.md).
