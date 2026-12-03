# Explicit mission dispatch base

## Context

A mission may need to land on a branch other than the project default without changing `.tmux-agents.conf`.

## Decision

Allow `mission send ID TEXT --base BRANCH` to override the base for that dispatch. Validate the branch name before dispatch and record the explicit value as `base-branch` when creating a sub-mission. Other mission commands reject the option. Omitting it preserves `chain.baseBranch` behavior.

With `--from-parent`, the parent branch tip remains the starting commit and `--base` selects the landing target. The brief names both separately. This combination is an implementation choice within the delegated task.

## Why

A dispatch override lets main choose a landing branch while preserving dependent work on the parent's unlanded changes.

## Rejected

Changing the project configuration for one dispatch, or letting `--base` discard the requested parent starting point.
