# Compare main-sequence config with the live group

The user asked for a concise comparison that both agents and humans can read after checking the configured project list against the current main session manually.

Add `tmux-agents main-sequence diff`, a read-only command with aligned window rows and a match/difference summary. Compare order, names, directories, role mains and current session IDs from the main agent records. Mark missing/extra windows, plain shell/command entries and unknown IDs (including no first turn) explicitly. Provide JSON and exit codes 0 for a match, 1 for differences and 2 for errors. Resume differences suggest the existing setter without running it.

Expose the command in help, the README, the guide and the tmux-agents skill so “compare live and config” / “对比 live 和 config” has a consistent entry point. Inspection must not enable autosave or repair the config; automatic reconciliation would obscure the differences the user asked to see.
