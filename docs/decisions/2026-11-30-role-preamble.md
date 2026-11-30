# Interface preambles for spawned agents

## Context

`tmux-spawn --role R` only delivers the brief. A task-shaped brief ("Dispatch and land M17: ...") never makes the agent load agent-chain, so EDControlRoom interfaces M17/M18 implemented on main themselves, spawned no workers and skipped the reviewer. M16 worked only because its brief happened to name the role and plan.

## Decision

Only the interface gets a preamble. It is the only role that builds a tree; every other role is a leaf whose brief comes from an agent that already runs agent-chain (main for designer, interface for worker/reviewer/runner), and depth 2 cannot spawn anyway.

`tmux-spawn --role interface` (including `secondary`, which canonicalizes to `interface`) prepends one line to the brief:

- With `--mission M17`: `[M17 interface] Load agent-chain. Dispatch, don't implement: one tmux-spawn --role worker --mission M17 per part, each in its own worktree; reviewer before landing; never commit on main.`
- Without `--mission`: `[interface] Load agent-chain. Dispatch, don't implement: one tmux-spawn --role worker per part, each in its own worktree; reviewer before landing; never commit on main.`

- Always on with `--role interface`. No flag disables it; `--name`/`--exact` do not either.
- Prepended even when the brief already starts with `[M<N>`; no dedupe.
- Only when there is a brief (positional or `--message-file`). An empty spawn gets nothing.
- With `--for`, the preamble is part of the brief forwarded to OWNER.
- Other roles: no preamble, unchanged.

## Rejected

- Skill-only wording (option B): a task-shaped brief may never trigger the skill.
- Preambles for all six roles: leaves get rules from their spawner's brief.
- An opt-out flag: the interface role always carries its preamble when a brief is supplied.
- Dedupe on an existing tag: a mission tag alone does not supply role rules.
