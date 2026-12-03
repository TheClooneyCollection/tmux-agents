# Show interface helper capacity on the board

Date: 2026-12-03

## Context

The mission CLI shows lifetime helper usage, but the boards did not show when an interface reaches its handoff limit.

## Decision

Show `(N/LIMIT agents)` beside mission interface names in the terminal and web boards. Use the same historical spawn count and configured limit as `mission show`, defaulting to 5. Include these numbers in board JSON. At or above the limit, add a subtle bold `full` label readable in light and dark themes. Keep existing README screenshots.

## Why

Showing capacity beside the interface makes the handoff threshold visible without a separate CLI query. Shared counting keeps the boards consistent with mission dispatch.

## Rejected

- A live-only count would restore apparent capacity when a helper closes, contradicting the lifetime limit.
- Separate board counting rules could disagree with mission dispatch.
- A bright warning treatment would compete with states that need user attention.
