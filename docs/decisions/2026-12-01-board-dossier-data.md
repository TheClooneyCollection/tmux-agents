# Mission dossier data

The web board needs mission intent and evidence alongside the live agent tree.

Expose goal, docs, commits, crew, needs_you and ask on every JSON mission, retaining
existing fields. Store an optional goal and repeated doc keys in existing records;
explicit docs use repeatable --doc and --remove-doc. Show only the goal as a muted
line beneath terminal mission titles.

Discover Markdown docs from branch changes and existing log paths. File docs name
their repo/worktree root. Link retained message reports through --summary --mission,
including message-file summaries, and hide expired or missing bodies. Designers and
workers register their plans, reports and decisions explicitly so evidence is
available without parsing prose; log discovery also supports historical missions.

Keep crew after panes close by combining mission-tagged records with log authors.
Bound local Git work and cache it by branch/default head and referenced SHAs; never
fetch on refresh. Prefer an empty commit list for unavailable repos over blocking
the board. Unbounded history, mandatory record migrations and extra terminal
panels were rejected to keep refreshes cheap and existing workflows stable.
