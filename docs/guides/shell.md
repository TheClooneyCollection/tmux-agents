# Shell popups

Use a popup for a project command or an interactive shell without leaving your agent workspace.

```sh
tmux-shell --pick
tmux-shell
tmux-shell --from ME --command 'printf "%s\n" "hello world"'
```

- `prefix + C-s` opens command history. Enter selects a match, or your query when nothing matches; Alt-Enter always runs the query. Esc cancels.
- `prefix + S` opens a plain shell in the current directory. Lowercase `prefix + s` remains tmux's session picker.
- Commands use the configured shell, including its syntax and functions. Agents supply their own name with `--from` to own the popup.
- Successful commands show `ok` and close after three seconds. Press any key to keep an interactive shell. Failed commands show `failed N` and leave the shell open.
- `prefix + d` leaves the popup while work continues. Use `prefix + a` to reopen a live command or inspect a completed result; `ctrl-x` clears it.

History supports fish, bash and zsh. The picker needs fzf; direct commands and plain shells do not. Completed results keep command text and status, rather than a transcript or a rerunnable conversation.

Details: [history and ownership](../reference/commands/shell-and-ci.md#shell-panes), [shortcut and timeout settings](../reference/configuration/interaction.md#shell-popup-key).
