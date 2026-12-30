# T5h: Size cleanup: `store/src/mailbox.rs`

- Phase: 1 pure logic
- Depends on: T5
- Size: S
- Switches: none

## Goal

Bring `rust/crates/store/src/mailbox.rs` within the size limits without behaviour change (file 460 code lines (limit 300); fns over 50: migrate_one 84, pending 77, transition 73, wake 53), then lower `rust/size-baseline.txt` with `python3 ci/rust_sizes.py update`.

## Write

- `rust/crates/store/src/mailbox.rs`
- `rust/crates/store/src/mailbox/inbox.rs`
- `rust/crates/store/src/mailbox/migrate.rs`
- `rust/crates/store/src/mailbox/socket.rs`
- `rust/size-baseline.txt`

## Acceptance

- `/bin/bash ci/rust.sh` passes, including the size check.
- The baseline loses this file's entries; no allow or expect attributes.

## Notes

One of the cleanup tasks T5 added for the violators it found. A new module file needed the interface's OK for the `mod` list. Done in b248617.

Rules for every task: [task rules](README.md#rules-for-every-task). Plan: [Rust port](../../rust-port.md).
