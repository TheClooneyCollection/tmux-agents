# Use Rust by default

The [Rust port](2026-12-29-rust-port.md) has reached parity across the command set.
Select all Rust units when no selection is saved. Keeping Rust opt-in would leave
most installations on the old implementation.

Keep Bash for one release so users can work around a regression with
`tmux-agents rust none` or set `TMUX_AGENTS_RUST=none` for a single command.
Continue testing both implementations during that release.

Superseded in part: the Bash escape hatch was dropped before release, see [Remove the Bash, Python, Perl and awk implementations](2026-12-30-remove-old-implementations.md).
