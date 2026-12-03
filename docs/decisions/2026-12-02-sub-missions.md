# Continue work in sub-missions after five helpers

Date: 2026-12-02

The ID, integration and landing rules below are superseded by [Sub-mission IDs and worker integration](2026-12-03-sub-mission-ids-and-integration.md). The original decision is retained as history.

## Context

The starling M21 interface spawned 36 agents and used 25M tokens. An estimate based on that run suggests using a fresh interface every 5 agents could save about 57% of tokens; this is an estimate, not a measured result of this workflow.

## Decision

Main creates missions with `mission add` and sends new tasks, including initial dispatch and small follow-ups, through `tmux-agents mission send ID [TEXT|-] [--from ME] [--from-parent]`. Corrections and scope changes for in-flight work go directly to the live owner through `tmux-ask`. Helper counting relies on helpers being spawned with `tmux-spawn --mission ID`. The command counts automatic `spawned NAME (ROLE)` progress entries except interfaces. `mission show` displays `helpers N/LIMIT`; `@tmux_agents_interface_limit` defaults to 5 when unreadable or invalid.

Below the limit, send requests work from the live interface owner using `tmux-ask`. If no live interface owns the mission, it spawns one and transfers ownership; replacing a closed interface includes recent mission log context in the brief. At the limit, it immediately opens a sub-mission and spawns its interface. Main uses the printed new ID for subsequent tasks; sending to the full root again opens another sub-mission. Unknown or done missions and failed sends return nonzero; failed spawns remain visibly marked `needs-decision` with a recovery log.

Sub-missions use normal `M<n>` IDs and interface names. The root is taken from a leading `Continues Mxx.` goal, or the supplied mission ID. Titles use the next available root sequence: `M21-1: Original title`, then `M21-2: Original title`; the original is M21, without `-0`. Goals begin `Continues M21.` followed by the task. Root documents are copied, and briefs include parent document paths.

Send records the immediate parent and starting branch in mission fields; it does not create a branch or worktree. Each sub-mission gets its own branch from main by default. `--from-parent` records the parent branch and its latest commit for dependent work, and the parent lands first. Main grants one interface a landing turn at a time; later interfaces rebase before landing and resolve conflicts through the existing flow.

There is no handoff or idle wait. The old interface keeps its assigned work, lands it into main, marks its mission done and is dismissed by main through the existing flow.

## Why

A fresh interface avoids carrying the full dispatch and review history into each new follow-up. Separate missions and branches let existing work finish while new work starts. A single additive dispatch command automates the decision while keeping existing messaging and spawning behavior unchanged, minimizing the risk of the trial.

## Rejected

- Handing a full mission to a new interface adds a transfer workflow; only a closed interface below the limit is replaced in place.
- Waiting for the old interface to become idle delays new tasks.
- Two interfaces sharing one branch makes concurrent integration unsafe.
- Implementing real `M21-1` mission IDs now expands the scope of this additive command. That remains for the M60 feature branch; these sub-mission labels are titles only.
- Making `tmux-spawn` refuse more helpers or `tmux-ask` reject tasks for a full interface is deferred to the M60 feature branch.
