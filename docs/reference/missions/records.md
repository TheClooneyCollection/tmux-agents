# Project mission records

## Project missions

Main tracks independent missions without a cap using `tmux-agents mission add TITLE`, `show ID`, `list` and `tmux-agents board --watch`. Only the owner writes a mission; main may set any mission. `tmux-spawn --role designer --mission ID --open "brief"` validates the mission, tags the agent, logs the spawn and opens the pane for the user. The designer sets `mission set ID --status plan-ready` without notification flags and sends main one request with the plan path and a short summary; revisions send an updated summary directly instead of resetting the same status to notify. After plan approval, main uses `mission send ID [TEXT|-]`, which assigns the spawned interface as owner; interfaces spawn workers with `tmux-spawn --mission ID`. Direct spawning preserves the responsible owner; use `mission set ID --owner NAME` for explicit transfers.

Trusted panes infer the author and default owner. Supply `--from NAME` for unpinned
Codex or offline use without a running tmux server, as in these examples:

See the [mission workflow](../../guides/missions.md#project-missions) for command examples.

`add` prints the allocated root ID (`M85`); sub-missions created by `send` use real IDs such as `M85-1` and `M85-2`, with task-derived titles. `add` and `set` accept `--goal TEXT` (empty clears it). `set` changes title, owner, status, branch or worktree;
status changes also append a `status` log. `log` accepts spawn, status, report, request, note, progress (legacy default), decision,
handoff, done, decision-request or needs-decision. Statuses are design, plan-ready, active, needs-decision,
ready-to-push and done. `list` hides done missions unless `--all` is supplied. TSV
columns are id, status, owner, title, branch, worktree, created and updated, without
a header. `show` includes fields and the last five log entries by default.

Register plans, reports and decisions with `mission set ID --doc PATH` or
`mission add TITLE --doc PATH`, repeated for several files. Paths resolve from
the caller's current directory, including subfolders. Documents must exist;
missing-file errors name the absolute path checked. Stored document paths are
relative to the mission worktree when inside it, otherwise repository-relative
when inside the repository. Outside both roots, paths under the home directory
use `~/...`; other paths stay absolute. Quoted `~/...` input also resolves from
the home directory. Existing `../...` records remain readable without migration;
outside-root documents still show the web reader's themed unavailable page.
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
--mission ID` also works, as does a file with positional summary. The action writes exactly one entry (`request`, `report` for replies, or `note`),
including the concise summary and retained pointer. Designers and workers register file deliverables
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
