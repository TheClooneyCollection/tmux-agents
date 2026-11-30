# Name Claude conversations and Remote Control sessions after the pane

The user wants each main conversation and Remote Control session to use the same name as its tmux agent pane, including resumed conversations.

Configured Claude role arguments may contain `{name}`. `tmux-agents start ROLE` expands it after resolving the final pane name, including collision suffixes. Explicit CLI arguments and non-Claude role arguments remain literal. A Claude role launch with only `-- --resume ID` retains configured role arguments before the resume flags; other explicit arguments still replace defaults and a bare `--` clears them.

The user can configure `tmux-agents chain-config set main claude -- --name '{name}' --remote-control '{name}'`. Main-sequence uses the same launcher for fresh and resumed mains. This is optional role configuration, with no personal names or Remote Control defaults built into the launcher.
