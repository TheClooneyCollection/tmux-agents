# T5n: Size cleanup: `cli/src/cmd/core/registry.rs`

- Phase: 1 pure logic
- Depends on: T5
- Size: S
- Switches: none

## Goal

Bring `rust/crates/cli/src/cmd/core/registry.rs` within the size limits without behaviour change (file 332 code lines (limit 300); fns over 50: registry_cli 69, wrapper_peers 78), then lower `rust/size-baseline.txt` with `python3 ci/rust_sizes.py update`.

## Write

- `rust/crates/cli/src/cmd/core/registry.rs`
- `rust/crates/cli/src/cmd/core/registry/peers.rs`
- `rust/size-baseline.txt`

## Acceptance

- `/bin/bash ci/rust.sh` passes, including the size check.
- The baseline loses this file's entries; no allow or expect attributes.

## Notes

One of the cleanup tasks T5 added for the violators it found. A new module file needed the interface's OK for the `mod` list. Done in 83c81ac.

Rules for every task: [task rules](README.md#rules-for-every-task). Plan: [Rust port](../../rust-port.md).
