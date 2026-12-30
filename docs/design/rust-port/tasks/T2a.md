# T2a: Rust leg passes hermetic-env.sh

- Phase: 0 foundations
- Depends on: T2
- Size: S
- Switches: none

## Goal

Test harness: `tests/hermetic-env.sh` failed in the Rust leg because `tests/helpers/environment.sh` re-exports `TMUX_AGENTS_RS`, so the probe reported an inherited `TMUX_AGENTS_RS`. Make the Rust leg pass `hermetic-env.sh` without weakening its assertions.

## Write

- `tests/hermetic-env.sh`

## Acceptance

- `tests/hermetic-env.sh` passes in both legs.

## Notes

Added by the interface during the port, outside the original plan. Done in f96ae9b.

Rules for every task: [task rules](README.md#rules-for-every-task). Plan: [Rust port](../../rust-port.md).
