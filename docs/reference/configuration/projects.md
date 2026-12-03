# Project launchers

## Project launchers

`main-sequence` and `chain` share `${XDG_CONFIG_HOME:-$HOME/.config}/tmux-agents/projects`, falling back to `~/.config/tmux-main-sequence/projects` only while the new file is absent. An explicit config setting overrides both. Writes preserve fallback content in the new file, leaving the old one untouched. See [Project launchers](../../guides/workspace.md#project-launchers) for fields and editing commands.

The scan root has no default. When neither environment nor option supplies a nonempty root, the picker lists only the current directory and configured projects. Set `@tmux_agents_chain_scan_root` to a directory you choose to enable scanning at depths 1 and 2. No personal project paths are built in. Session `main` is the only session-name default.

`TMUX_MAIN_SEQUENCE_SOCKET` selects a named server before launching; remaining options are read from that server. Its option fallback is read on the caller's server. The custom agent command is a compatibility setting: it runs through the configured shell and does not receive chain-role or resume flags. The picker uses `tmux-agents start chain`; main-sequence uses `tmux-agents start main`. Choose roles through the existing chain settings. `shell` and `command=CMD` records open plain windows and ignore `resume` with a warning. Command records use the server's `default-shell` (then `$SHELL`, then `/bin/sh`) to run the command and leave the same shell interactive after it exits. A per-row command takes precedence over the custom agent command setting.

For `--main-resume`, Claude session existence is checked under `${CLAUDE_CONFIG_DIR:-$HOME/.claude}/projects/<directory-key>/<ID>.jsonl`, where nonalphanumeric directory characters become hyphens. Codex checks rollout files beneath `${CODEX_HOME:-$HOME/.codex}/sessions`; configured Codex profiles use their mapped home. Missing files warn and start fresh. No new Claude-profile configuration is introduced.
