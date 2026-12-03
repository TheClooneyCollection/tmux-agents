<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/aurora-header-dark.png">
    <img src="docs/brand/aurora-header-light.png" alt="tmux-agents" width="640">
  </picture>
</p>

<p align="center"><b>Run teams of coding agents on missions, with every conversation visible in tmux.</b></p>

<p align="center">
  <a href="https://github.com/TheClooneyCollection/tmux-agents/actions/workflows/ci.yml"><img src="https://github.com/TheClooneyCollection/tmux-agents/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="https://github.com/TheClooneyCollection/tmux-agents/releases/latest"><img src="https://img.shields.io/github/v/release/TheClooneyCollection/tmux-agents" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/TheClooneyCollection/tmux-agents" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/tmux-3.2%2B-1BB91F?logo=tmux&logoColor=white" alt="tmux 3.2+">
</p>

English | [简体中文](README.zh-CN.md)

**Contents:** [Core ideas](#core-ideas) · [Screenshots](#screenshots) · [Run a team](#run-a-team) · [Install](#install) · [Quick start](#quick-start) · [Configuration](#configuration) · [Common use cases](#common-use-cases) · [Keys](#keys) · [Commands](#commands) · [Contributing](#contributing)

- **Lead a team.** Talk to a main agent that coordinates [missions and their owners](docs/guide.md#project-missions), with workers, reviewers, runners and researchers chosen through [configured roles](docs/guide.md#sub-agents).
- **Follow every mission.** The [live board](docs/guide.md#mission-board) shows each mission's tagged agents, models, states and progress: `tmux-agents board --watch`.
- **Step in anytime.** [Preview helpers](docs/guide.md#watch-and-navigate), answer prompts or [open an agent's pane](docs/guide.md#opening-an-agent) to give direction.
- **Keep context.** Check [team status](docs/guide.md#status-and-resuming), exchange [quiet progress notes](docs/guide.md#how-messages-flow) and [reopen saved conversations](docs/guide.md#close-and-reopen).

Claude and Codex have full support; other agents have [limited support](docs/agents.md). Contributions are more than welcome, see [Contributing](#contributing).

## Core ideas

- **Calm by default, yet always traceable.** The [board](docs/guide.md#mission-board) shows each mission and its agent tree; history, done missions and hidden agents are a key away.
- **Visible and steerable.** Every agent is a real tmux pane you can see ([`prefix + a`](docs/guide.md#watch-and-navigate)), open, answer or redirect at any time.
- **Cheap to run.** The main agent only coordinates at a high level. The rest of the work goes to [role agents](docs/guide.md#sub-agents) on models sized for each job, and progress travels as [quiet notes](docs/guide.md#how-messages-flow), not full replies.
- **Local and plain.** Persistent state is files on disk and the tools are scripts on top of tmux: no database or separate service to manage. The optional web board listens only when you ask for it.

## Screenshots

<p align="center">
  <img src="docs/mission-board.png" width="640" alt="Mission board with missions, tagged agents, agent models, states and latest progress">
</p>

<p align="center">Talk to your main agent (left pane) while the live board (right pane) tracks the team’s missions.</p>

<details>
<summary>More screenshots: messages between agents, the agent list and the web board</summary>

<p align="center">
  <img src="docs/message-request.png" width="360" alt="A request from Claude arriving in Codex's pane">
  <img src="docs/message-reply.png" width="360" alt="Codex's reply arriving back in Claude's pane">
</p>

<p align="center">Claude asks Codex for a review, and the reply comes back as a new message.</p>

<p align="center">
  <img src="docs/agent-list.png" width="360" alt="The agent list: sub agents with their status and parent, and a live preview of the selected one">
  <img src="docs/popup.png" width="360" alt="A hidden Codex sub agent opened in a popup from the list">
</p>

<p align="center"><code>prefix + a</code> lists your sub agents and hidden members with a live preview; members show <code>member of</code> their owner. Open one in a popup to answer it or give direction.</p>

<p align="center">
  <img src="docs/web-board.png" width="480" alt="The read-only web mission board on a desktop">
  <img src="docs/web-board-phone.png" width="180" alt="The read-only web mission board on a phone">
</p>

<p align="center">The read-only web board, on a desktop and on a phone over Tailscale.</p>

</details>

## Run a team

Start a team, then watch it:

```sh
tmux-agents start chain
tmux-agents board --watch
```

Pick a project, Running or All projects; share the current scope, layout and open dossier in the URL, and use browser Back/Forward to return.

The web board offers **List**, **Lanes** and **Timeline**, shared light/dark themes, and emoji-and-name agent chips, and mission dossiers with goals, a Team timeline filter and readable docs.

Register existing docs with `mission add/set --doc PATH` and worktrees with `--worktree PATH`; both resolve from your current directory. The [mission guide](docs/guide.md#project-missions) explains stored paths and removal. Unavailable web docs explain why and link back to the dossier.

Done agents fold by default. An unfinished mission with only done agents keeps its most recently active agent visible. Press `d` in watch or use **Show done agents** on the web to reveal all.

Press `r` in watch (or use `--running`) to show active work across projects: working, needs-you, permission and message-waiting agents with their ancestors. Missions need active work in a tagged agent or owner tree; idle-only projects disappear.

To check the read-only board from your phone (Python 3 required):

```sh
tmux-agents board --serve 8765
tailscale serve --bg http://127.0.0.1:8765
```

Add `--watch` to the first command to keep the terminal board open too; its footer shows the address, and quitting watch stops the server. Run the second command in another terminal, then open Tailscale's printed HTTPS URL on your phone. The board binds only to `127.0.0.1` (default port `8765`); tmux-agents never runs Tailscale itself. See the [board views and history](docs/guide.md#mission-board) and [Tailscale Serve documentation](https://tailscale.com/docs/reference/tailscale-cli/serve).

A chain is your team: one main agent you talk to, plus the helpers it spawns by role.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/hero-w03-dark.png">
    <img src="docs/brand/hero-w03-light.png" width="480" alt="A main agent sending work to three helper agents and receiving their replies">
  </picture>
  <br><sub><b>Mission control: one main, every helper on track</b></sub>
</p>

## Install

Ask Claude Code or Codex:

> Install tmux-agents for me by following https://github.com/TheClooneyCollection/tmux-agents/blob/main/skills/tmux-agents-setup/SKILL.md

### By hand

Requires tmux 3.2+, bash and, for the agent list and command picker, fzf.

```sh
git clone https://github.com/TheClooneyCollection/tmux-agents.git
cd tmux-agents
./install.sh            # --dry-run to see what it does first
```

Follow the installer's printed steps to configure tmux, PATH and Claude permissions. See [installation and upgrades](docs/guide.md#installation) for details and skills CLI installation.

### If popups feel slow

Ask your agent to “find out why tmux-agents is slow”, or follow the [performance guide](docs/performance.md).

## Quick start

In tmux:

1. Run `tmux-agents start chain`. It opens a window for the team with the main agent ready.
2. In another pane, run `tmux-agents board --watch` to keep the live board open.
3. Give the main a goal, such as “add parser tests and arrange a review”. Watch it open missions and spawn helpers on the board.
4. Press `prefix + a` to preview a helper, or open it to give direction.

Use `tmux-agents start main` to launch the configured main in the current pane, or `tmux-agents start main -- --resume ID` to resume Claude. Role launches use the configured agent and arguments with the exact name `<project>-<role>`; `--name NAME` overrides it and `-- ARGS` replaces role arguments. For an explicit agent, use `tmux-agents start AGENT --role ROLE`.

Check configured roles and model arguments with `tmux-agents chain-config --args`. See [starting agents](docs/guide.md#starting-agents).

For daily use, reopen your projects and their main agents with `tmux-agents main-sequence`, which [automatically saves your window order and current main conversations](docs/guide.md#project-launchers), then restores each main beside its project board and a shell. Run `tmux-agents main-sequence diff` to compare the saved configuration with the live group without changing either.

## Configuration

See [settings and defaults](docs/configuration.md), including shortcuts, chain roles and Codex accounts.

## Common use cases

- **Lead a team:** “plan the parser rewrite and have a worker add tests”. The main opens a mission and hands it to helpers; follow it with `tmux-agents board --watch`. [Project missions](docs/guide.md#project-missions).
- **Second opinion:** “connect codex and ask it to review this diff”. [Connecting agents](docs/guide.md#connecting-agents).
- **Reopen a workspace:** launch teams, shells and command windows in your configured order. [Project launchers](docs/guide.md#project-launchers).
- **Follow CI:** `tmux-agents ci --watch` summarizes GitHub Actions results. [Checking CI](docs/guide.md#checking-ci).
- **Project commands:** `prefix + C-s` picks or runs a command; `prefix + S` opens a shell. [Shell panes](docs/guide.md#shell-panes).

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/hero-s01-dark.png">
    <img src="docs/brand/hero-s01-light.png" width="360" alt="Four agent teams, each a group of tmux panes, passing messages between them">
  </picture>
  <br><sub><b>Agent chaos: scattered sessions, crossed wires</b></sub>
</p>

## Keys

| Key | Action |
| --- | --- |
| `prefix + a` | Agent list with live preview |
| `prefix + A` | Connect panes |
| `prefix + C-s` | Pick or type a command |
| `prefix + S` | Open a shell popup |
| `prefix + d` | Leave the popup, keeping its pane running; close the list when in it |

In the list: `enter` opens an agent, `ctrl-o` jumps to it, and `ctrl-x` dismisses it. See [navigation](docs/guide.md#watch-and-navigate) and [status indicators](docs/guide.md#states-and-worked-time).

## Commands

`tmux-ask` and `tmux-spawn`: choose one message source: positional text, stdin, or `--message-file`. Positional text plus non-empty stdin is an error; empty stdin is allowed, and an open idle pipe is not awaited. Stdin-only input must finish within two seconds; input is read before queue locks, whose acquisition times out after five seconds. See [brief delivery](docs/agents.md#sending-the-first-task).

Agents run the messaging and helper commands for you. Each command takes `--help`; see the [command reference](docs/guide.md#commands). Implementation details live in [DESIGN.md](DESIGN.md).

## Contributing

`main` is the stable branch and moves to release tags. It also takes any change the user approves for `main` (docs, skills or code). Those changes land on `main` with `git merge --ff-only`, then `dev` is rebased onto `main`. Without user approval, changes land on `dev` and reach `main` through a release. Development happens on `dev`; branch from `dev` and target it with pull requests.

Contributions are more than welcome: bug reports, docs fixes, new features, or [full support for another agent](docs/agents.md#contributing-full-support).

- Open an issue to discuss larger changes before a PR.
- Read [AGENTS.md](AGENTS.md) for the testing rules: tests run on their own tmux socket with stub agents, never your tmux server or a real Claude or Codex session.
- Run the suites before opening a PR:

```sh
for t in tests/*.sh; do /bin/bash "$t" </dev/null || echo "FAILED $t"; done
python3 ci/docs.py
```

- Use conventional commits, such as `feat(scope): ...`, `fix(scope): ...` or `docs(scope): ...`.
- Make every README change in both languages; `ci/docs.py` checks that they match.

## License

MIT, see [LICENSE](LICENSE).
