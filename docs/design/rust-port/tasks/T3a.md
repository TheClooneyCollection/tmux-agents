# T3a: Keep Rust tests off the user's tmux server

- Phase: 0 foundations
- Depends on: T1
- Size: S
- Switches: none

## Goal

Safety: Rust tests and ci/rust.sh must never reach the user's tmux server. Clear TMUX and TMUX_PANE in ci/rust.sh before cargo test, and make tests that spawn shells (units::tests::unported_units_decline shell([]) opened a real pane) use a private -L socket or a stub. Add a check that fails if any test runs with TMUX set.

## Write

- `ci/rust-test-runner.sh`
- `ci/rust.sh`
- `rust/.cargo/config.toml`
- `rust/crates/cli/src/units.rs`
- `rust/crates/tmux/src/options.rs`

## Acceptance

- `/bin/bash ci/rust.sh` passes.

## Notes

Added by the interface during the port, outside the original plan. Done in 488bb31, 971dd66.

Rules for every task: [task rules](README.md#rules-for-every-task). Plan: [Rust port](../../rust-port.md).
