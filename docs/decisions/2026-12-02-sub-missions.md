# Continue work in sub-missions after five helpers

Date: 2026-12-02

## Context

The starling M21 interface spawned 36 agents and used 25M tokens. An estimate based on that run suggests using a fresh interface every 5 agents could save about 57% of tokens; this is an estimate, not a measured result of this workflow.

## Decision

Once an interface has spawned 5 agents, main assigns it no new tasks, including small follow-ups and a series of finishing tasks from the user. Count that interface's helpers using the mission log entries automatically written by `tmux-spawn` as `spawned NAME`, including workers, runners, reviewers and researchers.

Main immediately creates a new sub-mission with `mission add` and a fresh interface. The new mission gets a normal `M<n>` ID and its interface uses normal mission naming. Its title is `<parentID>-<sequence>: ...`: after M21 reaches the threshold, use `M21-1: ...`, then `M21-2: ...` when the next interface reaches it. The original remains M21, without `-0`. Each goal begins `Continues M21.` for that parent.

Each sub-mission gets its own branch. Independent work starts from main. Work depending on parent changes not yet in main starts from the parent mission branch's latest commit, and the parent lands first. Main grants one interface a landing turn at a time; later interfaces rebase before landing and resolve conflicts through the existing flow.

There is no handoff or idle wait. The old interface keeps its assigned work, lands it into main, marks its mission done and is dismissed by main through the existing flow.

## Why

A fresh interface avoids carrying the full dispatch and review history into each new follow-up. Separate missions and branches let existing work finish while new work starts. Changing only the skill and documentation minimizes risk and lets the workflow be tried using existing commands.

## Rejected

- Handing the same mission to a new interface adds a transfer workflow.
- Waiting for the old interface to become idle delays new tasks.
- Two interfaces sharing one branch makes concurrent integration unsafe.
- Implementing real `M21-1` mission IDs now expands the scope beyond a skill change. That remains for the M60 feature branch; these sub-mission labels are titles only.
