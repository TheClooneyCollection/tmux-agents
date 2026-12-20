# Chain roles

## Chain roles

Each role accepts `claude`, `codex`, an exact configured Codex profile name or an executable basename on PATH. Profiles win over same-named executables and retain their account selection; generated profile names use the `codex` prefix. The same selection rules apply to `start`, `tmux-spawn` and `chain-config`. Other executables have [limited support](../../guides/agents.md): no initial task is sent, including the chain request for an unknown main. Send the actual brief manually with `tmux-ask` once the agent is at its prompt. Main and secondary roles require particular supervision because other agents have no agent-chain skill integration.

```tmux
set -g @tmux_agents_chain_main codex
set -g @tmux_agents_chain_interface claude
set -g @tmux_agents_chain_reviewer_args "--model fable"
set -g @tmux_agents_chain_worker work
```

Configure the `work` account in [agent profiles](profiles.md) first. Settings apply to new chains, not existing members or resumed agents. From a shell, override any role with `--main`, `--designer`, `--interface`, `--worker`, `--reviewer`, `--runner` or `--researcher` for this chain:

```sh
tmux-agents start chain . --main codex --interface claude --worker work
```

Without a named chain profile, the order of preference is this-chain explicit user choice or CLI flag, then an applicable user's `CLAUDE.md`/`AGENTS.md` role preference, then a non-empty environment override, then a non-empty tmux option, then the built-in default. Apply instruction-file preferences through launch flags or `chain-config set` before launching; the CLI does not read Markdown. Conflicting instruction files follow the agent's normal instruction hierarchy.

