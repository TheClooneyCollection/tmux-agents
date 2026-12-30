# Configuration

Exact settings, defaults and overrides.

- [Options and environment overrides](options.md)
- [Notes, exits and shell keys](interaction.md)
- [Codex profiles](profiles.md)
- [Chain roles](roles.md)
- [Project launchers and base branch](projects.md)

## Rust switch

Rust is the default for all units unless you saved a selection. For one
release, use `tmux-agents rust none` to return to Bash and `tmux-agents rust all`
to restore the default. To try a local build, set `TMUX_AGENTS_RS` to its
executable path. Otherwise the scripts look for `tmux-agents-rs` beside them.

```sh
tmux-agents rust status
tmux-agents rust enable list render
tmux-agents rust disable render
tmux-agents rust all
tmux-agents rust none
```

Each command shows the saved selection, the effective selection and the units
the binary reports as ported. Changes apply to the first line of
`${XDG_CONFIG_HOME:-$HOME/.config}/tmux-agents/rust`. For one invocation,
`TMUX_AGENTS_RUST` overrides that line with space-separated unit names,
`all` or `none`. For example, `TMUX_AGENTS_RUST=none tmux-agents list` uses
the original implementation even after enabling all units.

Unported calls fall back individually. A missing binary also falls back
silently unless `TMUX_AGENTS_RUST_STRICT=1`, which reports an error and
fails the selected call. Set `TMUX_AGENTS_RUST_TRACE` to a file path to
record which calls the binary handled or declined.
