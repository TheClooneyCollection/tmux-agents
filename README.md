<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/aurora-header-dark.png">
    <img src="docs/brand/aurora-header-light.png" alt="tmux-agents" width="640">
  </picture>
</p>

<p align="center"><b>Run teams of coding agents on missions, with every conversation within reach without getting overwhelmed.</b></p>

<p align="center">
  <a href="https://github.com/TheClooneyCollection/tmux-agents/actions/workflows/ci.yml"><img src="https://github.com/TheClooneyCollection/tmux-agents/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="https://github.com/TheClooneyCollection/tmux-agents/releases/latest"><img src="https://img.shields.io/github/v/release/TheClooneyCollection/tmux-agents" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/TheClooneyCollection/tmux-agents" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/tmux-3.2%2B-1BB91F?logo=tmux&logoColor=white" alt="tmux 3.2+">
</p>

English | [简体中文](README.zh-CN.md)

<p align="center"><img src="docs/shots/main-driving-four-missions.png" width="640" alt="Main chat on the left driving four missions, mission board at the top right, shell at the bottom right"></p>

<p align="center">Talk to the main agent while the board tracks the team's missions.</p>

- **One main conversation, teams at work behind the scenes.** Give the main a goal; it coordinates missions and the helpers doing the work.
- **Keep every conversation within reach.** Preview, open and steer agents in real tmux panes whenever you need them, without feeling overwhelmed.
- **See what is happening.** Follow progress on the board and open any agent's pane when you want to step in.
- **The right agent for each job.** Set the agent and model per role: Opus to plan, Codex to build, Haiku to watch CI.
- **Optimized for cost.** Easy tasks run on cheap models, and the main stays lean while each mission's agents do the heavy lifting in their own panes.
- **Keep it local.** One binary on top of tmux, with persistent state in plain files and an optional web board.

Claude and Codex have full support; your coding agent can easily [configure support for other agents](docs/guides/agents.md) with the tmux-agents-roles skill.

## Install

Ask your coding agent:

> Install tmux-agents for me by following https://github.com/TheClooneyCollection/tmux-agents/blob/main/skills/tmux-agents-setup/SKILL.md

To choose agents and model arguments for each role, ask for the [tmux-agents-roles](skills/tmux-agents-roles/SKILL.md) skill.

### By hand

Requires tmux 3.2+ and, for the agent list and command picker, fzf. The installer needs bash, and curl for the release binary or cargo to build it.

```sh
git clone https://github.com/TheClooneyCollection/tmux-agents.git
cd tmux-agents
./install.sh            # --dry-run to see what it does first
```

Every command runs in one binary, `tmux-agents-rs`. On a release tag, the installer fetches the prebuilt binary for your platform and checks its SHA-256. Otherwise it builds it with `cargo`, and stops if it can do neither.

Follow the installer's printed steps to configure tmux, PATH and Claude permissions. The installer also adds [shell completions and a manual page](docs/guides/install.md#shell-completions-and-manual-page). See [installation and upgrades](docs/guides/install.md) for details and skills CLI installation.

## Quick start

1. Run `tmux-agents start chain` in your project directory. It starts main in the current pane; use `--new-window` for a separate team window; outside tmux, it creates or attaches to a session named after the project.
2. In another pane, run `tmux-agents board --watch` to see active work in this project. Press `c` for the full project (`--current-all`) and `p` to return.
3. Give the main a goal, such as “add parser tests and arrange a review”. Watch it open missions and spawn helpers on the board.
4. Press `prefix + a` to preview a helper, or open it to give direction.

The sh and fish wrappers pin a pane ID without assigning an agent name. MCP returns `unnamed_pane` in an unnamed pane. After quitting `codex`, run `tmux-agents start codex` from the same pane’s shell. If the wrapper ID is still unnamed and unclaimed, the new session gets a fresh ID.

## How I use it

### One main, several missions

I keep a main agent for each project. I give it a few goals, such as adding tests, reviewing a change and following CI, and let it coordinate several missions. The board sits beside our conversation so I can see who is working and who needs me.

### Step in when it helps

The board gives me the overview. prefix + a gives me a live preview of individual helpers; I open a pane when I want to answer a question or change direction.

<p align="center"><img src="docs/mission-board.png" width="640" alt="Main agent beside the live mission board"></p>

### Come back to the same workspace

I run tmux-agents main-sequence to reopen my projects with their main conversations, boards and shells. It saves window order and current main conversations along the way.

When I leave my desk, the read-only web board lets me check progress on my phone over Tailscale. I also direct the team from my phone through Claude Code Remote Control, using `/rc` in the main Claude conversation. [Set up the phone board](docs/guides/missions.md#phone-board).

<p align="center"><img src="docs/web-board-phone.png" width="220" alt="Check mission progress from a phone"></p>

## More

The following three commands are experimental. They have been tested with stub agents and their behaviour may change.

- [Push delivery, peers, peek and status outside tmux with `tmux-agents run AGENT [ARGS...]`](docs/guides/mcp.md#run).
- [Watch a running wrapper or take control with `tmux-agents attach [--input] NAME`](docs/guides/mcp.md#attach).
- [MCP setup](docs/guides/mcp.md) for Claude Desktop, Claude Code and Codex.

- [Guide](docs/guide.md): missions, messages, navigation and commands.
- [Configuration](docs/reference/configuration/README.md): shortcuts, roles and Codex accounts.
- Agent support: Claude and Codex have full support; your coding agent can easily [configure support for other agents](docs/guides/agents.md) with the tmux-agents-roles skill.
- [Performance](docs/guides/performance.md): help if popups feel slow.

## Contributing

`main` is the stable branch. Branch from `dev` and target `dev` with pull requests.

Chain tooling uses [the project base branch](docs/reference/configuration/projects.md#project-base-branch), default `main`; this repository sets `dev` in `.tmux-agents.conf`.

Contributions are more than welcome: bug reports, docs fixes, new features, or [full support for another agent](docs/guides/agents.md#contributing-full-support).

- Open an issue to discuss larger changes before a PR.
- Read [AGENTS.md](AGENTS.md) for the testing rules: tests run on their own tmux socket with stub agents, never your tmux server or a real Claude or Codex session.
- Build the binary, then run the Rust checks and the suites before opening a PR:

```sh
(cd rust && cargo build --release)
/bin/bash ci/rust.sh
for t in tests/*.sh; do /bin/bash "$t" </dev/null || echo "FAILED $t"; done
python3 ci/docs.py
```

- Use conventional commits, such as `feat(scope): ...`, `fix(scope): ...` or `docs(scope): ...`.
- Make every README change in both languages; `ci/docs.py` checks that they match.

## License

MIT, see [LICENSE](LICENSE).
