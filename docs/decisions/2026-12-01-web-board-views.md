# Three board views, one theme and a mission dossier

Date: 2026-12-01.

## Context

The web board needed a more concise overview and a way to understand a mission's goal, contributors, documents and outcome. The user reviewed compact-list, status-lane and agent-timeline mockups.

## Decision

The user approved all three: "love all of them build all out and user can switch between easily with a view mode UI element. just make sure having consistent light and dark themes".

- Offer List, Lanes and Timeline through one keyboard-accessible header control. Remember the selection locally and in `?view=`.
- Use shared light/dark tokens, with Auto following the system preference. Body text targets at least 7:1 contrast.
- Put needs-you missions first in every view. Lanes are Needs you, Running (active/design), Ready for you (plan-ready/ready-to-push), and Done today. The earlier-completed toggle reveals older work in every mode.
- Open a mission dossier from every view, as a desktop side sheet and phone bottom sheet. Include the ask, goal, facts, contributors grouped by role, timeline, docs and commits. Keep the full contributor history in the dossier even when completed agents are folded on the board.
- Retain scope filters, done-agent folding and the read-only loopback server. Refreshes preserve the chosen view, open dossier and scroll position.
- The user also requested reading mission docs as HTML. Serve only currently registered Markdown within the project repo or mission worktree, or registered unexpired retained reports. Escape HTML, restrict link targets, cap content at 512 KiB and return 404 for unregistered, unsafe or unavailable content. Markdown links may navigate to another registered document; a back link reopens the dossier.

## Why

Each layout answers a different question: what is happening, what needs action, and who worked on what. Shared colors and a common dossier keep switching predictable on phones and desktops.

## Rejected

Choosing only one of the approved concepts, giving the lanes a separate warm-paper palette, replacing user-taken README screenshots, or exposing a general filesystem browser.
