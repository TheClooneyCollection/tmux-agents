# Sub-mission IDs and worker integration

Date: 2026-12-03

## Context

The [initial sub-mission decision](2026-12-02-sub-missions.md) used title prefixes for child numbering and left integration to interface. Real child IDs make continuation identity explicit; worker integration reduces repeated interface work.

## Decision

Sub-missions use real `M<root>-<n>` IDs, such as `M85-1` and `M85-2`. The root stays `M85`, without `-0`. If a root already has legacy children titled `M21-1: ...`, later sub-missions continue numbering past those children. Titles come from the new task, not the parent title. Sending new work to a full root creates the next child. Main uses the returned child ID for subsequent work.

Landing turns use `mission send ID --landing`, selected automatically for `ready-to-push`. They always go to the current interface, including at the helper limit, and never rotate into a sub-mission.

Workers integrate their own tested parts into the mission branch with `git update-ref refs/heads/BRANCH NEW OLD`, using the old commit supplied in the brief. Keep that branch unchecked out in every worktree during integration. If another worker advances it, read the new tip with `git rev-parse BRANCH`, rebase the part onto it, rerun affected checks and retry with the new tip as OLD. Interface, reviewer and runner check the integrated branch in a detached worktree created with `git worktree add --detach PATH BRANCH`, never by checking out the mission branch itself. Interface reviews, runs checks and sets `ready-to-push`; it no longer rebases and merges each part.

Workers use `tmux-agent-report --mission ID "..."` at started, blocked, part integrated, tests failing and tests passing. The existing notes digest summarizes progress for main; no extra progress reports are needed. Interface writes no pane prose, communicates through `tmux-ask` and `tmux-agent-report`, and ends its turn immediately after dispatch.

## Why

Atomic ref updates preserve concurrent contributions without an integration queue in interface. Keeping the branch unchecked out avoids moving a worktree's branch behind its files. Landing stays with the interface that already owns the work.

## Rejected

- Forwarding tasks to the newest non-full sub-mission makes the destination implicit.
- Warn-only over-limit records do not start a fresh interface for new work.
- Title-only child numbering leaves the actual mission ID unrelated to its root.
- Rotating a landing turn separates completion from the interface that owns it.
