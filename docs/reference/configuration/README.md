# Configuration

Exact settings, defaults and overrides.

- [Options and environment overrides](options.md)
- [Notes, exits and shell keys](interaction.md)
- [Codex profiles](profiles.md)
- [Chain roles](roles.md)
- [Project launchers and base branch](projects.md)

## Rust switch (removed)

Every command runs in the `tmux-agents-rs` binary; the Bash, Python and awk
implementations are gone. For one release, `tmux-agents rust` and a
`TMUX_AGENTS_RUST` value that once selected Bash (such as `none`) only print a
notice and change nothing. `${XDG_CONFIG_HOME:-$HOME/.config}/tmux-agents/rust`
is ignored and can be deleted.
