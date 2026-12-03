# Batch landing

## Context

Waiting for CI after each mission delays other ready landings, especially on `dev`.

## Decision

Grant landing turns together when several missions are landing or ready-to-push on either `main` or `dev`. Interfaces rebase onto the target branch, fast-forward and push immediately; rejected pushes fetch, rebase and retry. Rebasing `dev` onto `main` uses `--force-with-lease` and repeats after a failed lease.

After the last landing reply, main spawns one fresh runner to check CI on the final `main`/`dev` heads. A red result becomes a fix mission. A lone landing may still watch its own CI. The [chain workflow](../../skills/agent-chain/SKILL.md#missions) defines completion and cleanup.

## Why

Speed takes priority, especially on `dev`. Per-landing CI waits were rejected for batches; the final heads still receive a CI check.
