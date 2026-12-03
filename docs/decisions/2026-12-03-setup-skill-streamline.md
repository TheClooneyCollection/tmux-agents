# Streamline the setup skill

Date: 2026-12-03. Mission M73. To be copied to docs/decisions/2026-12-03-setup-skill-streamline.md and indexed.

## Context

`skills/tmux-agents-setup/SKILL.md` (84 lines on main c9a2067) holds install, configure, check and a seven-step feature tour, plus a dense paragraph of chain facts. "Don't install packages" is said three times, the "Other executables" section repeats configure item 7 and the roles skill, and the tour (pair, talk, sub agent, list, colours, cleanup, team) shows what tmux-agents can do rather than how it is used. The README quick start on main (M67) is chain-first.

## Decision

1. **Core plus tour file.** SKILL.md keeps only what every setup run needs: rules, check, get the code, install.sh, configure, check it works. The tour moves to `skills/tmux-agents-setup/quick-start.md`, linked from the last step with a relative link (works when an agent reads the skill from the GitHub URL in the README).
2. **Configure splits into required and optional.** Required: tmux config, PATH, Claude permissions. Launch: recommend `tmux-agents start`; the Codex shell wrapper becomes one line pointing to the guide. Optional, asked once and skippable: agent roles (tmux-agents-roles), the CLAUDE.md/AGENTS.md sub-agent line.
3. **Tour matches the README and current daily use**, not a feature survey: start chain, `board --watch` beside it, give main a few goals (several missions), `prefix + a` to preview or open a helper (red = permission, amber = needs you), set up project launchers with `main-sequence` (moved here from configure), optional phone board pointer. Pair/split, manual sub-agent spawn and cleanup keys leave the tour.
4. **Point, don't copy.** Every fact removed from the skill must already live in docs/ (guide, configuration, agents) or the roles/agent-chain skill; any that does not is added to docs in the same change. Nothing is lost.

5. **The agent configures everything.** For every required and optional configuration item (tmux config including `%hidden TMUX_AGENTS_BIN`, PATH, Claude permissions, the Codex wrapper, roles and the sub-agent instruction), the agent shows the exact diff or lines, asks once for approval, backs up existing files, applies the change itself and verifies it. Batch related items into one approval where natural; never delegate the edits to the user. System packages remain user-installed with a supplied command, and setup never kills or restarts tmux.

## Rejected

- One trimmed file: every setup run would load the tour.
- Moving cut facts into a skill reference file: duplicates docs.
- Keeping the pair-first tour (shortened or full): teaches features, not the workflow the README shows.
