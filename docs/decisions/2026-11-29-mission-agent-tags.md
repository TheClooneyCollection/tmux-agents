# Attach mission agents by tag

## Context

Matching a mission owner to main placed main's whole tree under that mission. Responsibility and participating agents need separate identities.

## Decision

`tmux-spawn --mission ID` sets the pane's `@mission` and saved session's `mission` field before releasing the child, for every role. Resume restores the tag. Naming and spawn logs stay; spawning never changes the mission owner.

The board attaches every live agent tagged for an unfinished mission in its project, each with its own subtree. Tagged roots are excluded from parent trees so each pane appears once. Terminal, JSON and web share the attachment calculation.

When there are no live tagged agents, an untagged live owner is the fallback unless it is main. An owner tagged for another mission is never a fallback. Done missions attach nothing. Warn that the owner is gone only when neither the owner nor any tagged agent is live.

Running keeps its active-state filter: a mission qualifies through its tagged agents or owner, including their active descendants. Owner remains the responsible agent, changed explicitly with `mission set --owner`.

## Supersedes

This replaces owner-based attachment and spawn ownership transfers described in [Mission-scoped agent names](2026-11-29-mission-agent-names.md). It keeps [Completed missions do not own live trees](2026-11-29-done-mission-trees.md).

## Rejected

Transferring ownership to workers conflates responsibility with participation and fails when a worker and runner both work on one mission.
