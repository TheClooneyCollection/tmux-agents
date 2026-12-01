# Resolve mission paths from the caller

## Context

A mission launched from a repository subfolder registered a relative document
path that the board interpreted from the repository root. The file existed only
in another worktree. A relative worktree path was also stored verbatim, producing
an incorrect document location and an unexplained web 404.

## Decision

Resolve `mission add/set --doc PATH` from the caller's current directory and
require an existing file. Report the absolute checked path on failure. Store a
worktree-relative path when inside the mission worktree, otherwise a
repository-relative path. Preserve the root alongside the existing `doc=` entry
so a same-named file in the other root cannot be substituted. Documents outside
both roots remain inaccessible through the web reader.

Resolve `--worktree PATH` from the caller, require an existing directory and
store its canonical absolute path. Continue reading old relative worktrees from
the repository root. Removal matches the stored document path without requiring
the target file to exist.

The web document reader returns a themed reason page with a dossier link for
unregistered documents, missing worktrees, missing files and non-Markdown files.
Missing documents return 404. Existing containment, registration, file-size and
regular-file checks remain in force; reason pages never disclose outside paths.

## Why

The CLI should follow ordinary shell path semantics, and failures should explain
what the user can correct. A bare “not found” conceals whether registration,
worktree selection or the file itself is wrong.

## Rejected

Do not silently resolve new paths from the repository root, accept nonexistent
new paths, migrate old records speculatively, or expose raw filesystem exception
messages in the browser.
