# Start a chain in the current shell pane

## Decision

From an interactive shell inside tmux, `tmux-agents start chain` starts main in that pane. The user can begin a team where they are already working and return to the same shell when main exits. Use `--new-window` to open a separate team window. The user approved both placements and requested full named chain profile support in each.

## Compatibility

DIR selects main's working directory. An explicit target still creates a detached window in the requested session. A window name still names a new window. Outside tmux, the launcher continues to create or reuse the project session. The project picker continues to open project windows. The previous [window targeting decision](2026-10-16-chain-window-target.md) describes the new-window contract.

Both placements honor the [named profile decision](2026-12-04-named-chain-profiles.md), including the selected main's account and arguments and the roles that main and its interfaces launch later. An occupied agent pane keeps its identity. The [M100 implementation plan](../design/m100-chain-current-pane.md) specifies the placement rules and regression cases.
