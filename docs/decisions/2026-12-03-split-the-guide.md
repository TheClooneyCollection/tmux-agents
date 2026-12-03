# Split the guide into topic guides and reference pages

## Context

After M67 moved the README's detail into `docs/`, `docs/guide.md` reached 819 lines. Most of its length was exact behaviour written for agents and developers (board JSON fields, URL grammar, server Host checks, stdin timeouts, deprecation flags, name-collision rules), plus repeats: dependencies stated three times, the phone board twice, chain starting twice and a per-command stdin table. `configuration.md`, `agents.md` and `performance.md` had the same mix. People found them too long to read.

## Decision

Keep `docs/guide.md` as a short entry page (about 80 lines): core ideas, common use cases, and two or three lines per topic with a link.

Give each large topic its own file:

- `docs/guides/` holds how-to pages for people: `install.md`, `workspace.md`, `messages.md`, `sub-agents.md`, `missions.md`, `shell.md`, `agents.md` (from `docs/agents.md`, plus Codex accounts and the probe) and `performance.md` (from `docs/performance.md`, checks and fixes first).
- `docs/reference/` holds exact specifications: `commands.md`, `configuration.md` (from `docs/configuration.md`), `board.md`, `missions.md` and `main-sequence.md`.
- The list-build performance history moves to `docs/design/`.

Agent-facing detail that the skills, `--help` or `docs/design/` already cover is deleted rather than moved. Detail documented nowhere else moves to `docs/reference/`, so no fact is lost.

## Why

The guide had become two documents in one. Deleting it outright was rejected: the web board, phone setup, main-sequence file format, installation and the list keys and states are documented only there. Moving everything into one `reference.md` or into design docs was rejected in favour of one file per topic, so each page stays short and linkable.
