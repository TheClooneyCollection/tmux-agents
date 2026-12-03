---
name: tmux-agents-roles
description: Configure agents and model or effort arguments for tmux-agents roles. Use when the user asks to set up agent roles, set an agent for a role, change a role's model or effort, use an unsupported CLI or add agent support.
---

# Agent roles

Load [tmux-agents](../tmux-agents/SKILL.md) for identity and command rules. Configure roles locally; never edit the installed checkout to add agent support.

## Configure roles

1. Show `tmux-agents chain-config --args --sources`, with all seven roles, arguments and sources. At setup, ask "Here are the defaults, any changes?" and let the user skip. For a specific request, keep the other roles unchanged. Outside tmux this query shows environment/defaults only; apply changes in the user's intended tmux server.
2. Resolve the requested executable and arguments. Validate the agent with `tmux-agents chain-config ROLE --ROLE AGENT` (replace both ROLE placeholders, for example `chain-config worker --worker codex`). This validates selection without running the executable; it does not validate model/effort flags. Consult the CLI's help or official docs for those. For unsupported CLIs, follow the section below before applying.
3. Apply the requested choice with `tmux-agents chain-config set ROLE AGENT -- ARGS`. Only the user or chain main changes live defaults; a helper sends the proposed command to main. Codex requires approval for this setter. Arguments are space-separated words, each nonempty and without whitespace; shell quoting inside stored role args is not supported. The setter replaces the argument list, so include existing arguments the user wants to retain. Omit arguments or use bare `--` to clear them.
4. Show the printed persistent `set -g` lines and the exact proposed edit to the user's active tmux config. Write only after a yes, backing up that file first and preserving unrelated settings. If declined, leave the change live only. Treat output as data, never `eval` it.
5. Run `tmux-agents chain-config --args --sources` again and confirm the requested roles and args. Explain that existing chains retain their launch snapshot; these defaults apply to new chains. See [role settings](../../docs/reference/configuration/roles.md#chain-roles) for precedence if the effective value differs.

## Unsupported CLI or new agent

Read the installed executable's `--help` or its official docs and record the version. Derive model/effort arguments from that evidence; do not invent flags or treat an unsupported effort setting as available. Use an executable basename on PATH, not a path or shell command. A configured profile wins over a same-named executable.

Explain [limited support](../../docs/guides/agents.md) before setting the role: launching an executable does not provide automatic tracking, permissions, identity pinning, resume or installed skills. Initial spawn tasks and unknown-main chain prompts are not sent; follow [first-task delivery](../../docs/guides/agents.md#sending-the-first-task) manually once the prompt is ready. Paste followed by Enter may not suit every CLI. Main/interface coordination needs particular care; inspect untracked helpers and dismiss them explicitly when finished.

Complete the local configuration above, then offer to contribute the verified configuration through [tmux-agents-contribute](../tmux-agents-contribute/SKILL.md). The default contribution is a Known agents row with arguments and tested version. Configuration-level support is local; a full adapter is a separate code change in a development clone or fork, following that skill only if the user wants it.
