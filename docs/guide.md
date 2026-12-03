# tmux-agents guide

tmux-agents keeps coding agents in real tmux panes, with messages, helpers and a board for following work. Start with the [README workflow](../README.md#how-i-use-it), then choose a topic below.

## Core ideas

- **Stay in control.** Open any agent to read its history, answer a question or redirect it.
- **One main, several missions.** Talk to the main; helpers handle design, implementation and review.
- **Quiet progress.** Notes keep the team informed; requests and replies carry work and results.
- **Local state.** Scripts and files on disk hold the workspace. The web board runs when you start it.

## Common use cases

- Lead a team: “plan the parser rewrite and have a worker add tests”. Follow its [missions](guides/missions.md).
- Get a second opinion: “connect codex and ask it to review this diff”. See [messages](guides/messages.md).
- Return to work: restore projects, agents and shells with [main-sequence](guides/workspace.md#project-launchers).
- Check CI: run `tmux-agents ci --watch` in the repository. See [CI results](reference/commands.md#checking-ci).
- Run a project command: use `prefix + C-s`, or open a shell with `prefix + S`. See [shell popups](guides/shell.md).

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="brand/hero-s01-dark.png">
    <img src="brand/hero-s01-light.png" width="360" alt="Four agent teams, each a group of tmux panes, passing messages between them">
  </picture>
  <br><sub><b>Agent chaos: scattered sessions, crossed wires</b></sub>
</p>

## Install and update

Install the skills and commands, configure tmux, or test installation in a separate home.
[Installation guide](guides/install.md).

## Start a workspace

Launch an agent or team, pick a project, and save the windows you want to reopen.
[Workspace guide](guides/workspace.md).

## Connect and message

Connect existing panes, send work, read quiet progress notes and handle queued messages.
[Messaging guide](guides/messages.md).

## Work with helpers

Start a helper, use the list and state indicators, then close or reopen its conversation.
[Sub-agent guide](guides/sub-agents.md).

## Follow missions

Track plans and results in the terminal board, or use List, Lanes and Timeline on the web and phone.
[Mission guide](guides/missions.md).

## Run shell commands

Pick commands from shell history and keep their output available in a popup.
[Shell guide](guides/shell.md).

## Choose agents and accounts

Compare supported agents, configure another Codex account and check command access after upgrades.
[Agent guide](guides/agents.md).

## Diagnose delays

Measure shell startup and popup latency before changing settings.
[Performance guide](guides/performance.md).

## Reference and design

For exact behavior, use the [command reference](reference/commands.md), [configuration](reference/configuration.md), [board](reference/board.md), [mission records](reference/missions.md) and [main-sequence format](reference/main-sequence.md).

Implementation and recovery notes live in [DESIGN.md](../DESIGN.md). The [tmux-agents skill](../skills/tmux-agents/SKILL.md) and [chain skill](../skills/agent-chain/SKILL.md) describe how agents coordinate.
