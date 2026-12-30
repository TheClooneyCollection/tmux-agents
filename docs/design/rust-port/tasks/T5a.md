# T5a: Size cleanup: `core/src/board/model.rs`

- Phase: 1 pure logic
- Depends on: T5
- Size: M
- Switches: none

## Goal

Bring `rust/crates/core/src/board/model.rs` within the size limits without behaviour change (file 855 code lines (limit 300); fns over 50: enrich 58, hidden_locations 53, records 114, web_view 70), then lower `rust/size-baseline.txt` with `python3 ci/rust_sizes.py update`.

## Write

- `rust/crates/core/src/board/model.rs`
- `rust/crates/core/src/board/model/agents.rs`
- `rust/crates/core/src/board/model/docs.rs`
- `rust/crates/core/src/board/model/hidden.rs`
- `rust/crates/core/src/board/model/python.rs`
- `rust/crates/core/src/board/model/records.rs`
- `rust/crates/core/src/board/model/value.rs`
- `rust/crates/core/src/board/model/web.rs`
- `rust/size-baseline.txt`

## Acceptance

- `/bin/bash ci/rust.sh` passes, including the size check.
- The baseline loses this file's entries; no allow or expect attributes.

## Notes

One of the cleanup tasks T5 added for the violators it found. A new module file needed the interface's OK for the `mod` list. Done in 6488d2e.

Rules for every task: [task rules](README.md#rules-for-every-task). Plan: [Rust port](../../rust-port.md).
