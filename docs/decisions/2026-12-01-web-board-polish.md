# Bring the board views closer to the approved mockups

Date: 2026-12-01.

## Context

The user chose to land the functional three-view board first, then polish it toward the round-1 compact-list, status-lane and agent-timeline mockups.

## Decision

- List uses compact rows: a status-colored rail beside the ID, status chip, role avatars, a single-line latest report and a right-aligned age. Today's completed missions fold per project; a separate `+ N earlier done` control reveals older work without changing other projects.
- Lanes use stronger shared theme colors: solid Needs you, tinted Running and Ready for you, and a compact completed checklist.
- Every view and dossier uses the same role avatar palette for main, designer, interface, worker, reviewer, runner and researcher. Working has a live dot; needs you has a ring. Tap or hover reveals the full identity.
- Timeline defaults to the last hour. Older intervals are clipped, completed intervals stop at their last activity, and only working bars extend to now with a hatched end.
- Preserve the scope/view controls, done toggles, native mission sheets, refresh retention and registered-document access protections. Keep 7:1 body text contrast in light and dark and no horizontal overflow at 390px.

## Why

The first implementation supplied the workflows; this pass restores the density and visual hierarchy that made each approved concept easy to scan.

## Rejected

Reworking document access, changing the data contract, installing or landing the polish without a separate handoff, or giving individual layouts unrelated themes.
