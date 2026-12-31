# Remove the Bash, Python, Perl and awk implementations

Date: 2026-12-30

## Context

[Use Rust by default](2026-12-30-rust-default.md) selected every Rust unit and kept Bash for one release as an escape hatch. Task T97 of the [Rust port](2026-12-29-rust-port.md) deletes the old implementations, so that hatch has nothing left to select. Older installs link `~/.local/bin/tmux-*` into the checkout's `bin/`, and a `git pull` without rerunning `install.sh` must not break them.

## Decision

The binary `tmux-agents-rs` is the only runtime. `install.sh` links each `tmux-*` name to it, and it picks the command from `argv[0]`.

- **Exec stubs for one release.** `bin/` keeps one small `sh` stub per link name that `exec`s the binary in that command's form, and `bin/tmux-agents-rs` links the checkout build beside them. A unit test checks there is one stub per link name. The stubs are removed in the release after the first Rust release.
- **Switch notice for one release.** `tmux-agents rust` and a `TMUX_AGENTS_RUST` value other than empty or `all` only print a notice that Bash is gone and change nothing. `${XDG_CONFIG_HOME:-~/.config}/tmux-agents/rust` is ignored. The notice goes with the stubs.
- **Migration in the binary.** The turn-state migration the installer ran through `turn-state.sh` runs as the hidden `tmux-agents-rs migrate`.
- **Same command names.** Claude allow rules and Codex rules do not change.
- **CI.** The bash leg, mypy and the Python compile step are dropped; suites run on the Rust release build only.

This supersedes the escape hatch in [Use Rust by default](2026-12-30-rust-default.md).

## Why

- With the old code deleted, the escape hatch could only select code that no longer exists, and every fix would otherwise land in two languages during that release.
- The stubs make the pull-only upgrade safe, and one release is enough for installs to rerun `install.sh`.
- A notice instead of an error keeps scripts and shell configs that still set the switch working.

## Rejected

- Keeping Bash selectable for one release after the default flipped.
- Deleting `bin/` outright in the same release, which would break links from older installs until `install.sh` reruns.
