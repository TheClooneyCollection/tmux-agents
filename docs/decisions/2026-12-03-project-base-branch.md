# Project base branch

## Decision

M65 makes chain tooling use a per-project base branch, default `main`, with this repository set to `dev`. Store `chain.baseBranch` in the tracked `.tmux-agents.conf` at the worktree root so clones and feature worktrees inherit it. Mission briefs, continuation records and board Git comparisons use the same policy; parent-dependent starts keep their explicit parent commit.

## Why

The stable GitHub default branch can differ from the development integration branch. Inferring the target from `origin/HEAD` or hardcoding `dev` globally would select the wrong base for some projects.
