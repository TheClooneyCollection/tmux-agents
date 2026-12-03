# Dossier fields and JSON

## Dossier fields

A set goal appears as one muted line below its mission title. `board --json`
always includes mission `goal`, `docs`, `commits`, `crew`, `needs_you` and `ask`.
Each project exposes `repo`, its absolute main repository root (empty outside Git).
File docs have `path`, `root` (`repo` or `worktree`) and `source` (`set`, `branch`
or `log`). Paths inside their root are relative; external paths are absolute.
Explicit links take precedence, then Markdown files under `docs/` and
`CHANGELOG.md` touched by branch commits, then existing `.md` paths mentioned in
logs. Quote log paths containing spaces. Retained report docs instead have
`report` (a `tmux-read` ID), `summary`, `time`, `expires` and `source: report`;
times are Unix seconds and expired or missing reports disappear.

Commits include up to 50 branch commits not on the default branch, plus resolvable
short SHAs in logs within that same cap (at most 20 distinct references checked).
The default branch comes from `origin/HEAD`, falling back to local then remote
`main`/`master`. Git output is capped at 1 MiB per command with a two-second
command timeout; results are cached by repository, branch head, default head and
referenced SHAs. At most 100 branch document paths are returned. Missing repos
produce no commits. Crew combines log authors with live and closed tagged agents;
`first`/`last` are observed Unix times (0 if unknown), `entries` counts authored
log entries, and live state/activity takes precedence. Closed agents are `gone`.
`needs_you` is true for `needs-decision` missions or waiting crew; `ask` is their
latest decision-request/needs-decision text, otherwise empty.

## JSON snapshot

`--json` emits a UTF-8 JSON snapshot with a `view` and `projects` array. Each
project contains `project`, `missions` (all records for that view, including
status, owner, title, timestamps and full `log` lines) and live `agents` trees
with `children`, pane, name, parent, kind, model, project, role, status and activity.
Each agent also has `mission` (its pane tag) and `board_mission` (its displayed
mission, including inherited membership). Mission records include `owner_live`
and `tagged_live` booleans. Each pane appears once in the project agents tree.
Combine it with `--running` or `--projects`; the default remains the current
project. Done folding and log tails only affect presentation, not JSON history.
