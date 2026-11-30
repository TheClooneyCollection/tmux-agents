# Dismiss helpers after their parent relaunches

Date: 2026-11-30

## Context

Parent exit and launcher takeover clear direct helpers' `@parent`. Relaunching the same named main therefore lost permission to close its earlier helpers, even while peer references remained.

## Decision

Record the departing parent's exact name in a dedicated `@orphan_of` pane option before detaching its direct children. `tmux-dismiss --from ME` accepts that name at the detached root, including when targeting a deeper descendant. Bulk `--done` cleanup follows the same rule. Existing cycle, self and unrelated-agent guards still apply.

This is a name-based cleanup permission, as requested in M43: a new instance with the exact original name qualifies even if its agent ID or pane differs. Other ownership operations are unchanged. `--keep-children` relinquishes this permission as well as the live parent link. Clearing an agent removes its own orphan marker.

## Why

Explicit cleanup is smaller than automatic re-adoption on startup and does not silently change membership, depth, messaging or the live ownership graph. Peer names are connections, not proof of parenthood, so they cannot grant dismissal. Older detached panes without the dedicated marker still require user dismissal; do not infer ownership from their peers.
