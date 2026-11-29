# Token usage: v2 chain workflow (wf2) vs the earlier chain (mission M15)

Compares the old chain (main, secondary, worker) with the wf2 chain shipped as v2.0.0, using `claude-usage` on local Claude transcripts. Measured 2026-11-29.

## Summary

| Measure | Before (7 days to 2026-11-17) | After | Change |
|---|---|---|---|
| Avg context per request, all projects | 112k to 142k per day (11-07..11-16) | 52k to 70k per day (11-18..11-29, 11-23 aside) | roughly halved |
| Avg context, tmux-agents project | 120k to 140k (11-13..11-16) | 65k since the switch, 45k to 60k on later days | roughly halved |
| tmux-agents project, Claude tokens | 274.1M in 7 days | 109M in the first 7 days, 127.7M in 12 days | see caveat |
| Biggest single coordinator | v1 secondary, 146.5M in 7 days | biggest wf2 interface 9.3M, all 13 interfaces 41.4M | one long-lived agent became 13 short ones |
| Opus share of all tokens | 88.8% | 70.7% since the switch, 62.8% last 7 days | Sonnet and Haiku carry more |
| Cache write share of all tokens | 2.1% | 4.1% since the switch, 4.5% last 7 days | doubled (more fresh sessions) |
| Codex tokens, tmux-agents project (account codex-2nd) | 399.1M (7 days) | 97.8M (12 days) | down about 75%, per request about 46% |

Caveat: total usage also fell because the user was less active. All-project daily totals went from 170M to 680M (11-10..11-16) to under 40M on most days after 11-17, and the week of 11-22 was quiet (no transcripts on 11-22, 11-25, 11-26). Raw volume comparisons overstate the effect of the workflow. Average context per request does not depend on how much work was done, so it is the cleaner signal. Other projects (EDControlRoom, starling, project-vision) also moved to interface and designer agents, so the all-project context drop is partly their change too.

## 1. When it started

| Time (UTC) | Event |
|---|---|
| 2026-11-16 18:36 | v1.24.1, last old-chain release (`de97055`) |
| 2026-11-17 01:01 | chain token-waste stages 1 and 2 (`7d4b1a5`) |
| **2026-11-17 05:03** | **wf2 trial starts** (decision doc entry 11; M1 and M2 created 05:02) |
| 2026-11-17 05:20 to 06:07 | `tmux-spawn --role`, live board, mission CLI, per-role args, agent-chain and tmux-agents skills reworked to the new roles (`4ced9fa`, `1f45c6e`, `7a2ff1b`, `97241cc`, `b4f1e91`, `d863d01`) |
| 2026-11-17 09:50 to 11:05 | streamlined commands (status, spawn `--mission --open`, nameless reply, ci), `install --home` isolation |
| 2026-11-19 to 11-20 | board outcomes, pinned main, `role` claim and role-kind fixes |
| 2026-11-28 21:13 | v2.0.0 tagged (`d2dae5d`) |

The trial ran about 11 days before the tag, but most role and command work landed in the first six hours. `--since 2026-11-17` in the numbers below starts at 00:00 UTC, so it includes the last 5 hours of old-chain work and the day of the redesign itself.

## 2. Old roles to new roles

Old chain: main talks to the user. Secondary (Claude, never cleared) coordinates the worker, owns the checkout, merges, runs tests, importers and CI, records decisions, spawns a design agent for open questions, and relays to main. Worker (Codex) implements and runs its own checks, sometimes with its own sub agents. Secondaries sent 576 `--notice` and 5 `--note` in the baseline week.

| New role | Default agent | Took over or split from | Flow change |
|---|---|---|---|
| main | claude | main | Talks and decides, does not do. No landing, no CI watching, anything over 2 tool calls or any waiting is delegated. Only long-lived agent. |
| designer | claude | secondary's "spawn a design agent" side job, plus long design chats in main | Spawned by main per design with `--role designer --mission ID --open`. The user talks to it directly. Writes a plan split by file ownership. |
| interface (alias secondary) | claude, Sonnet | secondary's coordination | One per mission, dismissed when done. Spawns worker, reviewer and runner itself (flat, depth 2). Lands its own mission after main grants the turn. Notes by default. |
| worker | codex-2nd | worker | Same job, per task, spawned by the interface. No sub agents of its own. |
| reviewer | claude | secondary's merge and quality checks | New. Short-lived, spawned by the interface before landing. |
| runner | claude, Haiku | secondary's run, CI and importer work | New. Scripts first. Fresh runner per run or watch. Notes success, notices only failures. |
| researcher | claude, Sonnet | secondary and main reading code | New. Returns a summary. Depth-2 agents ask their interface to spawn it. |

Who spawns whom: old main spawned secondary, secondary spawned worker (which could spawn more). New main spawns designer and interface (`--member`), interface spawns everything else, main dismisses the subtree. Who lands: was secondary (or main), now the interface, one mission at a time. Who watches CI: was secondary or main, now a fresh Haiku runner.

