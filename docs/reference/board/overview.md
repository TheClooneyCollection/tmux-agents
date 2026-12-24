# Mission board

## Mission board

The terminal starts with active work in this project (`p`). Press `c` or use `--current-all` for the full project. JSON and web views default to the full current project.

On the web, pick a project, Running or All projects; share the current scope, layout and open dossier in the URL, and use browser Back/Forward to return.

The web board offers **List**, **Lanes** and **Timeline**, shared light/dark themes, and emoji-and-name agent chips, and mission dossiers with goals, a Team timeline filter and readable docs.

Register existing docs with `mission add/set --doc PATH` and worktrees with `--worktree PATH`; both resolve from your current directory. The [mission guide](../../guides/missions.md#project-missions) explains stored paths and removal. Unavailable web docs explain why and link back to the dossier.

Done agents fold by default. An unfinished mission with only done agents keeps its most recently active agent visible. Press `d` in watch or use **Show done agents** on the web to reveal all.

Press `r` in watch (or use `--running`) to show active work across projects: working, needs-you, permission and message-waiting agents with their ancestors. Missions need active work in a tagged agent or owner tree; idle-only projects disappear.

The terminal, JSON and web boards omit live data from a pane when its window or the pane itself has a local `@hidden` value of `1` or `true`. A window marker covers every pane in that window. Other panes are evaluated at their own locations, including children in other windows. Remove the last applicable marker to show live data again on the next successful refresh. Mission records, history and document links remain available under the usual view rules.

In **Timeline**, bars span first to latest activity in the last hour, hatched ends indicate working agents, diamonds mark decisions, dots mark reports, and rings indicate needs you. Hover over a report dot or decision diamond to read its text. Dossier history distinguishes spawn, status, report, request and note entries; legacy progress entries use the status style.
