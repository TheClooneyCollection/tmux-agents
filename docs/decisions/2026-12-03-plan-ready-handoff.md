# Plan-ready handoff

## Context

A status notification and a separate plan message duplicate the design handoff; resetting an unchanged status is not a reliable revision notification.

## Decision

Designers set `mission set ID --status plan-ready` without `--notify` or `--notice`, then send main one request with the plan path and a short summary. Revisions send the updated summary directly.

## Why

One request carries the plan needing attention. Duplicate notifications and status resets used as messages were rejected.