## 3. Usage by role, tmux-agents project

Baseline (7 days to 11-17, from `baseline-2026-11-17.md`, total 274.1M for the project): secondary 146.5M (143.1M cache read, 53%), main 96.0M (35%), hooks side agent 18.2M, rest about 13M. Request counts and context were not recorded in the baseline.

After, `claude-usage --by agent --since 2026-11-17`, tmux-agents project rows only (127.7M total). Grouping by name: `-wf2-<role>` is a trial agent, the same role without `wf2` is a later agent, `-secondary` is old chain.

| Role | Agents | Requests | Avg context | Cache read | Cache write | Output | Total | Cache read share |
|---|---|---|---|---|---|---|---|---|
| main (2 names) | 2 | 674 | 76k | 51.5M | 1.6M | 0.31M | 53.3M | 96.5% |
| wf2 interface | 13 | 609 | 66k | 40.4M | 0.8M | 0.19M | 41.4M | 97.6% |
| later interface | 1 | 16 | 25k | 0.4M | 0.03M | 0.005M | 0.4M | 92.0% |
| wf2 designer | 1 | 31 | 105k | 3.3M | 0.1M | 0.03M | 3.4M | 96.1% |
| later designer | 1 | 20 | 46k | 0.9M | 0.07M | 0.01M | 1.0M | 91.9% |
| wf2 reviewer | 7 | 110 | 65k | 7.2M | 0.4M | 0.08M | 7.7M | 93.1% |
| later reviewer | 7 | 137 | 45k | 6.1M | 0.5M | 0.08M | 6.7M | 91.3% |
| wf2 runner and ci | 6 | 52 | 50k | 2.6M | 0.2M | 0.02M | 2.9M | 91.1% |
| later runner | 8 | 161 | 26k | 4.1M | 0.3M | 0.05M | 4.5M | 92.6% |
| wf2 researcher | 2 | 21 | 42k | 0.9M | 0.1M | 0.02M | 1.0M | 86.3% |
| old secondary | 1 | 14 | 111k | 1.5M | 0.2M | 0.01M | 1.8M | 87.9% |
| other task agents | 6 | 83 | 31k | 2.6M | 0.1M | 0.03M | 2.7M | 94.1% |
| this report's helpers | 2 | 12 | 29k | 0.3M | 0.07M | 0.004M | 0.4M | 81.6% |

Last 7 days (11-22..11-29) for the same project is 18.3M total, 325 requests, avg context 56k: main 15.0M, later runners 1.6M, M15 helpers 0.4M, the rest under 0.5M each.

Share of the 127.7M: main 42%, interfaces 33%, reviewers 11%, runners 6%, designers 3%, other and researchers 4%, old secondary 1%. No worker rows exist because workers are Codex.

Reading it:
- The old secondary (never cleared, avg context 111k to 125k even in its last days) used more than the whole new team. No single wf2 agent comes near it: the largest interface (`streamline`) is 9.3M, the median about 3M.
- Main is now the largest single role (42%), mostly the redesign day: `tmux-agents-main` made 485 requests at 64k and the older `claude-tmux-agents-main` made 189 at 117k.
- Cache read is 86% to 98% of every role. The lowest shares are the shortest agents (researcher, M15 helpers) because their fixed cache write is a larger part of a small total.
- Reviewers are 11% of the cost for about 14 short agents, so about 1M each. Runners are cheap (about 0.5M each, context 25k).

### tmux-agents project by day (Claude)

| Day | Total | Requests | Avg context |
|---|---|---|---|
| 11-13 | 59.2M | 470 | 125k |
| 11-14 | 115.1M | 820 | 140k |
| 11-15 | 60.5M | 496 | 121k |
| 11-16 | 32.4M | 269 | 120k |
| 11-17 | 97.4M | 1,369 | 71k |
| 11-19 | 9.6M | 209 | 45k |
| 11-20 | 1.9M | 41 | 45k |
| 11-21 | 0.5M | 4 | 112k |
| 11-24 | 1.4M | 30 | 45k |
| 11-27 | 0.5M | 8 | 57k |
| 11-28 | 11.8M | 222 | 53k |
| 11-29 | 6.3M | 103 | 60k |

11-17 had the most requests (1,369) but at half the context, at about half the per-call context of the days before. The first seven days after the switch (11-17..11-23) sum to 109M for the project against 274M in the baseline week, but see the activity caveat.

### By model (all projects)

| Window | Opus 5.5 | Sonnet 5.5 | Haiku 5.5 | Fable | Total |
|---|---|---|---|---|---|
| Baseline 7 days | 2,005M (88.8%) | 0.3M | 1.4M | 251M (11.1%) | 2,258M |
| Since 11-17 (12 days) | 248.7M (70.7%) | 86.6M (24.6%) | 14.3M (4.1%) | 2.3M (0.6%) | 351.8M |
| Last 7 days | 57.6M (62.8%) | 31.5M (34.4%) | 2.5M (2.8%) | 0 | 91.6M |

