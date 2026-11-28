---
name: tmux-agents-setup
description: Install, update or configure tmux-agents for the user, then walk them through a quick start. Use when the user asks to install, set up, update or try tmux-agents, or asks for its quick start or a tour.
---

# Setting up tmux-agents

You are installing tmux-agents for the user and then showing them how to use it. Go step by step and keep the user in the loop:

- Before changing any file outside the tmux-agents checkout, show the exact change and wait for a yes. Back a file up before editing it.
- Never kill, restart or rename the user's tmux sessions. During configuration, only run `tmux source-file` against their tmux server, after they agree. During the quick start, follow the `tmux-agents` skill for the connections, messages and agent launches the user requests.
- Don't install system packages yourself; tell the user the command.

If tmux-agents is already installed (`command -v tmux-spawn` finds it and `tmux list-keys | grep tmux-agents` shows the bindings), still check fzf as below, then skip to the quick start, or to updating if the user asked for that.

## 1. Check

- `tmux -V` is 3.2 or newer, and `git` and `bash` exist. Run `command -v fzf`: the agent list (`prefix + a`) requires it. If missing, give a nonfatal note with `brew install fzf` (macOS) or `apt install fzf` (Debian/Ubuntu). Continue installation; other commands work without it, including the `tmux-connect` fallback picker. Do not install packages yourself.
- The user's shell: `basename "$SHELL"` (fish, zsh, bash).
- Which agents they use: `command -v claude codex`.
- Whether you are inside tmux (`$TMUX` set). The quick start needs tmux.

## 2. Get the code

Clone into `~/.local/share/tmux-agents` unless the user wants another place:

```sh
git clone https://github.com/TheClooneyCollection/tmux-agents.git ~/.local/share/tmux-agents
```

If it is already installed, update the actual installed checkout, not a separate development checkout:

- On a branch, run `git pull --ff-only` there.
- For a detached/tag install, run `git fetch --tags`, then `git checkout <new-tag>` for the new tag the user chooses.

Then run the installer from that same checkout as below to refresh rules and rebuild skill links, including links to the old `skills/claude/` and `skills/codex/` folders.

## 3. Run install.sh

Run `./install.sh --dry-run` from the checkout, summarize what it will link and copy, then run `./install.sh`.

- The installer refuses linked worktrees and destinations or Codex homes outside `$HOME`, even in `--dry-run`. For a trial, use `--home DIR`. Otherwise show what blocked it and ask before re-running with `--force`.
- `skipped ...: exists and isn't a link` means a real file or directory occupies a link destination. Show it and ask before re-running with `--force`, which backs it up as `DEST.bak.YYYYmmddHHMMSS` before creating the link.
- The installer does not migrate the skills CLI canonical copies (such as `~/.agents/skills/`) or its lock metadata. CLI copies and checkout links can coexist and diverge; managing those duplicate sources is outside this installer's scope and remains the user's responsibility.
- If they use more than one Codex account, ask for the homes, and run it with `TMUX_AGENTS_CODEX_HOMES="name=$HOME/.codex-name ..."` so every account gets the skills (including agent-chain) and the real rules file. Create a new profile home before rerunning the installer; setting `CODEX_HOME` or adding a profile mapping alone does not install these files. The query permission is scoped to `tmux-agents chain-config`, not every `tmux-agents` subcommand.

## 4. Configure

One item at a time; skip what is already in place. See [Configuration](../../docs/configuration.md) for user settings, defaults and environment overrides.

1. **tmux.** Add `source-file <checkout>/tmux/tmux-agents.conf` to the user's tmux config (`~/.tmux.conf`, or `~/.config/tmux/tmux.conf` if that is the one they use). If the commands were linked somewhere other than `~/.local/bin`, put `%hidden TMUX_AGENTS_BIN="<that dir>"` on the line before. Then offer to reload it with `tmux source-file <config>`.
2. **PATH.** If `command -v tmux-ask` finds nothing, add `~/.local/bin`: `fish_add_path ~/.local/bin` for fish, or `export PATH="$HOME/.local/bin:$PATH"` in `~/.zshrc` / `~/.bashrc`.
3. **Claude** (if they use it). Merge the `permissions.allow` entries from `<checkout>/integrations/claude/settings.json` into `~/.claude/settings.json`: keep everything already there, add only the missing entries, and write valid JSON with a script (python3 or jq), not by hand.
4. **Agent launch.** Recommend `tmux-agents start claude`, `tmux-agents start codex` or `tmux-agents start PROFILE` inside tmux. The launcher supplies identity pins and turn hooks per process; do not add global hooks to Claude settings or Codex config. It runs in the current pane, keeps the agent's permission defaults and returns to the shell on exit. A Codex wrapper is optional for users who type `codex` directly; it pins identity only and does not enable tracking:
   - fish: copy `<checkout>/integrations/fish/functions/*.fish` into `~/.config/fish/functions/`. If they already have a `codex.fish`, show both and ask.
   - zsh/bash: add `source <checkout>/integrations/sh/codex.sh` to `~/.zshrc` / `~/.bashrc`.