A named profile is a complete selection and takes precedence over inherited environment, tmux options and instruction-file suggestions. Explicit launch role flags can override its rows; see [Named chain profiles](#named-chain-profiles).

Window placement and naming are per-launch options: `--target session[:index]` creates a detached window in an existing session, and `--name NAME` overrides the directory-derived window name. These options can appear in any order with DIR and the role flags; they do not change role selection or validation. See [Starting agents](../commands/lifecycle.md#starting-agents) for socket selection, output and examples.

The main setting only selects the agent launched by `tmux-agents start chain`. The shell cannot apply instruction files that the main has not read yet, so configure that initial main with a named profile, option, environment override or `--main`. Saying “start the chain” to an existing top-level agent keeps that agent as main. To use a different main, launch a new chain from a free shell pane or with `--new-window`.

## Named chain profiles

A chain profile saves the agent and arguments for all seven roles. Its name is separate from a Codex account name: a `team` chain profile can select the `work` account for several roles. No named profile or default is installed automatically.

### Save and inspect

Create a TSV file with three literal tab-separated fields per row: role, agent, arguments. This example uses the built-in agent names; replace them with configured account names where needed:

```sh
printf '%s\t%s\t%s\n' \
  main codex '' \
  designer claude '' \
  interface claude '--model sonnet' \
  worker codex '' \
  reviewer claude '' \
  runner claude '--model haiku' \
  researcher claude '--model sonnet' > team.tsv
tmux-agents chain-profile save team team.tsv
tmux-agents chain-profile list
tmux-agents chain-profile show team
```

`save NAME FILE` creates or replaces a complete definition; use `-` for stdin. Names are case-sensitive ASCII matching `[A-Za-z0-9][A-Za-z0-9._-]*`; case-only collisions are rejected. Files live at `${XDG_CONFIG_HOME:-$HOME/.config}/tmux-agents/chain-profiles/NAME.tsv` with a sibling `default` pointer.

Include each role exactly once in any order. `secondary` becomes `interface`; including both is a duplicate. An empty third field or the whole field `none` means no arguments. Arguments are literal space-separated words: quotes, dollar signs and braces do not invoke shell evaluation or quoting. Extra fields, unknown or missing roles, empty agents and control bytes are rejected. The final newline is optional on input. `show` emits canonical role order with a final newline and can be saved and imported again. The `-` shown by `chain-config --args` is a display marker, not an empty argument list to import.

Save, default selection, launch and switch validate all seven agents using the existing local account and executable resolver, before publishing changes or creating a window. Validation does not call a model service or verify model/effort support. `show` can export a structurally valid profile even if an executable has since disappeared. Read-only commands create no catalog files; an empty list succeeds. With `TMUX` unset, resolution uses the calling environment and PATH; an explicitly inaccessible socket is an error.

### Launch and switch

```sh
tmux-agents start chain . --profile team
tmux-agents chain-profile use team --from my-project-main
```

Launch selects explicit `--profile NAME`, then the saved default, then legacy role settings. With no default saved, an interactive launch with several profiles and fzf offers a picker instead (Enter equals `--profile NAME`, Esc cancels and creates nothing); `--pick` forces it even with a default, which it preselects, and `--no-pick` suppresses it. See [start chain](../commands/lifecycle.md). The selected profile is frozen for that chain, including its account mappings. Explicit role flags still win: selecting the same agent retains the row's args; selecting a different agent clears them with a warning. The selected main's arguments reach its process, including named launches with `--main-resume`. Claude role `{name}` expands after the final pane name is known. A repeated profile or role flag, a missing value or an invalid selected default fails before creating a window.

`use` requires a live named top-level main with an explicit main role. A main started before named profiles were available can opt in after the CLI is updated. A trusted main targets itself; an unpinned main passes its verified name with `--from`. A user at a shell can name the target main explicitly. Helpers ask their main to switch. Success prints the root agent ID, profile name and fresh revision.

Switching changes the next role launch by main or any existing interface in that chain. Main, interfaces and workers already running keep their conversations, accounts, launch arguments and work. For example, an interface launched on A can finish its A worker and launch a new B worker after main selects B. Selecting a different main row does not replace the running main. Other chains are unaffected, even in the same project or window. Failed switches keep the previous selection.

Saving or deleting a definition leaves active chains' frozen copies intact. Run `use NAME` again to apply an edited definition; even the same name receives a fresh revision. Explicit agent or argument overrides on a spawn affect only that launch. `--for` uses the receiving owner's chain; split placement does not select a chain.

### Default for new chains

```sh
tmux-agents chain-profile default
tmux-agents chain-profile default set team
tmux-agents chain-profile default clear
tmux-agents chain-profile delete team
```

Changing the default is separate from saving or switching. It applies only to subsequent `start chain` calls, including project launchers that delegate to that command. It does not affect plain agent launches, `start ROLE`, account mappings, existing chains or `chain-config set`. An unset default prints nothing; clearing it again succeeds. Deleting the configured default is refused until it is cleared or replaced. Replacing that definition affects later defaulted launches.

## Inspecting the choices

```sh
tmux-agents chain-config [ROLE] [--main AGENT] [--interface AGENT] [--worker AGENT] [--designer AGENT] [--reviewer AGENT] [--runner AGENT] [--researcher AGENT] [--args] [--sources] [--from NAME]
```

This read-only query creates no window, pane or agent record. In a trusted chain pane it resolves that chain automatically; an unpinned caller passes its own verified name with `--from NAME`. A standalone query needs no `--from`. With no role argument, it prints TSV rows in `main`, `designer`, `interface`, `worker`, `reviewer`, `runner`, `researcher` order, with role and agent columns. `--args` adds args (`-` when empty); `--sources` adds the configuration source after args when both are requested. A selected role without either flag prints only its agent. `secondary` is an alias for `interface`, including `--secondary`; using both explicit flags is an error. Explicit flags validate hypothetical choices without changing settings. Launch overrides are included in the chain snapshot.

Without a named selection, every role has a per-chain snapshot: `TMUX_AGENTS_CHAIN_<ROLE>` and `TMUX_AGENTS_CHAIN_<ROLE>_ARGS`, using `MAIN`, `DESIGNER`, `SECONDARY` (interface's legacy environment name), `WORKER`, `REVIEWER`, `RUNNER` and `RESEARCHER`. `start chain` resolves all seven once and `tmux-spawn` forwards them. Queries inside that chain use its snapshot; changing live defaults does not rewrite running chains or resumed agents. Interface checks its own option before the secondary alias. Args use `@tmux_agents_chain_<role>_args`; interface falls back to `@tmux_agents_chain_secondary_args`. Args are literal words separated by spaces, without shell quoting; tabs, newlines and carriage returns are rejected. `none` explicitly clears args.

Default args are empty for main, designer, worker and reviewer, `--model sonnet` for interface and researcher, and `--model haiku` for runner. Default args apply only when the resolved agent is the role's default agent (Claude except for the Codex worker). An overridden agent gets no default args; an explicit args option still applies. Reviewer uses Opus by default; set the Fable example above only when a Fable review is requested.

For a named chain, `chain-config` shows the active selection for future role launches, with source `profile:NAME` or `explicit` for a launch-overridden row. Standalone queries retain the legacy resolver; inspect a named default with `chain-profile default` and `chain-profile show NAME`.

`tmux-agents status` separates future choices from launch history: root ID and active profile/revision with seven future rows, then live members with pane/name, role, logical agent, recorded launch arguments and launch profile/revision. `status PEER` retains peer access checks and includes that peer's launch details. Missing historical facts appear as `unknown`; launch arguments do not prove which model an agent currently uses interactively.

Reopening a saved child keeps its recorded kind, conversation and arguments unless explicitly overridden. A resumed interface uses its still-live original main's active selection for future children. A missing root follows the existing orphan/resume behavior; another main with the same name or pane is a different chain.

Only the user or main runs `tmux-agents chain-config set ROLE AGENT [-- ARGS]`; Codex prompts for approval; its query permission covers only `tmux-agents chain-config`, not every `tmux-agents` subcommand. Args are space-separated words without shell quoting. The setter validates the selection, updates the live `@tmux_agents_chain_<role>` and `_args` tmux options, and prints `set -g` lines to persist in tmux.conf. Existing snapshots keep their launch choices. Configure a profile before selecting it; do not silently replace its name with plain `codex`.

```sh
tmux-agents chain-config --sources
tmux-agents chain-config worker
tmux-agents chain-config worker --worker work --sources
```

A selected-role query validates that role only; an all-role query and `start chain` validate all seven. Invalid choices fail with no partial stdout; launch validation happens before changing pane or window state. Empty explicit values and repeated flags are errors. Empty environment overrides and options fall through to the next source. Outside tmux (`TMUX` unset), queries use environment values and defaults without consulting the default server; options are unavailable. If `TMUX` is set but its socket cannot be reached, the query fails rather than presenting defaults as resolved settings. Role settings have no tmux global-environment fallback.

### Migrating an instruction-file preference

Without a named profile, an existing instruction such as “My worker runs on the second Codex account: `codex-2nd`” still wins over the worker option. To make settings the lasting source of that preference, configure the profile mapping, set the option, then remove that instruction or replace it with “Use the chain-config role settings”:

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
