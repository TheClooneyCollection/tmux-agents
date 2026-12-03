# Show interface helper capacity on the board

The mission CLI shows lifetime helper usage, but the boards did not show when an interface reaches its handoff limit.

Show `(N/LIMIT agents)` beside mission interface names in the terminal and web boards. Use the same historical spawn count and configured limit as `mission show`, defaulting to 5. Include these numbers in board JSON. At or above the limit, add a subtle bold `full` label readable in light and dark themes.

Do not count only live helpers: closing a helper must not restore lifetime capacity. Keep existing README screenshots.
