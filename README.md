# tmux-agents

English | [简体中文](README.zh-CN.md)

Run Claude and Codex agents in tmux panes you can watch, message and reopen.

- **See the work.** [Preview each sub agent](docs/guide.md#watch-and-navigate), answer prompts and give direction mid-task.
- **Work together.** [Connect agents](docs/guide.md#connecting-agents) to send tasks and receive replies across panes or projects.
- **Pick it up later.** [Reopen saved conversations](docs/guide.md#close-and-reopen) after closing a helper.

Claude and Codex have full support; other agents have [limited support](docs/agents.md).

## Screenshots

<p align="center">
  <img src="docs/message-request.png" width="49%" alt="A request from Claude arriving in Codex's pane">
  <img src="docs/message-reply.png" width="49%" alt="Codex's reply arriving back in Claude's pane">
</p>

<p align="center">Claude asks Codex for a review, and the reply comes back as a new message.</p>

<p align="center">
  <img src="docs/agent-list.png" width="49%" alt="The agent list: sub agents with their status and parent, and a live preview of the selected one">
  <img src="docs/popup.png" width="49%" alt="A hidden Codex sub agent opened in a popup from the list">
</p>

<p align="center"><code>prefix + a</code> lists your sub agents with a live preview. Open one in a popup to answer it or give direction.</p>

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

## Configuration

See [settings and defaults](docs/configuration.md), including shortcuts, chain roles and Codex accounts.

## Quick start

In a tmux shell:

```sh
tmux-agents start claude
```

Ask it to “spawn a Codex sub agent to add tests for the parser”. Press `prefix + a` to watch, Enter to open its pane, and `prefix + d` to return. Say “tmux-agents quick start” for a guided tour.

## Common use cases

- **Second opinion:** “connect codex and ask it to review this diff”. [Connecting agents](docs/guide.md#connecting-agents).
- **A coordinated team:** “start the chain”. A main agent talks to you, a designer plans with you, and an interface dispatches workers after approval. [Starting a chain](docs/guide.md#starting-agents).
- **Project commands:** `prefix + C-s` picks or runs a command; `prefix + S` opens a shell. [Shell panes](docs/guide.md#shell-panes).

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

Agents run the messaging and helper commands for you. Each command takes `--help`; see the [command reference](docs/guide.md#commands). Implementation details live in [DESIGN.md](DESIGN.md).

## License

MIT, see [LICENSE](LICENSE).
