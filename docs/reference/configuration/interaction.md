# Notes, exits and shell keys

## Note digests

`@tmux_agents_notes_digest_secs` defaults to `300` seconds (5 minutes); `TMUX_AGENTS_NOTES_DIGEST_SECS` overrides it. Set `0` to disable automatic digests while keeping notes available through `tmux-notes --from ME`.

```tmux
set -g @tmux_agents_notes_digest_secs 300
```

Digests apply to all tracked idle or done agents, including secondary agents and sub agents. A digest requires unread notes received since the previous digest and an idle receiver for the configured interval after its last turn or digest. Working agents, agents needing the user and permission waits receive no digest. Each notice includes sender counts and each sender's latest first line, and successful delivery advances the receiver's read cursor to the last included note. Another idle interval with new notes produces only the new batch, prefixed `Continuing from last update ...`. Without new notes there is no digest. Digests work with the chip disabled. Notes and retained attachments expire after seven days, independently of `resume_days`.

## Sub agent exit

New `tmux-spawn --split` panes return to tmux’s `default-shell` after the agent exits. The conversation record closes and worked time is saved; agent state and peer connections are cleared, and direct children become unowned. The pane remains usable as a shell.

Set `@tmux_agents_sub_exit keep` to retain the dead split and transcript instead. Nonempty `TMUX_AGENTS_SUB_EXIT` wins over the option; empty values fall through to the default `shell`. Only `shell` and `keep` are accepted. The setting applies at launch, including visible members. Hidden spawns and resumes retain dead panes in either mode; top-level `tmux-agents start` keeps its existing shell-return behavior.

## Shell popup key

`prefix + C-s` opens the history command picker; `prefix + S` opens a plain shell. Configure both keys before sourcing the tmux configuration. The existing shell setting keeps its meaning but its default changes from `C-s` to `S`:

```tmux
set -g @tmux_agents_shell_key S
set -g @tmux_agents_command_key C-s
set -g @tmux_agents_shell_close_secs 3
source-file ~/path/to/tmux-agents/tmux/tmux-agents.conf
```

Nonempty `TMUX_AGENTS_SHELL_KEY` and `TMUX_AGENTS_COMMAND_KEY` override their options. Use `none` to disable either shortcut; empty values fall through to the next source. The two enabled keys must differ. To keep a custom plain-shell binding on `C-s`, move the command binding to another key or set it to `none`.

Re-source after changing a shortcut. `tmux-agents --shell-binding` validates both keys before applying them, remembers the installed bindings, and removes a previous key only if it still holds this tool's binding. Swapping the two shortcuts is supported; user replacements are preserved. The lowercase `prefix + s` session picker is unchanged. Disabling a shortcut leaves the CLI available.

`@tmux_agents_shell_close_secs` is a nonnegative integer, overridden by nonempty `TMUX_AGENTS_SHELL_CLOSE_SECS`. It controls successful commands only, defaults to three seconds, and is read for each launch. `0` closes immediately. Any key during a positive countdown keeps the pane open as an interactive shell. Failed commands always leave an interactive shell. See [Shell panes](../../guides/shell.md) for history, results and ownership.
