# Empty attention lanes and missing agent roles

Date: 2026-12-01.

## Context

An empty Needs you lane still looked urgent, and older agents without recorded roles appeared as runners.

## Decision

- Use the solid attention background only when the Needs you lane contains missions. Otherwise use the neutral Done background, a muted `Needs you · 0` heading and `Nothing needs you right now`.
- Prefer a known recorded role. Otherwise infer worker, reviewer, runner, designer, interface or researcher from a role word in the agent name, or main from a name ending in `-main`.
- If no role is recognizable, show a neutral grey `?` avatar with `role not recorded` in its title. Apply the same inference to historical authors and dossier role grouping.
- Preserve shared light/dark tokens and text contrast of at least 7:1.

## Why

Attention styling should signal actionable work, and missing role records should not misidentify people.

## Rejected

Defaulting unknown agents to runner or contributor. Changing avatar style, main visibility or dossier crew layout is deferred pending prototype review.
