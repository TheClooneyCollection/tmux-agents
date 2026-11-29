# Mission-scoped agent names

Date: 2026-11-29

Mission work passes `tmux-spawn --mission ID`. Without an explicit `--name`, the pane name is `<kind>-<project>-<lowercase ID>`, with the usual `-2`, `-3` collision suffixes. This replaces the default role name and keeps new missions from reusing a completed mission owner's label. Explicit `--name` and `--exact` retain precedence; spawning without `--mission` is unchanged.

`--mission` validates the mission and logs the spawn for every role. Only `designer`, `interface` (including `secondary`) and calls without `--role` transfer mission ownership. Workers, reviewers, runners and researchers preserve the existing owner.
