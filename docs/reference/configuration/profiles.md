# Codex profiles

## Codex profiles

First create and sign in to each Codex home using Codex's own setup. Map profile names to those existing directories. From a tmux shell:

```sh
tmux set -g @tmux_agents_codex_homes "work=$HOME/.codex-work"
```

To persist the setting, add this to `~/.tmux.conf`:

```tmux
set -g @tmux_agents_codex_homes "work=$HOME/.codex-work"
```

Use space-separated `name=path` pairs for several profiles. An environment override takes priority over the option:

```sh
export TMUX_AGENTS_CODEX_HOMES="work=$HOME/.codex-work"
```

An empty `TMUX_AGENTS_CODEX_HOMES` retains runtime discovery through the tmux option or global environment fallback. The installer only reads the environment; export the account map before installing profiles configured only in tmux. Codex homes outside `$HOME` require `--force`, which also backs up and replaces conflicting real files.

The legacy `set-environment -g TMUX_AGENTS_CODEX_HOMES ...` fallback applies only when neither a local override nor the option is set. It does not override an environment value already inherited by a running agent.

Rerun `./install.sh` from your installation checkout so each configured home gets the skills and Codex rules. Then use `tmux-agents start work` for a top-level agent, or `tmux-spawn work --from ME "task"` for a helper (`ME` is its parent's full name). Launched agents receive the resolved profile map as a process-local environment snapshot for subsequent helpers and queries; restart them to pick up changes to the mapping option. Helpers inherit their parent's profile unless given another kind explicitly. The profile remains `work` for account selection, but generated names use the `codex` prefix.
