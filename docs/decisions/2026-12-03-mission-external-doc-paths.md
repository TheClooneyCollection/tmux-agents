# Keep external mission document paths readable

## Context

Documents outside the repository were stored as long parent-relative paths,
including plans under the home directory.

## Decision

Keep worktree-relative and repository-relative paths for documents inside those
roots. Store external documents under the home directory as `~/...`, and other
external documents as absolute paths. Expand `~/...` when resolving documents.
Expansion applies to every board document source, including `.md` paths in
log text: `~/foo.md` appears in the document list when the file exists.
Continue displaying existing parent-relative records without rewriting them.

The [existing web reader containment policy](2026-12-01-mission-paths.md) stays
in force: external documents show the themed unavailable page, while missions
and their document lists remain readable.

## Why

Home-relative paths are easier to recognize than a chain of parent traversals.

## Rejected

Do not migrate old records or broaden the web reader's permitted roots.
