# Chain quality gates come from the project

## Context

The agent-chain skill required a reviewer before landing, required checks before `ready-to-push` and a CI watch after each landing batch. Not every project wants that cost.

## Decision

The skill describes reviewer, runner and CI watch as available roles, not requirements. Review, tests and post-landing CI follow the project's AGENTS.md or the docs it links. With no gate stated, workers run the project's existing tests, review is optional and CI is not watched. The compare-and-swap integration flow stays, since it is mechanics, not a gate.

tmux-agents keeps its own gates in [AGENTS.md](../../AGENTS.md): required suites per [testing](../agents/testing.md), a reviewer before landing, and one fresh runner checking CI on the final heads after a landing batch, with red becoming a fix mission.

The interface preamble from `tmux-spawn` no longer names a reviewer before landing or CI runners; it says reviewer and runners follow the project's gates, so it does not override this default.

## Why

Gates belong to the project that pays for them. Behavior in this repo is unchanged.

## Rejected

Keeping the mandates as chain-wide defaults.
