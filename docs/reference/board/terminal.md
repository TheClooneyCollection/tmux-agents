# Terminal rendering and folding

## Terminal rendering and folding

Run `tmux-agents board` to print active work in this project,
or `tmux-agents board --watch` to keep a pane updated every two seconds.
`--watch SECS` changes the interval (positive whole seconds); press `q` or Ctrl-C
to quit. Press `p` for active work here, `c` for the full current project, `r` for active work across projects, or `A` for every project in sequence.
Pressing the current view's key returns to the previous view; repeated presses
alternate between the two views. Before the first switch, the current view's key
does nothing, including when starting with `--current-all`, `--running` or `--projects`. Each
switch resets the selection to the first row. The one-shot
flags are `--current-all`, `--running` and `--projects`. Projects are the directories under the
missions state directory. Multiple projects are separated by a blank line and a dim
terminal-width rule, or a spaced horizontal divider on the web. A single project has no divider. Arrow keys or `j`/`k` select a mission; Enter or Space expands
or folds its full log. The selected row keeps its `>` cursor; `▸` means collapsed history and `▾` means expanded history. Missions without logs have no fold marker, and Enter or Space shows a muted `no history yet` line. The web dossier shows `No history yet` when its timeline is empty. `--log N` prints each displayed mission's last N log lines
(`0` hides logs). Log lines show elapsed time, kind and text. Web history uses structured entries with relative times, full timestamps on hover, completion checks and wrapped text aligned in its own column; mission updates also use relative time. The running view
shows working, needs-you, permission and message-waiting agents with their ancestors. Idle, done and unknown siblings are hidden. Unfinished missions appear only when a tagged agent or their owner has active work, including active descendants; projects without active agents, including idle pinned mains, are omitted. The terminal, JSON and web running views use the same filter. When nothing is running here, the terminal suggests `c` or `A`. Full views show the latest three completed missions. Press `a` to toggle earlier done missions immediately, including their
completion outcomes; `--all` starts expanded and on its own opens the full current project. Done agents fold by default into dim `✓ N done` summaries beneath their parent, or at the end of the root group. Counts include folded descendants. If every attached agent in a non-done mission is done, its most recently active agent stays visible with its last report; the rest fold. Recency uses state-change time, with snapshot order breaking ties. Same-mission tags preserve the parent tree, so workers remain nested under their interface. Pinned mains and done ancestors of non-done agents stay visible and are excluded from folded counts; idle agents remain visible outside the running filter. Press `d` to show or fold done agents; the web has a matching **Show done agents** checkbox. JSON retains all agents in the selected view. Expanded history wraps by display width with continuation text aligned after the time and kind; very narrow panes put metadata above the text. Mission and agent rows remain truncated. A dim footer wraps all keys across as many lines as needed, also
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
