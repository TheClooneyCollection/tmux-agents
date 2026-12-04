# Explicit tmux visibility markers on the mission boards

Date: 2026-12-04. Mission: M97.

## Context

A user preparing a stream can already mark tmux objects as hidden. A board can still show the work in a marked window through a worker in another window, its mission summary or a previously opened web dossier.

## Decision

Both mission boards observe a locally set `@hidden` value of `1` or `true` on any containing session, window or pane. One matching scope is sufficient. A narrower `0` or `false` leaves a broader true marker effective. Follow agent ownership to hide descendants across windows and sessions. Ordinary `agents-*` sessions remain eligible by default.

Apply visibility in the shared snapshot used by terminal output, JSON and the web board. Counts, project selectors, summaries, folds, history and detail lookups reflect the same visible work. A project whose only content was filtered drops out. Removing a marker restores eligible work on refresh whenever another marker or hidden ancestor does not still cover it.

This is a board display preference. Agent processes, tracking, messaging, mission records, picker/open commands and layout remain under their existing rules. The only integration contract is the tmux option.

## Why

The user can select work to display while agents continue running. A window-name convention would hide ordinary workers, and filtering only the rendered page would still deliver hidden content to board clients.

## Awaiting the user's decision

Mixed missions contain shared titles, goals, history, documents and reports. Whole-mission suppression when any identifiable participant is hidden is the proposed default. It would also remove visible participants' work from that mission on the board. Historical association and restoration examples are in the [implementation plan](../design/m97-board-hidden-markers.md). These mixed and historical rules require confirmation before implementation.
