# Needs-you can stick after the user answers

## Context

Observed on 2026-11-30: `tmux-agents-main` set needs-you with `tmux-agent-report --needs-you`. The user answered, yet the pane still showed "needs you" later. This affects the attention state covered by [Agents that need the user are pinned at the top of the list](2026-10-03-needs-you-pinned.md).

Code reading at the time of the observation:

- A plain user prompt is classified as `kind=local` in `prompt_kind` ([bin/tmux-agent-report](../../bin/tmux-agent-report), lines 130–141), then passed to `turn_begin` at line 290.
- `_turn_begin` clears `explicit_needs_you` and resumes working ([bin/turn-state.sh](../../bin/turn-state.sh), lines 47–49).
- Tool events preserve `needs_you` by design (line 46), and the end handler preserves that state too (lines 90–100).

**Unverified hypothesis:** the answer was queued into a running turn rather than reaching `UserPromptSubmit` as a fresh turn, so only tool events ran. The observation does not establish that this happened.

## Decision

The user's decision on 2026-11-30 is to leave this unfixed for now and record it for a recurrence. No code changes are made. If it recurs, first check the hook log or transcript for a `UserPromptSubmit` after the user's answer before choosing a fix.

## Candidate fix and tradeoff

A possible future fix is to set a flag such as `@needs_settled` when a turn ends with explicit needs-you. In `_turn_begin`, a tool event in a later turn could clear needs-you when that flag is set. A regression case would cover: needs-you, turn end, then `--tool-start` without a prompt hook, resulting in working.

This is not an approved implementation: an automatic continuation turn with tool calls would also clear needs-you early. Preserve that caveat when revisiting the idea.

## Workaround

Any ordinary `tmux-agent-report` progress call clears the explicit needs-you state.
