# Mission reference

## Project missions

Trusted panes infer the author and default owner. Supply `--from NAME` for unpinned
Codex or offline use without a running tmux server, as in these examples:

See the [mission workflow](../guides/missions.md#project-missions) for command examples.

`add` prints the allocated ID. `add` and `set` accept `--goal TEXT` (empty clears it). `set` changes title, owner, status, branch or worktree;
status changes also append a progress log. `log` accepts progress (default), decision,
handoff, done, decision-request, needs-decision or report. Statuses are design, plan-ready, active, needs-decision,
ready-to-push and done. `list` hides done missions unless `--all` is supplied. TSV
columns are id, status, owner, title, branch, worktree, created and updated, without
a header. `show` includes fields and the last five log entries by default.

Register plans, reports and decisions with `mission set ID --doc PATH` or
`mission add TITLE --doc PATH`, repeated for several files. Paths resolve from
the caller's current directory, including subfolders. Documents must exist;
missing-file errors name the absolute path checked. Stored document paths are
relative to the mission worktree when inside it, otherwise to the repository.
`add` and `set` accept `--worktree PATH`: the directory must exist and is stored
as an absolute, canonical path. Older relative worktree records still resolve
from the repository root. To register a document that exists only in another
worktree, pass its path from your current directory and record that worktree.

`--remove-doc PATH` matches the stored path, even if the file is missing or the
old entry was incorrect; adding the same path twice is idempotent. Goals use an optional `goal=` key; docs use repeated
`doc=` keys with accompanying `doc-root=repo:PATH` or
`doc-root=worktree:PATH` markers to distinguish same-named files. Older records
remain readable. The web document reader explains missing files, unregistered
documents, missing worktrees and non-Markdown files in the board theme, with a
link back to the dossier. It never exposes absolute paths outside the root.

`mission log ID "Question?"
--kind decision-request` supplies the question shown while the mission or its crew
needs a decision.

`tmux-ask --summary "Result" --mission ID PEER "Full report"` links a retained
report to the mission for seven days. `--message-file FILE --summary "Result"
--mission ID` also works, as does a file with positional summary. With `--note`,
the existing progress log is still appended. Other message kinds link the report
without adding a progress entry. Designers and workers register file deliverables
with `--doc` and use `--summary --mission ID` for retained message reports.

Records live in `${XDG_STATE_HOME:-$HOME/.local/state}/tmux-agents/missions/PROJECT/`,
using the main repository's name across linked worktrees (or the directory name
outside Git, with `home` for the home directory). Updates preserve unknown record
fields and publish records atomically. Writers use a directory lock; a busy or stale
`.lock` produces an error after two seconds of retries. Remove a stale lock only after verifying no writer remains.
Title, owner and log text must be nonempty; `set` requires at least one field.
Values cannot contain tabs or line breaks. For text starting with `--`, put all
options first, then `--` and the positional arguments, for example:
`tmux-agents mission add --from my-agent -- "--flag documentation"`.
Lists use numeric ID order; allocation also reserves IDs with surviving log files.

## Status notifications

`tmux-agents mission set ID --status S [--notify PEER] [--notice]` changes state and optionally sends a note, or a notice with `--notice`. The default notification is `ID status: old -> new`. `mission done ID "report path or summary" [--notify NAME]` marks done, logs completion and optionally sends a note. `tmux-ask --note PEER --mission ID "progress"` and `tmux-agent-report --mission ID "progress"` also append local mission progress; `mission log ID TEXT --kind K` remains available. Logging `--kind decision` clears `needs-decision` to `active`, appends the usual status-change entry under the same lock and prints the transition. Other statuses and log kinds leave status unchanged. Routine updates are notes; send the awaited completion reply separately. Main dismisses the team only after that reply, once changes are landed and checks complete. See the [chain skill](../../skills/agent-chain/SKILL.md#missions) for the approval and landing flow.
