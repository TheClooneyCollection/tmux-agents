# Options and environment overrides

Set user preferences in `tmux.conf`, or change them live with `tmux set -g`. Environment overrides win over options, then the defaults below apply. For given names, `--exact` takes priority over both. Use the full name printed by `tmux-agents start`, `tmux-spawn` or `tmux-rename`. The list and preview settings apply to the `prefix + a` agent list, which needs `fzf`.

```tmux
set -g @tmux_agents_name_format exact
```

| Option | Environment override | Default | What it does |
| --- | --- | --- | --- |
| `@tmux_agents_shell_key` | `TMUX_AGENTS_SHELL_KEY` | `S` | Plain shell popup key; `none` disables. Set before sourcing, then re-source. |
| `@tmux_agents_command_key` | `TMUX_AGENTS_COMMAND_KEY` | `C-s` | History command picker key; `none` disables. Set before sourcing, then re-source. |
| `@tmux_agents_shell_close_secs` | `TMUX_AGENTS_SHELL_CLOSE_SECS` | `3` | Successful command countdown in whole seconds; `0` closes immediately. Any key keeps the pane open. |
| `@tmux_agents_name_format` | `TMUX_AGENTS_NAME_FORMAT` | `prefixed` | Given-name format: `exact` or `prefixed` |
| `@tmux_agents_sub_exit` | `TMUX_AGENTS_SUB_EXIT` | `shell` | New visible splits: `shell` returns to the default shell on agent exit; `keep` retains the dead pane. Hidden and resumed agents are unchanged. |
| `@tmux_agents_sub_auto` | `TMUX_AGENTS_SUB_AUTO` | `on` | Spawned and resumed Claude/Codex agents, including members: `on` adds auto permission flags; `off` uses agent defaults. Does not affect `start`. |
| `@tmux_agents_interface_limit` | none | `5` | Helper threshold for `mission send` to open a sub-mission; landing turns bypass rotation; direct non-interface `tmux-spawn --mission` warns, logs and quietly notes main above this limit without blocking; positive integer, unreadable or invalid values use 5. See [project missions](../missions/dispatch.md#mission-send). |
| `@tmux_agents_chain_main` | `TMUX_AGENTS_CHAIN_MAIN` | `claude` | Main agent for a new `start chain` window |
| `@tmux_agents_chain_designer` | none | `claude` | Designer for a new chain |
| `@tmux_agents_chain_interface` | `TMUX_AGENTS_CHAIN_SECONDARY` | `claude` | Interface; `@tmux_agents_chain_secondary` is the fallback alias |
| `@tmux_agents_chain_worker` | `TMUX_AGENTS_CHAIN_WORKER` | `codex` | Worker for a new chain |
| `@tmux_agents_chain_reviewer` | none | `claude` | Reviewer (default Opus) |
| `@tmux_agents_chain_runner` | none | `claude` | Runner |
| `@tmux_agents_chain_researcher` | none | `claude` | Researcher |
| `@tmux_agents_chain_<role>_args` | none | See Chain roles | Literal space-separated CLI words; `none` clears args |
| `@tmux_agents_main_sequence_session` | `TMUX_MAIN_SEQUENCE_SESSION` | `main` | Project base/group session; client sessions use `NAME-N` |
| `@tmux_agents_projects_config` | `TMUX_MAIN_SEQUENCE_CONFIG` | XDG config path | Shared project file; see below |
| `@tmux_agents_chain_scan_root` | `TMUX_CHAIN_SCAN_ROOT` | none | Optional Git scan root for the project picker |
| `@tmux_agents_main_sequence_agent` | `TMUX_MAIN_SEQUENCE_AGENT` | none | Legacy custom shell command instead of the main launcher |
| `@tmux_agents_board_port` | `TMUX_AGENTS_BOARD_PORT` | `8765` | Loopback web board port started by main-sequence; `0` chooses a free port |
| `@tmux_agents_main_sequence_startup` | `TMUX_MAIN_SEQUENCE_STARTUP` | none | User shell command run once per main-sequence session |
| `@tmux_agents_main_sequence_socket` | `TMUX_MAIN_SEQUENCE_SOCKET` | current server | Named tmux socket (`-L`) for project launchers |
| `@tmux_agents_max_depth` | `TMUX_AGENTS_MAX_DEPTH` | `2` | Maximum sub agent depth |
| `@tmux_agents_codex_homes` | `TMUX_AGENTS_CODEX_HOMES` | `none` | Extra accounts as `PROFILE=CODEX_HOME` pairs |
| `@tmux_agents_session_prefix` | `TMUX_AGENTS_PREFIX` | `agents` | Hidden session name prefix |
| `@tmux_agents_resume_days` | `TMUX_AGENTS_RESUME_DAYS` | `7` | Days to retain closed agents in the list |
| `@tmux_agents_preview_secs` | `TMUX_AGENTS_PREVIEW_SECS` | `0.5` | Seconds between preview refreshes while following |
| `@tmux_agents_blink_secs` | `TMUX_AGENTS_BLINK_SECS` | `60` | Seconds before attention starts blinking |
| `@tmux_agents_chip_fps` | none | `10` | Chip animation frames per second |
| `@tmux_agents_notes_digest_secs` | `TMUX_AGENTS_NOTES_DIGEST_SECS` | `300` | Idle note digest interval in seconds; `0` disables. |
| `@tmux_agents_ask_idle_secs` | `TMUX_ASK_IDLE_SECS` | `8` | Seconds without keys before delivery |
| `@tmux_agents_ask_copy_idle_secs` | `TMUX_ASK_COPY_IDLE_SECS` | `300` | Exit idle copy mode after this many seconds; `0` disables |
| `@tmux_agents_ask_queue_secs` | `TMUX_ASK_QUEUE_SECS` | `1800` | Seconds before showing message waiting; messages stay queued |
| `@tmux_agents_ask_enter_delay` | `TMUX_ASK_ENTER_DELAY` | `0.5` | Seconds between paste and Enter |
| `@tmux_agents_connect_highlight` | `TMUX_CONNECT_HIGHLIGHT` | `bg=colour24` | Style of the highlighted connection target |

`TMUX_AGENTS_CODEX_HOMES` also keeps its tmux global-environment fallback when neither a local override nor the option is set. Settings are read once per command; restart an existing picker or chip daemon to apply changes to its cached settings. Set overrides after sourcing `tmux-agents.conf`, which installs the chip FPS default, except for `@tmux_agents_shell_key` and `@tmux_agents_command_key`: set them before sourcing, because their bindings are installed at source time. Internal pane state and test hooks are not user settings.

`resume_days` controls closed-agent list retention. Explicit summary attachments have a separate fixed seven-day retention; queued messages remain available for delivery. See [long messages](../../design/state-and-protocol.md#long-messages).

With `sub_auto` on, `tmux-spawn` adds Claude's `--permission-mode auto` or Codex's `-c approvals_reviewer="auto_review"`. With it off, neither flag is added. The setting applies to new and resumed Claude/Codex agents, including members. Other executables keep their own permission behavior; no permission flags or rules are added.
