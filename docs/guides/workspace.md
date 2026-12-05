# Start and restore a workspace

Use one main agent as your point of contact and let it bring in helpers for each mission. Save your project windows when you want to return to the same workspace.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../brand/hero-w03-dark.png">
    <img src="../brand/hero-w03-light.png" width="480" alt="A main agent sending work to three helper agents and receiving their replies">
  </picture>
  <br><sub><b>Mission control: one main, every helper on track</b></sub>
</p>

## Starting agents

From your project directory, choose an agent, your configured main, or a new team window. Outside tmux, `start` creates or reuses a session named after the directory and attaches when stdin and stdout are terminals; redirected launches print the pane ID and leave the session running. Inside tmux, agent and role launches use the current pane; a chain opens a new window:

```sh
tmux-agents start codex
tmux-agents start main
tmux-agents start chain ~/projects/example
tmux-agents chain
tmux-agents chain-config --args --sources
```

- `start` and `start chain` run in the current pane; `start chain --new-window` opens a separate window.
- `chain` opens a project picker. Configure a scan root if you want it to find repositories beyond your saved projects.
- Tell an existing agent “start the chain” to keep that agent as main.
- Check `chain-config` before launching to see which agents and model arguments each role uses.
- Use `tmux-agents status --notes` to orient yourself and read progress after returning. Add `--handoff` when you want to read the handoff document.

Details: [launch and resume options](../reference/commands/lifecycle.md#starting-agents), [role settings](../reference/configuration/roles.md#chain-roles).

## Project launchers

`tmux-agents main-sequence` restores your ordered project windows. Each main opens beside a project board and shell; separate client sessions let people choose windows independently.

The shared file is `~/.config/tmux-agents/projects` (or the XDG config directory). For example:

```text
~ name=dashboard command="tmux-agents board --watch"
~ name=home
~/projects/example name=example
"~/projects/two words" name="two words" shell
```

Use the editing commands to adjust it:

```sh
tmux-agents main-sequence list
tmux-agents main-sequence diff
tmux-agents main-sequence diff --json
tmux-agents main-sequence add ~/projects/example name=example
tmux-agents main-sequence add ~ name=dashboard command="tmux-agents board --watch" --at 1
tmux-agents main-sequence set dashboard command="tmux-agents board --watch"
tmux-agents main-sequence unset dashboard command
tmux-agents main-sequence set example resume=11111111-1111-4111-8111-111111111111
tmux-agents main-sequence unset example resume
tmux-agents main-sequence --no-attach
tmux-agents main-sequence --add-missing
```

Window changes and the latest main conversation are saved automatically after the sequence starts. Rejoining retains existing windows; `--add-missing` opens saved windows that are absent.

Run `main-sequence diff` to compare saved configuration with the live group without changing either. It reports window order, names, directories and conversation differences, with fix hints where available; `--json` returns structured results.

Details: [row grammar, autosave and diff results](../reference/main-sequence/README.md), [launcher settings](../reference/configuration/projects.md#project-launchers).
