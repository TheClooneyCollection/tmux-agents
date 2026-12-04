# Explicit window and pane markers on mission boards

Date: 2026-12-04. Mission: M97.

## Context

When sharing a board on stream, the user wants the live contents of a hidden tmux location to disappear from the board. Pane locations, agent ownership and project mission records have different lifetimes.

## Decision

For each pane, the terminal and web boards omit its live data when the pane or its containing window has a local `@hidden` value of `1` or `true`. Either marker suffices. A window covers all its panes. Marking one pane leaves its siblings eligible. Other panes, including children of the same agent in other windows, are evaluated at their own locations. Ordinary `agents-*` sessions follow the same rule.

Apply the filter in the shared board snapshot before rendering or emitting JSON. Live trees, counts, agent details and refreshed views use the surviving panes. Mission records, their titles, recorded owners, history, reports and attachments remain available under the usual view rules, even when they describe work from a marked pane. Removing the last applicable marker makes that pane eligible at the next successful refresh.

## Why

The user explicitly limited M97 to pane and window contents. Session/global markers, propagation along agent relationships and participant-based mission suppression were considered and excluded. Location markers are a display preference. Runtime state, task records, communication, picker/open commands and the user's layout follow their existing contracts.

The [implementation plan](../design/m97-board-hidden-markers.md) specifies data ownership and acceptance cases.
