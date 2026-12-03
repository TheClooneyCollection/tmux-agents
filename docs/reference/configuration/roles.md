# Chain roles

## Chain roles

Each role accepts `claude`, `codex`, an exact configured Codex profile name or an executable basename on PATH. Profiles win over same-named executables and retain their account selection; generated profile names use the `codex` prefix. The same selection rules apply to `start`, `tmux-spawn` and `chain-config`. Other executables have [limited support](../../guides/agents.md): no initial task is sent, including the chain request for an unknown main. Send the actual brief manually with `tmux-ask` once the agent is at its prompt. Main and secondary roles require particular supervision because other agents have no agent-chain skill integration.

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

Window placement and naming are per-launch options: `--target session[:index]` creates a detached window in an existing session, and `--name NAME` overrides the directory-derived window name. These options can appear in any order with DIR and the role flags; they do not change role selection or validation. See [Starting agents](../commands/lifecycle.md#starting-agents) for socket selection, output and examples.

The main setting only selects the agent launched by `tmux-agents start chain`. The shell cannot apply instruction files that the main has not read yet, so configure that initial main with an option, environment override or `--main`. Saying “start the chain” to an existing top-level agent keeps that agent as main. To use a different main, launch a new chain window.

### Inspecting the choices

```sh
tmux-agents chain-config [ROLE] [--main AGENT] [--interface AGENT] [--worker AGENT] [--designer AGENT] [--reviewer AGENT] [--runner AGENT] [--researcher AGENT] [--args] [--sources]
```

This read-only query needs no `--from` and creates no window, pane or agent record. With no role argument, it prints TSV rows in `main`, `designer`, `interface`, `worker`, `reviewer`, `runner`, `researcher` order, with role and agent columns. `--args` adds args (`-` when empty); `--sources` adds the configuration source after args when both are requested. A selected role without either flag prints only its agent. `secondary` is an alias for `interface`, including `--secondary`; using both explicit flags is an error. Explicit flags validate hypothetical choices without changing settings. Launch overrides are included in the chain snapshot.

Every role has a per-chain snapshot: `TMUX_AGENTS_CHAIN_<ROLE>` and `TMUX_AGENTS_CHAIN_<ROLE>_ARGS`, using `MAIN`, `DESIGNER`, `SECONDARY` (interface's legacy environment name), `WORKER`, `REVIEWER`, `RUNNER` and `RESEARCHER`. `start chain` resolves all seven once and `tmux-spawn` forwards them. Queries inside that chain use its snapshot; changing live defaults does not rewrite running chains or resumed agents. Interface checks its own option before the secondary alias. Args use `@tmux_agents_chain_<role>_args`; interface falls back to `@tmux_agents_chain_secondary_args`. Args are literal words separated by spaces, without shell quoting; tabs, newlines and carriage returns are rejected. `none` explicitly clears args.

Default args are empty for main, designer, worker and reviewer, `--model sonnet` for interface and researcher, and `--model haiku` for runner. Default args apply only when the resolved agent is the role's default agent (Claude except for the Codex worker). An overridden agent gets no default args; an explicit args option still applies. Reviewer uses Opus by default; set the Fable example above only when a Fable review is requested.

`tmux-agents status` includes the role table. `chain-config` shows resolved configuration, not live membership; `tmux-peers` shows members. Outside a chain snapshot, it shows the settings a new chain will use.

Only the user or main runs `tmux-agents chain-config set ROLE AGENT [-- ARGS]`; Codex prompts for approval; its query permission covers only `tmux-agents chain-config`, not every `tmux-agents` subcommand. Args are space-separated words without shell quoting. The setter validates the selection, updates the live `@tmux_agents_chain_<role>` and `_args` tmux options, and prints `set -g` lines to persist in tmux.conf. Existing snapshots keep their launch choices. Configure a profile before selecting it; do not silently replace its name with plain `codex`.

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

For Claude role launches, configure conversation and Remote Control names together:

```sh
tmux-agents chain-config set main claude -- --name '{name}' --remote-control '{name}'
```

`start main` expands `{name}` to the final pane name. Claude `start main -- --resume ID` retains these defaults, so main-sequence resumes receive both names too. Other explicit arguments replace the defaults; a bare `--` clears them. Codex arguments are not expanded. The setter prints the tmux.conf lines to keep this preference across server restarts.
