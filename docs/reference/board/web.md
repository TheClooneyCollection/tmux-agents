# Web navigation and layouts

## Web server

`tmux-agents board --serve [PORT]` serves a read-only, phone-friendly page and
`/board.json?view=current|running|projects` or `view=project&project=NAME`. It requires Python 3, binds only
`127.0.0.1`, and defaults to port `8765`; port `0` chooses a free port and prints
its URL. Scope controls select a project, Running or All projects independently
of the **List**, **Lanes** and **Timeline** layout control. The project button opens
an anchored picker (also on phones), listing projects with missions or agents by needs-you
count, active count, then name. It marks where the board started and offers a
filter when more than eight projects are listed. Empty and unknown projects
have distinct messages with shortcuts to select another scope.

## Snapshot cache

The server runs `tmux-agents-board --json` at most once at a time per snapshot
kind (`--projects`, `--running`, and the current project), shared by all
concurrent requests, and caches each for 3 seconds
(`TMUX_AGENTS_BOARD_CACHE_SECS`). The current view is derived from the
`--projects` snapshot, so a current or projects request costs one run (the
`--running` view adds one). The start project's name comes from a separate
current snapshot cached 20 times longer (60 seconds by default) that never
delays a response or marks it stale; a start project with no mission directory
keeps that snapshot's own board. Invalid cache settings fall back to defaults. If a
refresh takes longer than 2 seconds (`TMUX_AGENTS_BOARD_WAIT_SECS`) or fails,
the last good snapshot is served at once with `stale: true` and
`snapshot_time` (epoch seconds) while the refresh continues in the background;
the page shows "Stale since HH:MM:SS". HTTP 503 only happens before the first
good snapshot.

## URL state

Page URLs use `?scope=project&project=NAME&mode=lanes&mission=NAME/M1`, in that
order. Scope is `project`, `running` or `all`; project appears only in project
scope, and mission only while a dossier is open. Without a project parameter,
the board uses its start project, or All projects when there is no start project.
The layout falls back to local storage, then List. Legacy `scope=projects`,
`view=list|lanes|timeline` and bare mission IDs with `project=NAME` still work;
first load rewrites the URL without adding history. User scope, project, layout
and dossier changes add browser history; Back/Forward restores them together.
Only user layout changes update the saved layout preference.

## Project selection

Every JSON snapshot includes `start_project`, `project_index` entries with
`project`, `active` and `needs_you` counts for projects with missions or agents, and
`projects_without_missions` for the number of omitted empty projects. Project requests select an
exact known name from the full snapshot; names never become paths or subprocess
arguments. Names must be nonempty, at most 200 characters and contain no control
characters (otherwise HTTP 400). Unknown well-formed names return an empty list
with `known: false`; known projects return `known: true`. Polling every three
seconds follows the selected scope and discards responses for previous scopes.
**Auto**, **Light** and **Dark** use one palette throughout; Auto follows the
system preference. Body text has at least 7:1 contrast in both themes.

## Layouts and dossiers

Every layout starts with **Needs you**, counting missions and unattached agents
that need input or permission. An agent already requesting attention through a
mission appears only once in the summary, under that mission. **Live agents** shows unattached agents and their children with
status, even in projects that have never created a mission. Running shows only
working agents and those with needs you, permission or message waiting status
in this list. Agent-only projects skip the mission lanes and timeline.
When all missions are earlier completions, use **+N earlier done** to reveal
them. Lanes and Timeline stay hidden until a mission is visible.
Lanes group active/design missions under
Running, plan-ready/ready-to-push under Ready for you, and today's completions
under Done today, shown as a compact checklist. List keeps one dense mission row
with a status rail, status chip, named role avatars, single-line latest report
and age. Today's completions fold under each project; **+ N earlier done** reveals that project's
older work. Fold and reveal choices survive refreshes. Timeline shows the last
hour: intervals are clipped at the window boundary, finished agents stop at their
last activity, and only working bars reach now with a hatched end. Diamonds mark
decisions and rings mark needs-you missions. This is an activity span, not measured
working time. Role avatars share one palette and emoji across every view and the
dossier: main 🧭, designer 🎨, interface 💬, worker 👷, reviewer 👓, runner 🏃,
researcher 🔬 and unknown ❔. Missing roles are inferred from agent names.
A green dot means working, a red ring means needs you, and a dashed border means
done or gone. Expand **What the avatars mean** for the legend. List and Lanes
show at most three emoji-and-short-name chips, then **+N** opens the dossier;
chips wrap on phones. Main stays in Live agents and the dossier, but is hidden
from mission rows. Tap or hover a board chip to read its full identity.
An empty Needs you lane uses the neutral Done background.
**Show earlier completed missions** reveals older completions in all layouts;
**Show done agents** reveals completed contributors and live-tree rows.

Click a mission, **+N** chip or timeline bar to open its dossier. On desktop it
is a side sheet; on phones it is a bottom sheet. It contains the current ask,
goal (falling back to the title), status/owner/branch/worktree facts, the latest
report or outcome, Team chips, timeline, docs and commits. Each timeline entry
starts with its author's emoji and short name, followed by the entry kind.
Tap a Team chip to filter the timeline to that agent; the selected chip gets an
accent border and **✕**, and the heading shows the matching/total entry counts.
Tap it again or **Clear ✕** to reset. Timeline identity chips are labels only.
Historical contributors remain available in the dossier regardless of the board's done-agent toggle. Escape or
Close dismisses it and restores focus. Polling every three seconds preserves the
view, open dossier, Team filter, keyboard focus and scroll positions. The first
load shows “Loading missions...” with a subtle spinner that respects
reduced-motion preferences. Slow refreshes show “Updating missions...” while
keeping the previous board visible. Snapshot failures show a readable error and
retry on the next three-second poll without discarding the previous board.
