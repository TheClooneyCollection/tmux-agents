# Logging a decision resumes a blocked mission

## Context

A mission could remain `needs-decision` on the board after the user decided and work continued, because clearing the status required a separate command.

## Decision

`tmux-agents mission log ID TEXT --kind decision` changes `needs-decision` to `active`, records the decision and the usual `status: needs-decision -> active` progress entry under the same lock, and prints the status change.

Other statuses and log kinds leave status alone. `mission done` keeps its existing behavior.

## Why

Recording the decision is the point at which the waiting state ends. Requiring a separate manual reset leaves stale board entries. Automatically activating every decision was rejected because design and completed missions must retain their state.
