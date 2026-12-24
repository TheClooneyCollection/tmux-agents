# Follow missions

A mission keeps a goal, its team and its results together. Use the terminal board while working and the web board when you want a broader view.

## Project missions

Main creates missions with `mission add` and dispatches new tasks, including the first and small follow-ups, with `mission send ID [TEXT|-]`. It starts an interface if needed, sends a request to a live interface below the helper limit, or opens a sub-mission at the limit. Closed interfaces below the limit are replaced with recent mission log context. Sub-missions have IDs such as `M85-1` and `M85-2`, with titles taken from their tasks; the root stays `M85`. Use `mission send ID --landing "approved landing instructions"` for landing: it stays with the current interface even at the limit, and is automatic for `ready-to-push`. Old interfaces finish through the usual flow. Use `mission send ID "Task" --base BRANCH` to override the project base for one dispatch. With `--from-parent`, work still starts at the parent tip and lands into the explicit base. Repeat `--base` on follow-ups that need it. See [project missions](../reference/missions/dispatch.md#mission-send) for limits and branch rules.

To change agents or model arguments for subsequent mission work, main can select a [named chain profile](../reference/configuration/roles.md#named-chain-profiles) with `tmux-agents chain-profile use NAME --from MAIN`. An existing interface uses that selection for its next role spawn; a new or continuation interface also uses it. Running main, interfaces and workers keep their conversations and launch settings. `tmux-agents status` distinguishes their recorded launches from the active future choices. Setting the default for new chains is a separate action.

Direct `tmux-spawn --mission ID` still succeeds above the helper limit. After its spawn log entry, a non-interface helper taking the count above the limit prints a warning with `N/LIMIT`, appends one note log and quietly notes main (the spawner’s parent, falling back to `<project>-main`). Ask main to send follow-ups through `mission send` so a sub-mission takes over. At or below the limit, and for interface spawns, no warning is emitted. This also applies to child IDs such as `M85-1`.

These examples use `my-agent` as the author's actual name. Replace `M1` with the ID returned by `add`:

```sh
tmux-agents mission add "Build mission board" --from my-agent --status design
tmux-agents mission set M1 --from my-agent --status active --branch feat/board
tmux-agents mission log M1 "Layout approved" --from my-agent --kind decision
tmux-agents mission show M1 --from my-agent --log 5
tmux-agents mission list --from my-agent --all --tsv
```

Register a plan or report with `tmux-agents mission set M1 --from my-agent --doc PATH`. Set `--worktree PATH` when the documents belong to a separate worktree. Record a decision with `mission log ... --kind decision`; it also returns a mission needing a decision to active.

Agents spawned with `--mission ID` automatically log their `tmux-ask` messages and `tmux-agent-report` updates to that mission. Explicit `--mission` wins; untagged agents such as main supply it when needed. Text labels alone do not select a mission. Each action writes one entry using its first line, truncated to 240 characters, or the `--summary` text with its retained-message pointer. Working, idle and permission hooks do not add entries. Internal status and helper-limit notifications reuse their source entry. If an inherited mission log fails, `tmux-agent-report` warns and still updates the activity chip; an explicit `--mission` failure remains an error.

Log kinds are `spawn` (new agents), `status` (mission status changes), `report` (agent reports and replies), `request`, `note` (quiet notes and notices), `decision` and `done`. Legacy `progress`, `decision-request`, `needs-decision` and `handoff` remain supported. Old `progress` spawn entries still count toward helper usage.

Details: [mission fields, document paths and logs](../reference/missions/README.md).

## Mission board

Run `tmux-agents board --watch` for a live view of active work in this project. For a full snapshot, run `tmux-agents board --current-all`.

| Key | Action |
| --- | --- |
| `p` | Running work in this project (default) |
| `c` | Full current project, including the three latest completions |
| `r` | Running work across projects |
| `A` | All projects |
| ↑/↓ or `j`/`k` | Select a mission |
| Enter or Space | Expand or fold its history |
| `a` | Show earlier done missions |
| `d` | Show done agents |
| `q` or Ctrl-C | Quit |

The full board folds completed agents and older missions so current work stays readable. A mission with only done agents keeps its most recent contributor visible until the mission is complete. Use tmux copy-mode to scroll a tall board; each refresh replaces the previous screen and scrollback.

## Web views

Start `tmux-agents board --serve` and open the printed local URL. Python 3 is required. Choose a project, Running or All projects, then choose a layout:

- **List** gives compact mission rows and the latest report.
- **Lanes** separates work in progress, work ready for you and today's completions.
- **Timeline** shows activity over the past hour; it is not measured working time. Bars span first to latest activity, hatched ends mean working, diamonds mark decisions, dots mark reports, and rings mean needs you. Hover over a dot or diamond to read its entry.

Each view puts **Needs you** first. Click a mission to see its goal, team, reports, history, docs and commits. A Team chip filters the history to that contributor. Scope, layout and the open dossier travel in the URL, so browser Back/Forward restores them.

## Phone board

Run these commands in separate terminals:

```sh
tmux-agents board --serve 8765
tailscale serve --bg http://127.0.0.1:8765
```

Open Tailscale's HTTPS URL on a phone in your tailnet. Follow [Tailscale Serve setup](https://tailscale.com/docs/reference/tailscale-cli/serve) if prompted. The board listens on loopback; tmux-agents does not set up Tailscale for you.

To direct the team from your phone, run `/rc` in the main Claude conversation and connect through Claude Code Remote Control.

Add `--watch` to the first command to run both boards. Quitting watch stops its web server; a standalone server stops with Ctrl-C.

Details: [board JSON, URLs and server behavior](../reference/board/README.md).

## Screenshots

<p align="center">
  <img src="../message-request.png" width="360" alt="A request from Claude arriving in Codex's pane">
  <img src="../message-reply.png" width="360" alt="Codex's reply arriving back in Claude's pane">
</p>

<p align="center">Claude asks Codex for a review, and the reply comes back as a new message.</p>

<p align="center">
  <img src="../agent-list.png" width="360" alt="The agent list: sub agents with their status and parent, and a live preview of the selected one">
  <img src="../popup.png" width="360" alt="A hidden Codex sub agent opened in a popup from the list">
</p>

<p align="center"><code>prefix + a</code> lists your sub agents and hidden members with a live preview; members show <code>member of</code> their owner. Open one in a popup to answer it or give direction.</p>

<p align="center">
  <img src="../web-board.png" width="480" alt="The read-only web mission board on a desktop">
  <img src="../web-board-phone.png" width="180" alt="The read-only web mission board on a phone">
</p>

<p align="center">The read-only web board, on a desktop and on a phone over Tailscale.</p>
