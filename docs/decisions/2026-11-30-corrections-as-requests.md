# Send corrections to working agents as requests

Date: 2026-11-30

## Context

During M46, main sent a correction to a working worker as a note. The worker read it only after finishing, costing an extra commit and landing.

## Decision

Coordinators send corrections and scope changes as `tmux-ask` requests, including while the receiver is working. Notes remain for FYI/progress requiring no action.

## Why

Notes do not interrupt ongoing work; their digest waits until the receiver is idle or done. A request delivers an instruction the worker can act on during its current task.

## Rejected

Using notes for corrections because the receiver is already working leaves the correction unread until too late.
