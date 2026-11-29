# Mission-scoped agent names

Date: 2026-11-29

Mission work passes `tmux-spawn --mission ID`. Without an explicit `--name`, the pane name is `<kind>-<project>-<role-name>-m<N>`, retaining the role's existing default name (for example `codex-tmux-agents-worker-m23` or `claude-tmux-agents-runner-m22`). Without a role name, use `<kind>-<project>-m<N>`. The usual `-2`, `-3` collision suffixes follow the mission ID. This keeps roles visible and new missions from reusing a completed mission owner's label. Live agents are not renamed. Explicit `--name` and `--exact` retain precedence; spawning without `--mission` is unchanged.

`--mission` validates the mission and logs the spawn for every role. Only `designer`, `interface` (including `secondary`) and calls without `--role` transfer mission ownership. Workers, reviewers, runners and researchers preserve the existing owner.
