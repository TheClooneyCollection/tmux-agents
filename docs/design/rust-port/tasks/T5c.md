# T5c: Size cleanup: `core/src/board/render.rs`

- Phase: 1 pure logic
- Depends on: T5
- Size: M
- Switches: none

## Goal

Bring `rust/crates/core/src/board/render.rs` within the size limits without behaviour change (file 731 code lines (limit 300)), then lower `rust/size-baseline.txt` with `python3 ci/rust_sizes.py update`.

## Write

- `rust/crates/core/src/board/render.rs`
- `rust/crates/core/src/board/render/awk.rs`
- `rust/crates/core/src/board/render/mission.rs`
- `rust/crates/core/src/board/render/parse.rs`
- `rust/crates/core/src/board/render/printer.rs`
- `rust/crates/core/src/board/render/tree.rs`
- `rust/size-baseline.txt`

## Acceptance

- `/bin/bash ci/rust.sh` passes, including the size check.
- The baseline loses this file's entries; no allow or expect attributes.

## Notes

One of the cleanup tasks T5 added for the violators it found. A new module file needed the interface's OK for the `mod` list. Done in 3635f40.

Rules for every task: [task rules](README.md#rules-for-every-task). Plan: [Rust port](../../rust-port.md).
