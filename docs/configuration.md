# Configuration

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
| `@tmux_agents_interface_limit` | none | `5` | Helper threshold for `mission send` to open a sub-mission; positive integer, unreadable or invalid values use 5. See [project missions](guide.md#project-missions). |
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

`resume_days` controls closed-agent list retention. Explicit summary attachments have a separate fixed seven-day retention; queued messages remain available for delivery. See [long messages](design/state-and-protocol.md#long-messages).

With `sub_auto` on, `tmux-spawn` adds Claude's `--permission-mode auto` or Codex's `-c approvals_reviewer="auto_review"`. With it off, neither flag is added. The setting applies to new and resumed Claude/Codex agents, including members. Other executables keep their own permission behavior; no permission flags or rules are added.

`tmux-agents start PROFILE` uses the same Codex-home lookup and given-name preferences as `tmux-spawn`. The launcher runs in the current pane and supplies per-process identity pins and turn hooks without editing global agent config. It keeps the agent's permission defaults; pass agent-specific options after `--`. Shell wrappers are optional and provide identity pins only. See [Starting agents](guide.md#starting-agents).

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

`@tmux_agents_shell_close_secs` is a nonnegative integer, overridden by nonempty `TMUX_AGENTS_SHELL_CLOSE_SECS`. It controls successful commands only, defaults to three seconds, and is read for each launch. `0` closes immediately. Any key during a positive countdown keeps the pane open as an interactive shell. Failed commands always leave an interactive shell. See [Shell panes](guide.md#shell-panes) for history, results and ownership.

## Codex profiles

First create and sign in to each Codex home using Codex's own setup. Map profile names to those existing directories. From a tmux shell:

```sh
tmux set -g @tmux_agents_codex_homes "work=$HOME/.codex-work"
```

To persist the setting, add this to `~/.tmux.conf`:

```tmux
set -g @tmux_agents_codex_homes "work=$HOME/.codex-work"
```

Use space-separated `name=path` pairs for several profiles. An environment override takes priority over the option:

```sh
export TMUX_AGENTS_CODEX_HOMES="work=$HOME/.codex-work"
```

An empty `TMUX_AGENTS_CODEX_HOMES` retains runtime discovery through the tmux option or global environment fallback. The installer only reads the environment; export the account map before installing profiles configured only in tmux. Codex homes outside `$HOME` require `--force`, which also backs up and replaces conflicting real files.

The legacy `set-environment -g TMUX_AGENTS_CODEX_HOMES ...` fallback applies only when neither a local override nor the option is set. It does not override an environment value already inherited by a running agent.

Rerun `./install.sh` from your installation checkout so each configured home gets the skills and Codex rules. Then use `tmux-agents start work` for a top-level agent, or `tmux-spawn work --from ME "task"` for a helper (`ME` is its parent's full name). Launched agents receive the resolved profile map as a process-local environment snapshot for subsequent helpers and queries; restart them to pick up changes to the mapping option. Helpers inherit their parent's profile unless given another kind explicitly. The profile remains `work` for account selection, but generated names use the `codex` prefix.

## Chain roles

Each role accepts `claude`, `codex`, an exact configured Codex profile name or an executable basename on PATH. Profiles win over same-named executables and retain their account selection; generated profile names use the `codex` prefix. The same selection rules apply to `start`, `tmux-spawn` and `chain-config`. Other executables have [limited support](agents.md): no initial task is sent, including the chain request for an unknown main. Send the actual brief manually with `tmux-ask` once the agent is at its prompt. Main and secondary roles require particular supervision because other agents have no agent-chain skill integration.

```tmux
set -g @tmux_agents_chain_main codex
set -g @tmux_agents_chain_interface claude
set -g @tmux_agents_chain_reviewer_args "--model fable"
set -g @tmux_agents_chain_worker work
```

Configure the `work` profile first as above. Settings apply to new chains, not existing members or resumed agents. From a shell, override any role with `--main`, `--designer`, `--interface`, `--worker`, `--reviewer`, `--runner` or `--researcher` for this chain:

```sh
tmux-agents start chain . --main codex --interface claude --worker work
```

The order of preference is this-chain explicit user choice or CLI flag, then an applicable user's `CLAUDE.md`/`AGENTS.md` role preference, then a non-empty environment override, then a non-empty tmux option, then the built-in default. Apply instruction-file preferences through launch flags or `chain-config set` before launching; the CLI does not read Markdown. Conflicting instruction files follow the agent's normal instruction hierarchy.

Window placement and naming are per-launch options: `--target session[:index]` creates a detached window in an existing session, and `--name NAME` overrides the directory-derived window name. These options can appear in any order with DIR and the role flags; they do not change role selection or validation. See [Starting agents](guide.md#starting-agents) for socket selection, output and examples.

The main setting only selects the agent launched by `tmux-agents start chain`. The shell cannot apply instruction files that the main has not read yet, so configure that initial main with an option, environment override or `--main`. Saying “start the chain” to an existing top-level agent keeps that agent as main. To use a different main, launch a new chain window.

### Inspecting the choices

```sh
tmux-agents chain-config [ROLE] [--main AGENT] [--interface AGENT] [--worker AGENT] [--designer AGENT] [--reviewer AGENT] [--runner AGENT] [--researcher AGENT] [--args] [--sources]
```

This read-only query needs no `--from` and creates no window, pane or agent record. With no role argument, it prints TSV rows in `main`, `designer`, `interface`, `worker`, `reviewer`, `runner`, `researcher` order, with role and agent columns. `--args` adds args (`-` when empty); `--sources` adds the configuration source after args when both are requested. A selected role without either flag prints only its agent. `secondary` is an alias for `interface`, including `--secondary`; using both explicit flags is an error. Explicit flags validate hypothetical choices without changing settings. Launch overrides are included in the chain snapshot.

Every role has a per-chain snapshot: `TMUX_AGENTS_CHAIN_<ROLE>` and `TMUX_AGENTS_CHAIN_<ROLE>_ARGS`, using `MAIN`, `DESIGNER`, `SECONDARY` (interface's legacy environment name), `WORKER`, `REVIEWER`, `RUNNER` and `RESEARCHER`. `start chain` resolves all seven once and `tmux-spawn` forwards them. Queries inside that chain use its snapshot; changing live defaults does not rewrite running chains or resumed agents. Interface checks its own option before the secondary alias. Args use `@tmux_agents_chain_<role>_args`; interface falls back to `@tmux_agents_chain_secondary_args`. Args are literal words separated by spaces, without shell quoting; tabs, newlines and carriage returns are rejected. `none` explicitly clears args.

Default args are empty for main, designer, worker and reviewer, `--model sonnet` for interface and researcher, and `--model haiku` for runner. Default args apply only when the resolved agent is the role's default agent (Claude except for the Codex worker). An overridden agent gets no default args; an explicit args option still applies. Reviewer uses Opus by default; set the Fable example above only when a Fable review is requested.

`tmux-agents status` includes the role table. `chain-config` shows resolved configuration, not live membership; `tmux-peers` shows members. Outside a chain snapshot, it shows the settings a new chain will use.

Only the user or main runs `tmux-agents chain-config set ROLE AGENT [-- ARGS]`; Codex prompts for approval. Args are space-separated words without shell quoting. The setter validates the selection, updates the live `@tmux_agents_chain_<role>` and `_args` tmux options, and prints `set -g` lines to persist in tmux.conf. Existing snapshots keep their launch choices. Configure a profile before selecting it; do not silently replace its name with plain `codex`.

```sh
tmux-agents chain-config --sources
tmux-agents chain-config worker
tmux-agents chain-config worker --worker work --sources
```

A selected-role query validates that role only; an all-role query and `start chain` validate all seven. Invalid choices fail with no partial stdout; launch validation happens before creating a window. Empty explicit values and repeated flags are errors. Empty environment overrides and options fall through to the next source. Outside tmux (`TMUX` unset), queries use environment values and defaults without consulting the default server; options are unavailable. If `TMUX` is set but its socket cannot be reached, the query fails rather than presenting defaults as resolved settings. Role settings have no tmux global-environment fallback.

### Migrating an instruction-file preference

An existing instruction such as “My worker runs on the second Codex account: `codex-2nd`” still wins over the worker option. To make settings the lasting source of that preference, configure the profile mapping, set the option, then remove that instruction or replace it with “Use the chain-config role settings”:

```tmux
set -g @tmux_agents_codex_homes "codex-2nd=$HOME/.codex-2nd"
set -g @tmux_agents_chain_worker codex-2nd
```

Rerun `./install.sh` from your installation checkout after adding a profile so its home receives the skills and rules. Merely setting `CODEX_HOME` does not install them.

The main keeps its agent permission defaults. Claude/Codex interface (secondary as an alias) and worker members use `sub_auto`, which defaults to `on`. Codex main uses identity pins and notify tracking, but has no turn-start hook: the main uses a plain progress report to show directly typed work before turn end. Ended turns show idle even if the task continues later. See [Starting agents](guide.md#starting-agents).

Message length is not a setting. `tmux-ask` always pastes ordinary messages in full. `--summary TEXT` with a positional or stdin body creates a retained attachment for `tmux-read`; retention is fixed at 7 days. See [message delivery](guide.md#how-messages-flow).

For Claude role launches, configure conversation and Remote Control names together:

```sh
tmux-agents chain-config set main claude -- --name '{name}' --remote-control '{name}'
```

`start main` expands `{name}` to the final pane name. Claude `start main -- --resume ID` retains these defaults, so main-sequence resumes receive both names too. Other explicit arguments replace the defaults; a bare `--` clears them. Codex arguments are not expanded. The setter prints the tmux.conf lines to keep this preference across server restarts.

## Project launchers

`main-sequence` and `chain` share `${XDG_CONFIG_HOME:-$HOME/.config}/tmux-agents/projects`, falling back to `~/.config/tmux-main-sequence/projects` only while the new file is absent. An explicit config setting overrides both. Writes preserve fallback content in the new file, leaving the old one untouched. See [Project launchers](guide.md#project-launchers) for fields and editing commands.

The scan root has no default. When neither environment nor option supplies a nonempty root, the picker lists only the current directory and configured projects. Set `@tmux_agents_chain_scan_root` to a directory you choose to enable scanning at depths 1 and 2. No personal project paths are built in. Session `main` is the only session-name default.

`TMUX_MAIN_SEQUENCE_SOCKET` selects a named server before launching; remaining options are read from that server. Its option fallback is read on the caller's server. The custom agent command is a compatibility setting: it runs through the configured shell and does not receive chain-role or resume flags. The picker uses `tmux-agents start chain`; main-sequence uses `tmux-agents start main`. Choose roles through the existing chain settings. `shell` and `command=CMD` records open plain windows and ignore `resume` with a warning. Command records use the server's `default-shell` (then `$SHELL`, then `/bin/sh`) to run the command and leave the same shell interactive after it exits. A per-row command takes precedence over the custom agent command setting.

For `--main-resume`, Claude session existence is checked under `${CLAUDE_CONFIG_DIR:-$HOME/.claude}/projects/<directory-key>/<ID>.jsonl`, where nonalphanumeric directory characters become hyphens. Codex checks rollout files beneath `${CODEX_HOME:-$HOME/.codex}/sessions`; configured Codex profiles use their mapped home. Missing files warn and start fresh. No new Claude-profile configuration is introduced.