Cache read share of all tokens: 97.4% (baseline), 95.2% (since), 94.7% (last 7 days). Output share: 0.42%, 0.70%, 0.86%.

## 4. Codex worker usage

Codex is not in Claude transcripts. `agents-usage --source codex` reads the Codex rollout files. Rows are per account (`codex`, `codex-2nd`), each with its own total, so the two are shown separately and never added together. Codex input excludes cached input, cache write is always 0 and output includes reasoning. Windows start at 05:03 UTC; there is no end flag, so the before window (11-10 05:03 to 11-17 05:03) is the run since 11-10 minus the run since 11-17.

tmux-agents project only, `--by project`:

| Account | Window | Total tokens | Requests | Tokens per request |
|---|---|---|---|---|
| codex-2nd | before, 7 days | 399.1M | 3,467 | 115k |
| codex-2nd | after, 12 days (11-17 05:03 to 11-29) | 97.8M | 1,565 | 62k |
| codex | before, 7 days | 10.7M | 144 | 74k |
| codex | after, 12 days | 8.2M | 130 | 63k |

codex-2nd is the worker account, and it was the largest single user of the project in the baseline week: 399M against 274M for all Claude agents of the project. Raw tokens are down about 75% and tokens per request are down about 46%, which fits smaller per-task sessions, but the activity caveat from section 3 applies to the raw totals.

Per day for codex-2nd (all projects, mostly tmux-agents): 11-12 68M, 11-13 138M, 11-14 169M, 11-15 533M, 11-16 239M, 11-17 107M, then 0.9M, 32M, 4.8M, 0.3M (11-18..11-21), 52M (11-24), 30M (11-27), 3.9M (11-28). After the redesign day only 11-24 and 11-27 get near the old daily level.

Per-role breakdown is not possible for Codex: in the tmux-agents project nearly all rows are `(unnamed)` (the sessions have no agent record), so workers cannot be told apart from other Codex sessions. The one named row is `codex-tmux-agents-status-grouped-sessions` at 7.8M (162 requests, 48k per request), a single v2-era worker task.

An earlier scan of the rollout files by session start date gave 213M for codex-2nd before and 98M after. The after number agrees; the before number was low because the scan counted a session only on its start day, so long sessions that began before 11-10 were missed. Use the table above.

## 5. What improved, what got worse, open costs

Improved:
- Average context per request halved, which cuts the per-call cache read of every role.
- The one big long-lived coordinator is gone. Interfaces are per mission and dismissed; the worst interface is 6% of the old secondary's weekly use.
- Cheaper models carry real work: Opus fell from 88.8% to 62.8% of tokens, Sonnet rose to 34%.
- Cheap roles stay cheap: later runners run at about 26k context, about 0.5M each.
- More of each token is output (0.42% to 0.86%).

Got worse or still costly:
- More fresh sessions. Cache write share doubled (2.1% to 4.1%), and the since-switch window lists 122 agent rows against about 60 in the baseline listing. Every agent pays its fixed context once as a cache write and again on every call.
- Fixed context of a fresh interface: about 70k tokens before any work, mostly skill text (decision doc entry 15). Observed interface averages span 30k to 92k, so the early ones with long missions (`roles` 92k, `prerelease` 88k, `streamline` 86k) cost as much per call as an old secondary. This report did not re-measure the fixed context; use the claude-usage headless check.
- Main is still the largest role (42%) and ran at 76k to 117k context.
- Designers and reviewers can start large (wf2 designer 105k) because they read many files; reviewers add 11% of cost.
- Runner mistakes cost a turn: a Haiku runner stopped mid-wait and an interface stalled asking in a hidden pane (entry 20), fixed by asking the owner and using a fresh runner each time.

Not measured:
- Notice and note counts after the switch (baseline had 576 and 5; the decision doc quotes 311 and 2).
- Per-role model, since transcripts group by agent name only.
- A like-for-like week: the post-switch weeks were quieter, so a busy v2 week would show whether context stays near 60k.

## Method

Run from `~` with `.bin/claude-usage`: `--by agent --days 7` and `--by agent --since 2026-11-17`, `--by day --days 30`, `--by model` for both windows, `--by project` for both, `--by project-day --since 2026-11-10`. The baseline is the file in `~/.local/state/tmux-agents/missions/tmux-agents/baseline-2026-11-17.md` (7 days to 11-17). "Last 7 days" is the same command run on 11-29. Role grouping is by agent name: `-wf2-<role>` trial, `-secondary` old chain, role suffix without wf2 later. Codex numbers come from `agents-usage --source codex` (the renamed claude-usage skill, `~/.bin/agents-usage`). Raw outputs were kept in a session scratchpad and are not committed.
