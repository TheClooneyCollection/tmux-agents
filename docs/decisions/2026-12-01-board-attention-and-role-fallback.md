# Empty attention lanes and missing agent roles

Date: 2026-12-01.

## Context

An empty Needs you lane still looked urgent, and older agents without recorded roles appeared as runners.

## Decision

- Use the solid attention background only when the Needs you lane contains missions. Otherwise use the neutral Done background, a muted `Needs you · 0` heading and `Nothing needs you right now`.
- Prefer a known recorded role. Otherwise infer worker, reviewer, runner, designer, interface or researcher from a role word in the agent name, or main from a name ending in `-main`.
- If no role is recognizable, show a neutral grey question-mark avatar with `role not recorded` in its title. Apply the same inference to historical authors and dossier role grouping.
- Preserve shared light/dark tokens and text contrast of at least 7:1.

## Why

Attention styling should signal actionable work, and missing role records should not misidentify people.

## Rejected

Defaulting unknown agents to runner or contributor. Retaining duplicate contributor activity lists after the approved r3 review.

## Approved r3 follow-up

- Use role emoji inside the shared role-color ring: main 🧭, designer 🎨,
  interface 💬, worker 👷, reviewer 👓, runner 🏃, researcher 🔬, unknown ❔.
  Keep working dots, needs-you rings and dashed done/gone borders.
- List and Lanes show emoji plus short name, up to three chips and then `+N`
  opening the dossier. Chips wrap on narrow screens. Hide main only from mission
  rows, keeping it in Live agents and the dossier.
- Add a collapsible avatar legend explaining roles, states, main visibility and
  full-name access.
- Replace Who did what with Team chips below Facts. Each timeline entry begins
  with its author's small identity chip, then its kind. Those chips are labels.
- Team chips filter the timeline by author. The selected chip has an accent
  border and ✕; the heading shows `Only NAME · n of m · Clear ✕`. Tap again or
  Clear to reset. Keep selection, scroll and keyboard focus through refreshes.
- Show outcome once under Facts. Preserve document access protections and both
  themes, with 7:1 text contrast and no horizontal scrolling at 390px.

The private r3 prototypes were approved as the visual reference; prototype files
and captured project data remain outside version control.
