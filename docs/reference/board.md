# Board reference

## Mission board

Pick a project, Running or All projects; share the current scope, layout and open dossier in the URL, and use browser Back/Forward to return.

The web board offers **List**, **Lanes** and **Timeline**, shared light/dark themes, and emoji-and-name agent chips, and mission dossiers with goals, a Team timeline filter and readable docs.

Register existing docs with `mission add/set --doc PATH` and worktrees with `--worktree PATH`; both resolve from your current directory. The [mission guide](../guides/missions.md#project-missions) explains stored paths and removal. Unavailable web docs explain why and link back to the dossier.

Done agents fold by default. An unfinished mission with only done agents keeps its most recently active agent visible. Press `d` in watch or use **Show done agents** on the web to reveal all.

Press `r` in watch (or use `--running`) to show active work across projects: working, needs-you, permission and message-waiting agents with their ancestors. Missions need active work in a tagged agent or owner tree; idle-only projects disappear.

## Dossier fields

A set goal appears as one muted line below its mission title. `board --json`
always includes mission `goal`, `docs`, `commits`, `crew`, `needs_you` and `ask`.
Each project exposes `repo`, its absolute main repository root (empty outside Git).
File docs have `path`, `root` (`repo` or `worktree`) and `source` (`set`, `branch`
or `log`). Paths inside their root are relative; external paths are absolute.
Explicit links take precedence, then Markdown files under `docs/` and
`CHANGELOG.md` touched by branch commits, then existing `.md` paths mentioned in
logs. Quote log paths containing spaces. Retained report docs instead have
`report` (a `tmux-read` ID), `summary`, `time`, `expires` and `source: report`;
times are Unix seconds and expired or missing reports disappear.

Commits include up to 50 branch commits not on the default branch, plus resolvable
short SHAs in logs within that same cap (at most 20 distinct references checked).
The default branch comes from `origin/HEAD`, falling back to local then remote
`main`/`master`. Git output is capped at 1 MiB per command with a two-second
command timeout; results are cached by repository, branch head, default head and
referenced SHAs. At most 100 branch document paths are returned. Missing repos
produce no commits. Crew combines log authors with live and closed tagged agents;
`first`/`last` are observed Unix times (0 if unknown), `entries` counts authored
log entries, and live state/activity takes precedence. Closed agents are `gone`.
`needs_you` is true for `needs-decision` missions or waiting crew; `ask` is their
latest decision-request/needs-decision text, otherwise empty.

## Terminal rendering and folding

Run `tmux-agents board` to print the current project's missions and live agents,
or `tmux-agents board --watch` to keep a pane updated every two seconds.
`--watch SECS` changes the interval (positive whole seconds); press `q` or Ctrl-C
to quit. Press `p` for the current project, `r` for active work across projects, or `A` for every project in sequence.
Pressing the current view's key returns to the previous view; repeated presses
alternate between the two views. Before the first switch, the current view's key
does nothing, including when starting with `--running` or `--projects`. Each
switch resets the selection to the first row. The one-shot
flags are `--running` and `--projects`. Projects are the directories under the
missions state directory. Multiple projects are separated by a blank line and a dim
terminal-width rule, or a spaced horizontal divider on the web. A single project has no divider. Arrow keys or `j`/`k` select a mission; Enter or Space expands
or folds its full log. The selected row keeps its `>` cursor; `▸` means collapsed history and `▾` means expanded history. Missions without logs have no fold marker, and Enter or Space shows a muted `no history yet` line. The web dossier shows `No history yet` when its timeline is empty. `--log N` prints each displayed mission's last N log lines
(`0` hides logs). Log lines show elapsed time, kind and text. Web history uses structured entries with relative times, full timestamps on hover, completion checks and wrapped text aligned in its own column; mission updates also use relative time. The running view
shows working, needs-you, permission and message-waiting agents with their ancestors. Idle, done and unknown siblings are hidden. Unfinished missions appear only when a tagged agent or their owner has active work, including active descendants; projects without active agents, including idle pinned mains, are omitted. The terminal, JSON and web running views use the same filter. Press `a` to toggle earlier done missions immediately, including their
completion outcomes; `--all` starts expanded. Done agents fold by default into dim `✓ N done` summaries beneath their parent, or at the end of the root group. Counts include folded descendants. If every attached agent in a non-done mission is done, its most recently active agent stays visible with its last report; the rest fold. Recency uses state-change time, with snapshot order breaking ties. Same-mission tags preserve the parent tree, so workers remain nested under their interface. Pinned mains and done ancestors of non-done agents stay visible and are excluded from folded counts; idle agents remain visible outside the running filter. Press `d` to show or fold done agents; the web has a matching **Show done agents** checkbox. JSON retains all agents in the selected view. Expanded history wraps by display width with continuation text aligned after the time and kind; very narrow panes put metadata above the text. Mission and agent rows remain truncated. A dim footer wraps all keys across as many lines as needed, also
visible without colour under `NO_COLOR`. The view adapts to the pane width and shows how long ago each mission
was updated. Watch retries after a failed refresh; configuration and project
path lookups are cached for the lifetime of the command. Slow snapshots render in
the background while the cached spinner and keyboard input remain responsive. Every refresh prints
the full board on the normal screen regardless of pane height; use tmux copy-mode
to scroll. Each refresh clears the previous screen and scrollback, so history
contains only the current board; scrollback from before `--watch` started is cleared too. Quitting restores the cursor and terminal input settings.

Terminal output uses colour unless `NO_COLOR` is nonempty; piped output stays plain.
Working glyphs animate in watch mode at `@tmux_agents_chip_fps` (default 10,
clamped to 1..30); boards that fill or exceed the pane height advance only on
data refresh, so ticks never scroll the pane. Missions appear newest
created first, and sibling agents sort by attention state, then working, idle
and done, keeping pane order for ties.

Missions come from `${XDG_STATE_HOME:-~/.local/state}/tmux-agents/missions/<project>/M<N>.mission`,
one `key=value` record per mission. Required keys are `id`, `title`, `owner`,
`status`, `created` and `updated`; timestamps are epoch seconds. Optional `branch`
and `worktree`, and unknown keys, do not affect the view. Use the owner's full
agent name. Each unfinished mission shows its live tagged agents and their
descendants, including kind, saved `--model` (or `default`), state and latest
progress. Tags come from `tmux-spawn --mission ID` and are scoped to the project.
Each tagged root appears separately, excluded from its parent's tree. With no
tagged live agent, the board falls back to a live untagged owner, except main.
The owner remains responsible for the mission; it does not determine membership.

Other live project agents appear under `unassigned`, hidden when empty. The
project main (`@role main`) and its remaining subtree appear first under `pinned`;
each agent appears only once. Done missions show only outcome and history,
leaving live agents in their parent tree, pinned or unassigned. The web uses the
same mission grouping, with unattached agents in its live-agent section.
Names omit the agent and project prefix unless that would be ambiguous.

Done missions show the last `done` log text as a dimmed outcome line, when present.
Only the three most recently completed missions are expanded by default; earlier
ones are folded into a count and ID list. Completion log timestamps determine
recency, falling back to the mission update time when no completion exists.
`--all` expands every mission and can be combined with `--watch`. An unfinished
mission with neither a live owner nor a live tagged agent shows a highlighted `owner gone` line with
the latest log text, when present. `open` requires a live pane, so the board does
not offer it for absent owners. All lines fit the pane width.

Linked worktrees use the main repository's
mission records. Live descendants stay in their project's tree when their working
directory changes. A missing directory or missing records still
shows live agents. The legacy `board.md` is ignored; no mission CLI is needed.

## JSON snapshot

`--json` emits a UTF-8 JSON snapshot with a `view` and `projects` array. Each
project contains `project`, `missions` (all records for that view, including
status, owner, title, timestamps and full `log` lines) and live `agents` trees
with `children`, pane, name, parent, kind, model, project, role, status and activity.
Each agent also has `mission` (its pane tag) and `board_mission` (its displayed
mission, including inherited membership). Mission records include `owner_live`
and `tagged_live` booleans. Each pane appears once in the project agents tree.
Combine it with `--running` or `--projects`; the default remains the current
project. Done folding and log tails only affect presentation, not JSON history.

## Web server

`tmux-agents board --serve [PORT]` serves a read-only, phone-friendly page and
`/board.json?view=current|running|projects` or `view=project&project=NAME`. It requires Python 3, binds only
`127.0.0.1`, and defaults to port `8765`; port `0` chooses a free port and prints
its URL. Scope controls select a project, Running or All projects independently
of the **List**, **Lanes** and **Timeline** layout control. The project button opens
an anchored picker (also on phones), listing projects with missions by needs-you
count, active count, then name. It marks where the board started and offers a
filter when more than eight projects have missions. Empty and unknown projects
have distinct messages with shortcuts to select another scope.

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
`project`, `active` and `needs_you` counts for projects with missions, and
`projects_without_missions` for the picker footnote. Project requests select an
exact known name from the full snapshot; names never become paths or subprocess
arguments. Names must be nonempty, at most 200 characters and contain no control
characters (otherwise HTTP 400). Unknown well-formed names return an empty list
with `known: false`; known projects return `known: true`. Polling every three
seconds follows the selected scope and discards responses for previous scopes.
**Auto**, **Light** and **Dark** use one palette throughout; Auto follows the
system preference. Body text has at least 7:1 contrast in both themes.

## Layouts and dossiers

Every layout starts with **Needs you**. Lanes group active/design missions under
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
view, open dossier, Team filter, keyboard focus and scroll positions. Snapshot
failures show a retry message without discarding the previous board.

## Document reader

Registered docs open as readable HTML at `/doc`, using the same theme and a back
link to the dossier. Supported Markdown includes headings, paragraphs, nested
lists, fenced/inline code, links, emphasis, blockquotes and tables. Raw HTML is
escaped. Links allow HTTP(S), anchors and relative `.md` paths registered for the
same mission. File access is restricted to registered `.md` files resolved inside
the project repository or mission worktree, capped at 512 KiB. Registered,
unexpired retained reports use the same unique nonsymlink message lookup as
`tmux-read`; missing, ambiguous, expired, oversize or unsafe requests return 404.
This does not expose a general file browser. Stop the foreground server with Ctrl-C.

## Server constraints

The server accepts
Host headers for `127.0.0.1:PORT`, `localhost:PORT` and `*.ts.net` only, rejecting
other hosts with HTTP 403. Tailscale Serve preserves the incoming Host for HTTP
backends. Idle connections time out after ten seconds and do not block other clients.
Combine `--watch --serve [PORT]` in either order to run both boards. Watch starts
only after the server is listening; startup errors exit before opening watch.
The wrapping footer shows the listening address, including the chosen port
when using `0`. Quitting with `q`, Ctrl-C, TERM or HUP, or a watch error, stops
and reaps the server. With watch, `--running`, `--projects` and `--all` set only
the terminal's initial view; the web page keeps its own view switcher.
Without watch, these view flags cannot combine with `--serve`. `--json` and
`--log` cannot combine with `--serve` in either mode.
