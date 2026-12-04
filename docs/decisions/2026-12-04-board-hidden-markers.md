# Explicit tmux visibility markers on the mission boards

Date: 2026-12-04. Mission: M97.

## Context

A user preparing a stream can already mark tmux objects as hidden. A board can still show the work in a marked window through a worker in another window, its mission summary or a previously opened web dossier.

## Decision

Both mission boards observe a locally set `@hidden` value of `1` or `true` on any containing session, window or pane. One matching scope is sufficient. A narrower `0` or `false` leaves a broader true marker effective. The originating board request separately calls for omitting descendants across windows and sessions. Follow the existing agent parent links for this display rule. Only tmux locations carry the marker. Ordinary `agents-*` sessions remain eligible by default.

Apply visibility in the shared snapshot used by terminal output, JSON and the web board. Counts, project selectors, summaries, folds, history and detail lookups reflect the same visible work. A project whose only content was filtered drops out. Removing a marker restores eligible work on refresh whenever another marker or hidden ancestor does not still cover it.

This is a board display preference. Agent processes, tracking, messaging, mission records, picker/open commands and layout remain under their existing rules. The only integration contract is the tmux option.

## Why

The user can select work to display while agents continue running. A window-name convention would hide ordinary workers, and filtering only the rendered page would still deliver hidden content to board clients.

## Awaiting the user's decision

Two display policies are open. One filters agents by the marked locations and the requested descendant rule while keeping the mission record. The title, recorded owner, logs and documents can still identify the work. The other temporarily withholds an entire associated mission, including work by visible participants. Neither policy adds a marker to a mission or an agent. The user has asked which objects can be marked and has selected neither policy. The [implementation plan](../design/m97-board-hidden-markers.md) gives a concrete example and the consequences for each view.
