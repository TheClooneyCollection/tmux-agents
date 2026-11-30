# Interface preambles for spawned agents

## Context

`tmux-spawn --role R` only delivers the brief. A task-shaped brief ("Dispatch and land M17: ...") never makes the agent load agent-chain, so EDControlRoom interfaces M17/M18 implemented on main themselves, spawned no workers and skipped the reviewer. M16 worked only because its brief happened to name the role and plan.

## Decision

Only the interface gets a preamble. It is the only role that builds a tree; every other role is a leaf whose brief comes from an agent that already runs agent-chain (main for designer, interface for worker/reviewer/runner), and depth 2 cannot spawn anyway.

`tmux-spawn --role interface` (including `secondary`, which canonicalizes to `interface`) prepends one line to the brief:

- With `--mission M17`: `[M17 interface] Load agent-chain. Dispatch, don't implement: spawn helpers with tmux-spawn --role ROLE --mission M17: a worker per part, each in its own worktree; a reviewer before landing; runners for commands and CI. Never commit directly on main.`
- Without `--mission`: `[interface] Load agent-chain. Dispatch, don't implement: spawn helpers with tmux-spawn --role ROLE: a worker per part, each in its own worktree; a reviewer before landing; runners for commands and CI. Never commit directly on main.`

- Always on with `--role interface`. No flag disables it; `--name`/`--exact` do not either.
- Prepended even when the brief already starts with `[M<N>`; no dedupe.
- Only when there is a brief (positional or `--message-file`). An empty spawn gets nothing.
- With `--for`, the preamble is part of the brief forwarded to OWNER.
- Other roles: no preamble, unchanged.

## M38 rewording

The preamble names workers, reviewers and runners because interfaces dispatch all three helper roles. It forbids committing directly on main without forbidding landing onto main. The preamble omits this repository's `git merge --ff-only` convention because it also ships to other projects.

## Rejected

- Skill-only wording (option B): a task-shaped brief may never trigger the skill.
- Preambles for all six roles: leaves get rules from their spawner's brief.
- An opt-out flag: the interface role always carries its preamble when a brief is supplied.
- Dedupe on an existing text prefix: a mission label alone does not supply role rules.
