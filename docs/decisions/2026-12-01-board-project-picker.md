# Web board project picker and URL state

Date: 2026-12-01. Mission: M56.

## Context

The web board had a fixed current-project scope and layout-only URLs. Users
needed to choose another project and navigate back to a complete board state.

## Decision

The user approved round 4 variant A: an anchored project popover, including on
phones, beside Running and All projects. The list prioritizes needs-you and
active mission counts, hides projects without missions with an explanatory
footnote, and offers search above eight listed projects.

Use `mode` for layout URLs; keep `view` as a read-only legacy alias. Canonical
URLs carry scope, relevant project, mode and open mission, in that order. Replace
history on initial normalization, push user changes, and restore the whole state
on browser navigation. Keep known-empty and unknown project links distinct.
Default to the start project, or All projects if the server has no start project.
Every scope supplies the same project index to the picker.

## Alternatives

The phone bottom sheet (variant B) and inline project chips (variant C) were not
selected. The popover keeps one interaction across screen sizes without adding
a permanent row of project controls.
