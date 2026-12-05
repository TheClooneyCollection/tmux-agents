# Project launchers

## Project launchers

`main-sequence` and `chain` share `${XDG_CONFIG_HOME:-$HOME/.config}/tmux-agents/projects`, falling back to `~/.config/tmux-main-sequence/projects` only while the new file is absent. An explicit config setting overrides both. Writes preserve fallback content in the new file, leaving the old one untouched. See [Project launchers](../../guides/workspace.md#project-launchers) for fields and editing commands.

The scan root has no default. When neither environment nor option supplies a nonempty root, the picker lists only the current directory and configured projects. Set `@tmux_agents_chain_scan_root` to a directory you choose to enable scanning at depths 1 and 2. No personal project paths are built in. Session `main` is the only session-name default.

`TMUX_MAIN_SEQUENCE_SOCKET` selects a named server before launching; remaining options are read from that server. Its option fallback is read on the caller's server. The custom agent command is a compatibility setting: it runs through the configured shell and does not receive chain-role or resume flags. The picker uses `tmux-agents start chain --new-window`; main-sequence uses `tmux-agents start main`. Choose roles through the existing chain settings. `shell` and `command=CMD` records open plain windows and ignore `resume` with a warning. Command records use the server's `default-shell` (then `$SHELL`, then `/bin/sh`) to run the command and leave the same shell interactive after it exits. A per-row command takes precedence over the custom agent command setting.

For `--main-resume`, Claude session existence is checked under `${CLAUDE_CONFIG_DIR:-$HOME/.claude}/projects/<directory-key>/<ID>.jsonl`, where nonalphanumeric directory characters become hyphens. Codex checks rollout files beneath `${CODEX_HOME:-$HOME/.codex}/sessions`; configured Codex profiles use their mapped home. Missing files warn and start fresh. No new Claude-profile configuration is introduced.

## Project base branch

Put `.tmux-agents.conf` at the Git worktree root to choose the chain's base branch:

```ini
[chain]
    baseBranch = dev
```

Commit this file so new clones and worktrees inherit the policy. Without the file or key, the base is `main`; tmux-agents itself sets `dev`. Read it with `git config --file .tmux-agents.conf --get chain.baseBranch` from the root. Use a branch name, not an `origin/` ref. Invalid branch names stop mission dispatch.

Mission send briefs name this branch as the independent starting point and interface rebase/landing target, including follow-ups to a live interface. Sub-missions record it as `base-branch`. Without `--base`, `--from-parent` instead records the parent branch as `base-branch` and its tip as `base-commit`, while retaining the project landing target. `mission send --base BRANCH` overrides the project setting for that dispatch, including live-interface follow-ups. It validates the branch name with `git check-ref-format` and records the explicit value as `base-branch` on a new sub-mission. With both `--base` and `--from-parent`, the stored `base-branch` is the explicit landing target and `base-commit` remains the parent tip; the brief names both. Below the helper limit, `--from-parent` is ignored (existing behavior). Repeat the option on subsequent sends that need the override. Other mission commands reject `--base`. The board compares against the local base ref, then its `origin` remote ref if absent, without fetching. A missing base ref yields only commits explicitly mentioned in mission logs. `origin/HEAD` does not override this setting.
