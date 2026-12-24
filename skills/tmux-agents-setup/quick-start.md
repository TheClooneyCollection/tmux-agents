# Quick start

Walk the user through one step at a time, explaining each in a sentence or two. Wait for them to complete or skip each step before continuing. Follow [tmux-agents](../tmux-agents/SKILL.md) for requested launches and messages; configuration uses the [setup approval workflow](SKILL.md#setting-up-tmux-agents), with the agent applying and verifying changes.

1. **Start a chain.** In tmux, have the user run `tmux-agents start chain`. An already running agent can claim main with `tmux-agents role main --from NAME`, using its verified name. Continue when main is ready.

2. **Watch the board.** Have them run `tmux-agents board --watch` in another pane. Confirm the board is visible beside main. It starts with active work here (`p`). Press `c` for the full project, `r` for active work across projects or `A` for all projects.

3. **Give main a few goals.** Ask them to give main several goals for their project. Watch missions and helpers appear on the board before continuing.

4. **Open a helper.** Press `prefix + a` for the list and preview, Enter to open a helper, and `prefix + d` to return (`prefix + d` again closes the list). Red means permission; amber means needs you. Wait until they have navigated back; if fzf is missing, explain that the list shows installation instructions and skip this step.

5. **Project launchers (optional).** Ask whether they want help configuring frequently used projects; if so:
   - Inspect `tmux-agents main-sequence list` first and preserve existing entries. Ask for an optional Git scan root (`@tmux_agents_chain_scan_root` in their tmux config); unset means no scanning, with no assumed personal path.
   - Propose candidates from recent/active repositories, the chosen scan root and available context. Let them select and order projects; ask about a plain shell window, its position and its name (no default name), and offer window names differing from directory basenames.
   - Show the exact config edits and commands, including any scan-root line, and obtain one approval for the batch. Back up existing affected files, then apply the edits yourself and run `tmux-agents main-sequence add DIR [name=NAME] [shell] [--at N]` for the agreed entries. Do not request or add resume IDs during setup.
   - Show `tmux-agents main-sequence list` afterward and verify the selected order and names. Explain `add --at N` (1-based positions), `set` and `unset`; see [Project launchers](../../docs/guides/workspace.md#project-launchers).

6. **Phone board (optional).** If they want phone access, follow [Phone board](../../docs/guides/missions.md#phone-board). Continue when it is accessible or they skip it.

Finish with the [guide](../../docs/guide.md) for commands and [Configuration](../../docs/reference/configuration/README.md) for settings and multiple Codex accounts.
