# tmux-agents guide

tmux-agents keeps coding agents in real tmux panes, with messages, helpers and a board for following work. Start with the [README workflow](../README.md#how-i-use-it), then choose a topic below.

## Contents

- [Core ideas](#core-ideas)
- [Common use cases](#common-use-cases)
- [Install and update](#install-and-update)
- [Start a workspace](#start-a-workspace)
- [Connect and message](#connect-and-message)
- [Work with helpers](#work-with-helpers)
- [Follow missions](#follow-missions)
- [Run shell commands](#run-shell-commands)
- [Choose agents and accounts](#choose-agents-and-accounts)
- [Diagnose delays](#diagnose-delays)
- [Reference and design](#reference-and-design)

## Core ideas

Keep one place to direct the work while every agent stays visible and reachable.

- **Stay in control.** Open any agent to read its history, answer a question or redirect it.
- **One main, several missions.** Talk to the main; helpers handle design, implementation and review.
- **Quiet progress.** Notes keep the team informed; requests and replies carry work and results.
- **Local state.** Scripts and files on disk hold the workspace. The web board runs when you start it.

## Common use cases

Ask an agent to coordinate work, or use the commands and shortcuts yourself.

- Lead a team. Say to main: “plan the parser rewrite and have a worker add tests”. Follow its [missions](guides/missions.md).
- Get a second opinion. Say to your agent: “connect codex and ask it to review this diff”. See [messages](guides/messages.md).
- Return to work: restore projects, agents and shells with [main-sequence](guides/workspace.md#project-launchers).
- Check CI: run `tmux-agents ci --watch` in the repository. See [CI results](reference/commands/shell-and-ci.md#checking-ci).
- Run a project command: use `prefix + C-s`, or open a shell with `prefix + S`. See [shell popups](guides/shell.md).

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="brand/hero-s01-dark.png">
    <img src="brand/hero-s01-light.png" width="360" alt="Four agent teams, each a group of tmux panes, passing messages between them">
  </picture>
  <br><sub><b>Agent chaos: scattered sessions, crossed wires</b></sub>
</p>

## Install and update

Install the commands and skills, then load the tmux bindings.
The installer also supports updates and a separate home for trying the setup.

[Installation guide](guides/install.md).

## Start a workspace

Run `tmux-agents start chain` from your project directory. Outside tmux it creates or reuses a session named after the project and attaches when stdin and stdout are terminals; redirected launches print the pane ID and leave the session running. Inside tmux it runs in the current interactive shell pane and returns to that shell on exit. Use `--new-window` for a separate window.
Use `tmux-agents start main` for a single main agent, or `tmux-agents chain` to pick a project.
Save project windows with main-sequence so you can return to the same workspace.

[Workspace guide](guides/workspace.md).

## Connect and message

Ask an agent to connect to another pane and send it a task or review request.
Requests and replies carry the conversation; quiet notes carry progress you can read later.

[Messaging guide](guides/messages.md).

## Work with helpers

Ask your agent to start a helper for a focused task. Open `prefix + a` to follow its state or visit its pane.
Close finished helpers when their results are collected; saved conversations can be reopened.

[Sub-agent guide](guides/sub-agents.md).

## Follow missions

Missions keep a goal, plan, owner and results together as work moves through the team.
Run `tmux-agents board --watch`, or follow List, Lanes and Timeline on the web and phone.

[Mission guide](guides/missions.md).

## Run shell commands

Use `prefix + C-s` to pick a command from shell history, or `prefix + S` for an interactive shell.
Command output stays available while you inspect the result or continue in the shell.

[Shell guide](guides/shell.md).

## Choose agents and accounts

Claude and Codex integrate with messages, helper lifecycles and chain roles. Other executables have limited support.
Use Codex profiles for separate accounts, and check command access after CLI upgrades.

[Agent guide](guides/agents.md).

## Diagnose delays

Slow shell startup can delay every popup and helper launch. Measure it before changing settings.
The performance guide separates shell costs from list building and popup dispatch.

[Performance guide](guides/performance.md).

## Reference and design

For exact behavior, use the [command reference](reference/commands/README.md), [configuration](reference/configuration/README.md), [board](reference/board/README.md), [mission records](reference/missions/README.md) and [main-sequence format](reference/main-sequence/README.md).

Implementation and recovery notes live in [DESIGN.md](../DESIGN.md). The [tmux-agents skill](../skills/tmux-agents/SKILL.md) and [chain skill](../skills/agent-chain/SKILL.md) describe how agents coordinate.
