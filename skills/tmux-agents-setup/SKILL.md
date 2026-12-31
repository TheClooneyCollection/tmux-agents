---
name: tmux-agents-setup
description: Install, update or configure tmux-agents for the user, then walk them through a quick start. Use when the user asks to install, set up, update or try tmux-agents, or asks for its quick start or a tour.
---

# Setting up tmux-agents

Configure it for the user, then guide them through daily use.

- For every file change outside the checkout, show the exact diff or lines, ask once for approval, then back up existing files, apply the change yourself and verify it. Batch related changes into one approval; skip settings already correct. This includes installer writes and every required or optional configuration item below.
- Never kill, restart or rename the user's tmux sessions. During configuration, only run `tmux source-file` against their server, after approval; for requested tour launches and messages, follow [tmux-agents](../tmux-agents/SKILL.md).
- Never install system packages yourself; give the user the command.

Already installed (`command -v tmux-spawn` and `tmux list-keys | grep tmux-agents` succeed): still check fzf, then follow [quick-start.md](quick-start.md), or step 2 for an update. For a configuration request, continue at step 4.

## 1. Check

Confirm `tmux -V` is 3.2 or newer and `git`, `bash` and `curl` exist (the installer downloads the release's `tmux-agents-rs` binary; off a release tag, or for a platform without a prebuilt binary, it needs `cargo` to build it instead); identify the shell with `basename "$SHELL"`, available agents with `command -v claude codex`, and whether `$TMUX` is set. The tour needs tmux. Check `command -v fzf`: if missing, give `brew install fzf` (macOS) or `apt install fzf` (Debian/Ubuntu), then continue; only the agent list requires it.

## 2. Get the code or update

Clone with `git clone https://github.com/TheClooneyCollection/tmux-agents.git ~/.local/share/tmux-agents`, unless the user chooses another location. For updates, use the actual installed checkout: `git pull --ff-only` on a branch, or `git fetch --tags` then `git checkout <new-tag>` for the user's chosen tag on a detached install. Confirm the checkout and revision before installing from it.

## 3. Run install.sh

Run `./install.sh --dry-run` there; show its planned links and copies for approval, then run `./install.sh` and check the reported destinations. Set `TMUX_AGENTS_MIGRATE=1` (converts the state files to the 4.0 formats, after a backup) only when the user asks for it; see `docs/guides/install.md`.

- Rerun it after every update: the binary belongs to the checked-out release. If it stops because it can neither download nor build `tmux-agents-rs`, give the user the Rust install command from [rustup.rs](https://rustup.rs) and rerun.
- Linked worktrees and destinations or Codex homes outside `$HOME` are refused, even in dry-run mode. Use `--home DIR` for a trial; explain a refusal before proposing `--force`.
- A real file at a link destination needs an approved `--force`, which backs it up as `DEST.bak.YYYYmmddHHMMSS`.
- For several Codex accounts, collect their homes and install for each via `TMUX_AGENTS_CODEX_HOMES`; follow [More than one Codex account](../../docs/guides/agents.md#more-than-one-codex-account) and [Installation](../../docs/guides/install.md). Verify each home's skills and rules.

## 4. Configure

Use the approval, backup, agent-applies and verification workflow above for **every** item, including optional ones. Read [Configuration](../../docs/reference/configuration/README.md) for settings; prepare related edits together.

1. **Required tmux config.** Edit the active `~/.tmux.conf` or `~/.config/tmux/tmux.conf` to add `source-file <checkout>/tmux/tmux-agents.conf`. When commands are outside `~/.local/bin`, place `%hidden TMUX_AGENTS_BIN="<that dir>"` before the source line. Include `tmux source-file <config>` in the approval and reload only after a yes; verify the bindings.
2. **Required PATH.** If `command -v tmux-ask` fails, configure the command directory yourself: `fish_add_path ~/.local/bin` for fish, or `export PATH="$HOME/.local/bin:$PATH"` in `~/.zshrc` / `~/.bashrc` (use the actual install directory). Show the exact command or edit before approval, back up affected existing configuration, and verify in a new shell.
3. **Required for Claude users.** Merge missing `permissions.allow` entries from `<checkout>/integrations/claude/settings.json` into `~/.claude/settings.json` using a script (python3 or jq). Preserve existing settings; verify valid JSON and that every required entry is present.
4. **Launch.** Recommend `tmux-agents start claude`, `tmux-agents start codex` or `tmux-agents start PROFILE` inside tmux for per-process pins and hooks. For direct `codex` users who want the optional identity-only wrapper, apply and verify the shell-specific files described in [Installation](../../docs/guides/install.md) through the same approval workflow; if `codex.fish` or an equivalent wrapper already exists, show both versions and ask before overwriting, then back it up and apply the approved change yourself.
5. **Optional, skippable.** Offer roles and the sub-agent instruction together. For roles, follow [tmux-agents-roles](../tmux-agents-roles/SKILL.md), prepare the exact live commands and persistent config lines before approval, then apply and verify them (helpers hand live setters to main). For the instruction, offer to write “Start sub agents with tmux-spawn (the tmux-agents skill), not the built-in sub agents.” into `~/.claude/CLAUDE.md` and the applicable Codex home's `AGENTS.md`; verify the saved line.

## 5. Check it works

In a new shell, verify `command -v tmux-ask tmux-spawn` finds both; in tmux, `tmux list-keys | grep tmux-agents` must show `prefix + a` and `prefix + A`.

Tell the user running agents (including you) need restarting to see new PATH, wrappers, skills or permissions. Suggest restarting with `tmux-agents start claude`, `tmux-agents start codex` or their profile, then saying “tmux-agents quick start”.

Quick start: follow [quick-start.md](quick-start.md).
