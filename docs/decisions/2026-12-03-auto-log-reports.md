# Auto-log mission reports

## Context

Mission timelines missed worker messages unless each command repeated `--mission`.

## Decision

Use the sender pane's `@mission` for `tmux-ask` and human-written `tmux-agent-report` updates. Explicit `--mission` overrides it. Untagged agents, including main, log only with an explicit mission. Message labels do not determine ownership.

Write one entry per action: `spawn`, `status`, `report` (reports and replies), `request`, or `note` (notes and notices). Keep `decision`, `done` and legacy kinds, including readable `progress` history. Log only the first line, at most 240 characters; `--summary` supplies that line for retained messages. Preserve retained report pointers. Hook-driven working, idle and permission changes stay out of mission logs.

The web Timeline draws a circle for each `report` entry, with its text in the hover title, and keeps decision diamonds. The mission dossier gives each new log kind its own style; legacy `progress` entries use the `status` style.

## Why

Mission membership already identifies the work. Automatic concise entries make results visible without repeated bookkeeping or hook noise.

## Rejected

Parsing mission labels from message text, logging hook transitions, and duplicating retained notes as both progress and report entries.