5. **Project launchers.** Ask whether they want help configuring frequently used projects. Ask for an optional Git scan root and store their choice as `@tmux_agents_chain_scan_root` in their tmux config; leaving it unset disables scanning, and no personal path is assumed. If they want project setup, propose candidates from recent/active repositories, the chosen scan root and available user context; let them select and order the list. Ask whether they want a plain shell window, its position and its name (no default name), then offer window names that differ from directory basenames. After the existing file-change approval, use `tmux-agents main-sequence add DIR [name=NAME] [shell] [--at N]` to build the list; preserve existing entries and use `list` to inspect them first. Do not request or add resume IDs during setup. Show `main-sequence list` afterward and explain `add --at N` (1-based positions), `set` and `unset`; see [Project launchers](../../docs/guide.md#project-launchers).
6. **Optional.** Offer to add a line to `~/.claude/CLAUDE.md` and `~/.codex/AGENTS.md`: "Start sub agents with tmux-spawn (the tmux-agents skill), not the built-in sub agents."

## 5. Check it works

In a new shell: `command -v tmux-ask tmux-spawn` finds both, and in tmux `tmux list-keys | grep tmux-agents` shows `prefix + a` and `prefix + A`.

Tell the user that agents already running (you included) won't see the new PATH, wrapper, skill or permissions until they are restarted. Suggest restarting with `tmux-agents start claude` or `tmux-agents start codex` (or their profile) inside tmux and saying "tmux-agents quick start" to continue.

## Other executables

`start`, `tmux-spawn`, chain roles and `chain-config` also accept executable basenames on PATH; configured profiles win over same-named executables. Explain [limited support](../../docs/agents.md) when the user selects one: no automatic tracking, worked time, permission setup, resume or skill integration. No initial spawn task or unknown-main chain prompt is sent. Once it reaches its prompt, the sender must manually send the actual brief with `tmux-ask`; paste followed by Enter may not suit every TUI. Use exact names or pane IDs for connections and explicit `--from` for messages. Main/secondary coordination is not guaranteed, and an untracked child can leave a tracked parent working indefinitely. The tour below describes Claude/Codex.

## 6. Quick start

Walk the user through it one step at a time. Say what to do, then wait for them to do it before the next step. Keep explanations to a sentence or two.

1. **Two agents side by side.** Ask the user to run `tmux-agents start claude` or `tmux-agents start codex` in tmux and tell that agent: "use tmux-agents to open a Codex to your right". If you are already that agent, have them give you that request. Follow the `tmux-agents` skill's identity rules, then use `tmux-spawn codex --from <your-name> --split <your-name> --right --name quick-start` for that explicit request; use the full name it prints. Honor a different agent kind or Codex profile if the user requests one; otherwise follow the same-kind default. Only use a visible split when the user asks for that layout.
2. **Agents talking.** Tell the original agent: "ask the agent you just opened to review <a file in this project>". The agents are already connected. The request appears in the new pane, and the reply comes back to the original agent as a new message. Both panes show `name ⇄ peer` on their top border.
3. **A sub agent.** Ask the original agent: "spawn a sub agent to <a small task, like adding a test>". It runs in a hidden window, and a line above the status bar shows it working.
4. **Watch it.** If fzf is missing, explain that the list shows installation instructions until a key is pressed; continue the command-based tour. Otherwise press `prefix + a`: the agent list with a live preview. Arrow keys move, Enter opens the agent in a popup where you can answer it or give direction, `prefix + d` goes back to the list, and `prefix + d` again closes it.
5. **Needs you.** If a sub agent waits for permission the line turns red; if it explicitly needs your attention or opens a question dialog, amber. Open it from the list to answer.
6. **Clean up.** The parent closes its sub agents when it is done with them. You can close one yourself with `ctrl-x` in the list, or every finished one with `ctrl-d`.
7. **A team.** In a new tmux window, run `tmux-agents start chain` and give the main a goal. In another pane, `tmux-agents board --watch` shows its missions, owners and progress. An agent already running claims main with `tmux-agents role main --from <its-name>`.

For an independent top-level agent, the user can split the pane manually and run `tmux-agents start codex` in the new pane, then ask an agent to connect them. For a new chain, `tmux-agents start chain [DIR] [--main AGENT] [--interface AGENT] [--worker AGENT]` opens a window in DIR (default current directory); `--secondary` is an alias for `--interface`. The seven roles are main, designer, interface, worker, reviewer, runner and researcher. See [Configuration](../../docs/configuration.md) for agent and model defaults; run `tmux-agents chain-config --args --sources` standalone to inspect settings. The agent-chain skill explains role startup and instruction-file preferences; an existing agent receiving "start the chain" remains main. Other executables require the manual brief described above. Codex mains report progress at the beginning of each user request because Codex has no turn-start hook. Agents launched without hooks show `-` with no worked time; they can still exchange messages.

Finish by pointing them to the [guide](../../docs/guide.md) for the full command list and [Configuration](../../docs/configuration.md) for more than one Codex account.
