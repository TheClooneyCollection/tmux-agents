# Board views, mission history and a web board

The user wants the board to show more than the current project, to follow how a
mission evolves, and to check it from a phone.

The board has three views. The default stays the current project. `--running`
shows only working, needs-you, permission or message-waiting agents, retaining their ancestors; unfinished missions require an active agent in their owner tree, and projects without active agents are omitted.
`--projects` lists every project one by one. In `--watch`, `p`, `r` and `A`
switch between them; `a` still toggles earlier done missions. The current view key
now [returns to the previous view](2026-11-30-board-view-toggle.md).

Mission history expands on demand. One-shot output takes `--log N` to show each
mission's last N log lines. In `--watch`, a picker moves between missions with
the arrow keys or `j`/`k`, and Enter or Space expands or folds that mission's full log.
Picker rows mark collapsed/expanded history while keeping the selection cursor; empty histories have no fold marker and Enter shows a muted hint, with a plain empty-history hint on the web.
Expanded history wraps with a hanging text indent using display-cell width, and the footer wraps its full hint; mission and agent rows remain truncated.
This schedules the picker parked on 2026-11-19.

`board --json` emits the same data the terminal renders. `board --serve [PORT]`
runs a Python standard-library server bound to 127.0.0.1: read-only, a
phone-friendly HTML page that refreshes every few seconds, with each mission's
history in a collapsible block with structured entries, relative times, timestamp tooltips, completion checks and hanging text columns. The user exposes it to their tailnet with
`tailscale serve`; tmux-agents does not configure Tailscale itself.

`board --watch --serve [PORT]` (either flag order) waits for the server to listen before opening the terminal watch, shows its actual address in the wrapping footer, and stops the server on every watch exit; view flags only set the terminal’s initial view, while `--json` and `--log` remain incompatible with serving.

Rejected: configuring `tailscale serve` from `--serve` (changes machine state
outside the tool), binding the tailnet address directly (skips Tailscale's
access controls and HTTPS), and a web-only change that leaves the terminal
board as is.
