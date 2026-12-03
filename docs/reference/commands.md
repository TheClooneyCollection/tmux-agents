# Command reference

Full command syntax is also available through each command’s `--help`.

## Commands

Agent commands below use actual names for `ME`/`PEER`. See each command's `--help` for full syntax.

| Command | Purpose |
| --- | --- |
| `tmux-agents start AGENT [--role ROLE] [-- AGENT ARGS]` | Launch an independent agent; Claude/Codex have tracking. |
| `tmux-agents start chain [DIR] [--target session[:index]] [--name NAME] [--main AGENT] [--main-resume ID] [--interface AGENT] [--worker AGENT] [--designer AGENT] [--reviewer AGENT] [--runner AGENT] [--researcher AGENT]` | Start a chain in a new window. |
| `tmux-agents chain [DIR]` | Pick or launch a project chain. |
| `tmux-agents main-sequence` | Open or edit configured project windows. |
| `tmux-connect [target] [--as NAME] [--all]` | User's connection picker or direct target. |
| `tmux-connect --from ME TARGET` | Agent connection by type, name or pane. |
| `tmux-rename --from ME PEER NAME [--exact]` | Rename yourself or a descendant. |
| `tmux-disconnect [name]` | User unlinks one peer or all. |
| `tmux-peers [--ids] [--me]` | Show identity and connections; `--me` prints just your name. |
| `tmux-ask [--any] [--reply\|--notice\|--note] [PEER] [--summary TEXT] [msg...]` | Send a direct positional/stdin body; summary retains full text behind a pointer. Nameless replies use the latest requester; use only with one open request and put `--` before a positional body. `--any` permits unlinked targets. |
| `tmux-notes [--all] [--since 10m\|2h] [--keep-unread] [--count]` | Read quiet notes; default reads and marks unread entries, while `--count` only counts unread notes. Bare `tmux-notes --count` is the fast statusline form using `$TMUX_PANE`. |
| `tmux-read ID` | Read any retained message by ID (7-day retention; no tmux connection needed). |
| `tmux-ask --pending` | Inspect queued/undelivered messages. |
| `tmux-ask --retry [--to PEER]` | Retry saved messages. |
| `tmux-peek PEER [lines]` | Read peer output; default 40 lines. |
| `tmux-shell [--from AGENT] [--client CLIENT] [--pane OPENER]` | Open an independent or explicitly owned shell popup. |
| `tmux-spawn [AGENT] --role ROLE` | Spawn using configured role agent, args and name. |
| `tmux-agents chain-config [ROLE] [--args] [--sources]` | Inspect role settings; `secondary` aliases `interface`. |
| `tmux-spawn --role ROLE [--member] [--mission ID] [--open] [task]` | Spawn with a positional or stdin brief; also accepts `--name`, `--split` and `--for`. |
| `tmux-spawn --list-closed` | List saved conversations. |
| `tmux-spawn --resume PEER` / `--resume-id ID [--here]` | Reopen a conversation, optionally in the current shell pane. |
| `tmux-agent-report [--needs-you] [--mission ID] "text"` | Report progress or user attention; optionally log mission progress. |
| `tmux-agents status [--notes] [--handoff] [--missions full] [PEER]` | Orient or inspect a peer; `resume` is an alias. |
| `tmux-agents role ROLE [--from ME]` | Claim your own top-level pane's chain role. |
| `tmux-agents chain-config set ROLE AGENT [-- ARGS]` | User or main only; Codex prompts. Update live defaults and print tmux.conf lines; args are space-separated without quoting. |
| `tmux-agents ci [--watch] [REF]` | Summarize checks for a commit, optionally waiting. |
| `tmux-agents` | Open the agent list. |
| `tmux-dismiss --from ME PEER` | Close a descendant and its subtree. |

## Status and resuming

`tmux-agents status [--notes] [--handoff] [--missions full] [PEER]` gathers the routine orientation checks; `resume` is an alias. It shows your identity, role, parent, depth and kind; peers with state, age and waiting descendants; the configured roles; open project missions with the last three log lines for missions you own; unread-note counts and senders; queued-message counts; and the project-root `HANDOFF.md` state. Empty sections are omitted. Role lookup uses `@role`, falling back to the name suffix. `tmux-peers --me` prints just your name.

When the caller has no `@parent` or `@role`, status prints a claim hint; `status PEER` never prints it. Run `tmux-agents role ROLE [--from ME]` to claim your own live named top-level pane as `main`, `designer`, `interface`, `worker`, `reviewer`, `runner` or `researcher`; `secondary` aliases `interface`. Missing tracking starts idle and a missing agent ID is created. A missing recorded kind is recovered from the pane process tree (Claude, Codex or a configured Codex profile); a Claude resume UUID is saved when available. Codex profiles are identified from the matched process's `CODEX_HOME`; unavailable or unmatched environments retain `codex`. Existing kinds and conversation IDs are preserved. If detection fails, the command reports it and still claims the role. Repeating the same role preserves state; a different existing role is refused. Parented helpers keep their spawn role and cannot claim any role. Trusted panes may omit `--from`; unpinned Codex supplies its verified name.

`--notes` prints unread notes and marks them read. `--missions full` expands mission details. Plain `status` never prints the handoff body: it reports absent/present, tracking and ignore state, and warns if tracked. `--handoff` explicitly includes the body. Resume after a context clear belongs to the separately maintained wrap-up skill; `status` remains a read-only orientation command. `status PEER` shows that agent's state and last five screen lines.

## Opening an agent

Run `tmux-agents open NAME` to show an exact live agent name to the user. It uses the most recently active client showing the caller's session. Hidden agent sessions schedule the same popup viewer as the list without waiting for it to close; other panes become the client's active pane. Detaching the viewer returns to the list. Unknown or exited agents and sessions without a client produce an error. No peer connection is required.

## Starting agents

A chain is your team: one main agent you talk to, plus the helpers it spawns by role.

From a tmux shell:

```sh
tmux-agents start AGENT [--name NAME [--exact]] [--role ROLE] [-- AGENT ARGS]
tmux-agents start ROLE [--name NAME] [-- AGENT ARGS]
```

Choose `claude`, `codex`, a configured Codex profile or an executable basename on PATH; profiles take precedence over same-named executables. The launcher names the pane. For Claude/Codex it pins identity and supplies turn tracking without editing global agent configuration. Other executables have [limited support](../guides/agents.md), without automatic tracking, permission setup or resume. It keeps the agent's permission defaults. Arguments after `--` pass through unchanged, including resume arguments; top-level sessions cannot be reopened with `tmux-spawn --resume`.

`start main` (or designer, interface, worker, reviewer, runner, researcher) uses the configured role agent and arguments and names the pane `<project>-<role>` exactly, with project taken from the current directory basename. `--name` overrides that exact name; `secondary` aliases interface. Arguments after `--` replace role defaults; a bare `--` clears them. For Claude roles only, `-- --resume ID` keeps role defaults before the resume arguments. In configured Claude role arguments, `{name}` expands to the final pane name, including any collision suffix; explicit CLI arguments and other agents keep it literal. `start AGENT --role ROLE` assigns the role without changing the selected agent or supplying role arguments. Both forms validate roles like `tmux-agents role ROLE`. Status and explicit needs-you warn on stderr when a tracked caller has no role; claim it with `tmux-agents role ROLE --from NAME`. Exit resume hints preserve the role.

Plain Claude/Codex launches start idle. Incoming requests, progress reports or turn-start hooks start work; opaque agent arguments do not change the initial state. Agents without tracking show `-` and no worked time, but can still exchange messages. Codex shell wrappers pin identity only; prefer `start` for tracking.

Exiting saves work, clears agent state and returns to the shell. Reusing a named pane from its own terminal retains its name and connections; `--name` can rename it first. Invalid or taken names refuse without changing it. Another terminal cannot take over a named pane.

```sh
tmux-agents start chain [DIR] [--target session[:index]] [--name NAME] [--main AGENT] [--main-resume ID] [--interface AGENT] [--worker AGENT] [--designer AGENT] [--reviewer AGENT] [--runner AGENT] [--researcher AGENT]
```

This opens a window in DIR (default `$PWD`) and starts the selected main. Without `--target`, it opens and focuses the new window in the current tmux session. With `--target session[:index]`, it creates a detached window in an existing session without changing focus; a bare session uses its next free window index. Target mode needs no caller pane or `TMUX` variable when tmux can reach the existing server. The window name is `--name NAME`, or DIR's basename by default (`root` for the filesystem root). Both `automatic-rename` and `allow-rename` are disabled before the agent starts. Chain `--name` names the window; `start AGENT --name` names the agent pane.

Add `--main-resume ID` to resume only the main conversation; mission agents start fresh. Claude receives `--resume ID`, then the launcher waits for its empty input prompt, submits `/rc`, and sends the chain brief. If `/rc` opens the already-connected Remote Control management dialog, the launcher uses its Esc-to-continue action first. Codex and configured Codex profiles receive `resume ID` with the brief, without `/rc`. Chain naming is unchanged. The option expects a conversation UUID from Claude's project session file or a rollout file in the selected Codex home. Missing, malformed, unavailable or wrong-kind IDs warn on stderr and start a fresh main; unsupported executables also warn and start fresh. Stdout remains only the pane ID. If Claude does not reach an empty prompt within about a minute, a warning appears in its pane and the brief is not sent; resolve startup dialogs and send the brief manually.

Inspect all seven roles and model arguments with `tmux-agents chain-config --args --sources`; roles accept Claude, Codex, configured profiles or executable basenames on PATH. `tmux-agents status` includes the resolved roles. All seven agents and their args are snapshotted at chain launch and forwarded to descendants; `@role main` identifies the main pane. A main started outside the chain launcher claims it with `tmux-agents role main --from ME`, so the board pins its tree. See [Chain roles](configuration.md#chain-roles) for settings and precedence.

Options can appear before or after DIR. All seven role choices are validated before creating the window. Success writes exactly the new pane ID followed by a newline to stdout; errors go to stderr with a nonzero exit status.

```sh
tmux-agents start chain . --target work --name review --worker codex
tmux-agents start chain --target work:4 --name review . --main codex
```

These examples require an existing `work` session; `work:4` requires a free window index. There is no new socket flag. For a named server, use a `tmux -L NAME` wrapper on PATH, or set `TMUX` to that server's socket path. For isolated testing, obtain and validate the path before invoking the launcher (the named test server must already be running with stub agents):

```sh
if tmux -L chain-test has-session; then
  chain_socket=$(tmux -L chain-test display-message -p '#{socket_path}')
  case "$chain_socket" in
    ''|*/default) echo 'Unsafe test socket' >&2 ;;
    *) TMUX="$chain_socket" tmux-agents start chain . --target work --name review ;;
  esac
fi
```

Saying “start the chain” to an existing top-level agent keeps it as main. Role settings affect new chains only. Main keeps its permission defaults; Claude/Codex members use `sub_auto` (default `on`). Codex main has identity pins and turn-end notify but no turn-start hook. Use a plain `tmux-agent-report "<task>"` to show directly typed work before turn end.

## Connecting agents

Press `prefix + A` to connect existing panes. The popup previews this window's panes; `ctrl-a` switches to every window and remembers that choice. For unnamed panes, ↑/↓ selects name fields, typing edits and Enter accepts.

Or tell your agent “connect codex and ask it to review this diff”. It runs `tmux-connect --from ME codex`, then sends the request. Agent mode generates names without a form. `claude`/`codex` selects that type in this window; multiple matches require choosing an exact name or pane ID.

For another window, use `codex@stone-age` (project name or part), `claude@2` (window) or `claude@work:2` (session and window). `tmux-connect --from ME --list` lists candidates when the description is less specific. Cross-window connections send the other agent a notice. Type and `kind@window` shortcuts are Claude/Codex only; connect other agents by exact name or pane ID.

The COMMAND column in `tmux-peers` and `tmux-connect --list` shows the recorded agent kind or Codex profile for tracked agents, rather than a launcher shell. It adds `(exited)` when that executable is absent from the pane process tree. Untracked and shell panes retain the raw foreground command. Type shortcuts use the same agent identity.

Borders show `name ⇄ peers`. Links are one-to-one: A↔B and B↔C do not link A↔C. See [naming](../guides/sub-agents.md#renaming-agents) for generated labels.

## How messages flow

Claude's `UserPromptSubmit` hook supplies an unread-note summary at turn start, with sender counts, the latest first line and the command to read them; it is silent with no unread notes. Codex has no prompt hook, so its skill requires `tmux-agents status --notes` once at the start of each turn. A hook summary leaves notes unread; a successfully delivered digest advances the cursor to its last included note.

Agent coordination, digest handling and reply rules live in the [tmux-agents skill](../../skills/tmux-agents/SKILL.md#receiving-a-message).

Notes follow stable agent IDs across closure and reopening for seven days; empty notes are rejected. `--note` excludes `--reply` and `--notice`, and accepts `--any`, summary and file input. Mission logging is local; a mission label in the body is plain text.

Read `tmux-notes` to see unread notes grouped by sender, ordered by time within each group, with `HH:MM` and message IDs. Each receiver has one read cursor over increasing note IDs. Reading advances it to the last printed note; `--keep-unread` preserves them. `--all` includes read notes, `--since 10m` or `--since 2h` limits the time range, and `--count` prints only the unread count without consuming notes. Summary attachments still use `tmux-read <id>` for their full text.

For a Claude statusline, bare `tmux-notes --count` reads the current `$TMUX_PANE` with one tmux lookup and no Perl or JSON scan. Missing pane identity or note storage prints `0`. For example, this fragment appends the unread count to an existing statusline script; it does not change Claude configuration:

```sh
unread="$(tmux-notes --count)"
printf '%s unread' "$unread"
```

See [standard input](#standard-input) for body validation and lock timeouts.

`--summary TEXT` retains the full stdin or positional body for seven days and delivers the summary plus `Read the full message here: tmux-read <id>`. It works for requests, replies, notices and quiet notes. Without it, the message is sent in full. Existing `--message-file PATH` input remains compatible; routine messages need no temporary file.

Typing or scrolling delays delivery. `queued` means sent: do not resend. Leaving copy mode or becoming idle allows delivery in order; [configuration](configuration.md) controls idle, copy-mode and attention thresholds. Long waits show `✉`. If the receiver disappears, the message stays saved and the sender is notified; reopening a resumable receiver retries its messages.

Use `tmux-ask --pending` to inspect saved messages and `tmux-ask --retry --to PEER` to retry a live receiver, or omit `--to` for all available receivers. Unavailable destinations stay saved.

Message markers separate agent text from any user draft submitted with it. Agents treat text outside the markers as yours. Keep messages short when possible. When content would flood the receiver's chat, pass the full body with `--summary` as above. Ordinary messages, including file-only sends, are never truncated, split or archived. Retained messages last 7 days even after delivery; requests reuse their request ID, while replies and notices get independent message IDs. Any agent or user in a plain shell can read an ID across socket directories without contacting tmux. Missing or expired IDs produce an error. Read the full text when the summary is not enough. Separate document files are for content that must outlive 7 days or be edited. When relaying a message needing little or no change, add only your own short note and the original pointer line.

## Compatibility flags

Compatibility accepts old `--request-id` arguments but ignores their values with a note. Old report `--waiting` and `--local` forms become plain progress; `--local-done` is a successful no-op. Existing archived `r…` IDs remain readable until expiry. This deprecation window lasts at least through the following release; removing the flags needs a separate decision.

## Sub agents

For the human workflow, see [work with sub agents](../guides/sub-agents.md); agent coordination follows the [spawn skill](../../skills/tmux-agents/SKILL.md#sub-agents).

### Start a helper

Explicit agent arguments follow tmux-agents’ injected flags and work with `--split`, `--member` and `--for`; saved arguments are restored on resume.

Without `--role` or an explicit agent, helpers inherit the named caller's recorded agent kind and Codex profile, ahead of the calling process's environment. Without a recorded kind, the pinned agent or configured `CODEX_HOME` supplies the default. Plain `codex` uses its default home. Use a bare agent selector only for a user-requested agent override; `--role R WORD` accepts only `claude`, `codex` or configured profiles; other executables use a leading AGENT selector. For other executables, a supplied spawn task is not sent: use the printed full name and resend the actual brief with `tmux-ask` once the agent is at its prompt. See [manual task delivery](../guides/agents.md#sending-the-first-task). They open hidden, one window each in a project session such as `agents-api`. Use the full name printed by spawn; [naming rules](../guides/sub-agents.md#renaming-agents) apply.

`tmux-spawn --role ROLE` selects a role's configured agent, model arguments and name; `--mission ID` puts the mission before the default role name: `<kind>-<project>-m<N>-<role-name>` (for example `codex-tmux-agents-m23-worker` or `claude-tmux-agents-m22-runner`). Without a role name, it uses `<kind>-<project>-m<N>`. Collision suffixes `-2`, `-3`, ... come at the very end of the name. Live agents are not renamed. Explicit `--name` and `--exact` retain precedence. Without `--mission`, naming stays unchanged. A positional agent wins over the role agent and warns when role args are dropped. `-- ARGS` replaces role args; bare `--` clears them. Roles apply only to new helpers, not main or resumed agents. Inspect them with `tmux-agents status` or `tmux-agents chain-config --args --sources`. The new pane records its canonical role in `@role`.

`--` now always separates agent arguments; it no longer introduces task text. Put positional task text before `--`, or use stdin. A lone multi-word value after `--` produces a warning when it looks like the former task form; arbitrary positional arguments cannot be identified reliably.

| Spawn option | Effect |
| --- | --- |
| `--mission ID` | Validate the mission, append its ID to the default role name (or the kind/project prefix without a role) and log `spawned NAME (role)`. Set `@mission` and save the tag for resume, for every role; preserve the existing owner. |
| `--open` | Open the new agent for the user after spawn. |
| `--plain` | Silence the warning about inheriting an agent instead of selecting a role. |
| `--split PEER` | Place the helper visibly beside a named pane, using the caller's directory. |
| `--right` / `--below` | Choose direction with `--split`; right is the default. |
| `--size N%` | Choose its share with `--split`; default 50%. |

### States and worked time

See the [state table](../guides/sub-agents.md#states-and-worked-time).

Done agents show their last report as `done · <text>` in list activity and the status chip. With no report, the list keeps `no report yet` and the chip shows `done`. The list truncates the combined text to its activity column; tmux clips the chip to available status-line space. Stored activity and preview text stay unchanged.

Manual clearing with Claude `/clear` or Codex `/new` is supported. Tracking and `tmux-spawn --resume` follow the newest conversation when its hooks report it. Only a verified Codex thread switch treats its first turn end as current, drops an absent prior delivery token, and leaves any cross-conversation reply obligation unchanged without sending a stop reminder; later notifications retain the normal stale-delivery guard. Existing pane names, members and connections stay in place.

Helpers report progress with `tmux-agent-report "running tests"`. This starts work from idle or done. Every ended turn returns to idle or done, including a turn waiting for CI, a background command or another agent. A notice-only turn runs as working from idle or done, but preserves existing needs-you attention. Codex has no turn-start hook: directly typed work may show idle until a report or turn-end notification. Codex runtime approval prompts have no permission hook. Spawned Codex helpers and profiles detect the startup `Folder access` / `Trust this folder?` screen, show `⚠ permission` and notify their parent once that the task has not started. Open the pane and make the trust choice yourself; tmux-agents never confirms it. The permission marker clears when the dialog closes.

A non-working parent shows `waiting on <names>` for its nearest working descendants, including members. The walk passes through idle, done and needs-you agents and stops at each working one. Working parents keep their own report. Counts use each agent's own state. Unrelated and cross-project requests do not appear in this suffix. If a member has stopped, inspect its last report or pane and pick up any finished result.

`4m · worked 1h5m` means current-state age and total active working time. Permission, needs-you and message waits pause the same turn; idle/done complete it. Pauses and waits after turn end do not count; `turns` counts actual turns. Reopening retains saved work; abrupt removal can lose the uncheckpointed interval. See [accounting](../design/state-and-protocol.md#working-time-accounting) and [preview details](../design/sub-agents.md#browsing-tmux-agents).

### Close and reopen

Parents dismiss finished helpers with `tmux-dismiss --from ME PEER`; users can close any agent. Dismissal closes descendants first, retaining records. After a parent exits or is replaced through the launcher, a relaunched agent with the same exact name can also dismiss its detached helpers and their descendants. This does not re-adopt them or grant other ownership permissions; peer connections alone do not qualify. `--keep-children` leaves direct children unowned. `--done` skips members and any subtree containing members or unfinished work. A done helper may still be waiting for its own background command, so inspect its result before cleanup. Parents see closures in `tmux-peers`, without interruption.

Closed conversations remain listed for [7 days by default](configuration.md). `enter` reopens, `ctrl-o` reopens and jumps, `ctrl-x` forgets. Reopening always uses a hidden window, preserving membership and reconnecting to the original parent if still live; otherwise the [resume rules](../design/sub-agents.md#closing-and-telling-the-parent) apply.

`tmux-spawn --resume PEER` requires a unique closed match. For duplicate names, use `--list-closed`, then `--resume-id ID`. Resume keeps the recorded agent/profile; records without a kind fall back to the live parent. An explicit agent before the options overrides this choice and is retained for later resumes. Labels may acquire a suffix if taken. Codex must finish a turn before its conversation can be reopened. Saved messages follow the original identity, never another agent reusing its label. Legacy records migrate automatically; see [recovery instructions](../design/state-and-protocol.md#recovery).

To resume a closed child in the current shell pane, run `tmux-spawn --resume-id ID --here` from a returned or verified interactive shell. The pane is reused, and its saved parent and membership are restored. A missing parent stays disconnected. The default `--resume` form still opens a hidden window. Claude and Codex print a resume command when their pane returns to the shell; top-level agents use `tmux-agents start`, while sub agents include `--here` to resume in place.

### Members and ownership

| Role | Lifecycle |
| --- | --- |
| Ordinary helper | Task-specific; parent dismisses when finished. |
| `--member` | Long-lived; hidden members appear in the default list as `member of <owner>`, scoped through their parent chain by `ctrl-t`. Visible members require `ctrl-a`; attention still appears globally. Excluded from ordinary chip counts and done cleanup. Close explicitly. |

Only top-level callers can create members, including for another owner. Existing agents cannot convert to members; restart the chain.

`tmux-spawn --for PEER "brief"` creates a helper owned by that connected peer, linked only to it and initially idle. The owner receives the brief, introduces itself and sends the first task. Add `--member` for a standing member.

Depth always counts from the caller plus one, including `--for`; default maximum is two. Helpers do not inherit membership. A chain's main creates its interface member at depth 1; interface creates ordinary workers at depth 2, with no further helpers. See [Starting agents](#starting-agents) and the [chain skill](../../skills/agent-chain/SKILL.md) for layout and handoff.

## Renaming agents

Suggested names use `<kind>-<dir>-<N>`, with `~` for home. A recognised recorded kind supplies `claude` or `codex` despite launch wrappers; configured Codex profiles use `codex`. Unrecognised kinds or removed profiles fall back to the current command, omitting shell prefixes.

`--name auth-review` adds that kind/directory prefix, keeping an already matching prefix. Spawn suffixes collisions; rename refuses them. Prefixed mode sanitises characters; exact mode validates them. See [character rules](../design/state-and-protocol.md#naming) and [configuration](configuration.md).

`tmux-rename --from ME PEER main` renames yourself or a descendant; the user can omit `--from` to rename any agent. `--exact` keeps the supplied name verbatim. The agent and peers receive notices. Use the printed full name thereafter; old names have no aliases. IDs, ownership, queued messages and history survive. Only live labels must be unique. `tmux-connect --as NEW` also renames, keeping its verbatim-name behaviour.

## Shell panes

Press `prefix + C-s` to choose a command from saved shell history or type a new command. The picker supports fish, bash and zsh, deduplicated newest first. Enter accepts the selected history entry, or your query when nothing matches. Alt-Enter always runs the query; Esc cancels without creating a pane. The history picker uses fish for fish history and Perl for bash/zsh history, with fzf for selection; it needs no Python runtime.

Press `prefix + S` for a plain interactive shell. Both modes run in a hidden `agents-<project>` session, in the opener's current directory, and show a popup. The lowercase `prefix + s` keeps tmux's session picker. [Configure both shortcuts](configuration.md#shell-popup-key) before sourcing the tmux configuration; `none` disables either one.

```sh
tmux-shell [--from AGENT] [--client CLIENT] [--pane OPENER]
tmux-shell --from ME --command 'printf "%s\n" "hello world"'
tmux-shell --pick
```

Commands run through the configured default shell, so fish syntax and shell functions work as they do in that shell's command environment. Pass the entire command as one argument; quoting, dollar signs, semicolons and newlines are command data until that shell executes them. Agents pass `--command` directly instead of opening the picker.

A command exiting zero shows `ok` and counts down for three seconds before closing. Press any key during the countdown to keep the pane and enter an interactive shell. A nonzero exit shows `failed N` and immediately leaves an interactive prompt in the same working directory. Configure the nonnegative integer `@tmux_agents_shell_close_secs` or `TMUX_AGENTS_SHELL_CLOSE_SECS`; `0` closes successful commands immediately.

`--client` selects the popup client. `--pane` selects the opener and directory, never ownership. User-created panes are independent, even when opened from an agent pane. Agents always supply their actual name with `--from ME`; dismissing an owner recursively closes its command and shell panes and clears owned command records.

`prefix + d` detaches while work continues. `prefix + a` shows command text and `running`, `ok` or `failed N`. Enter reopens a live pane. After a command pane exits, its result stays listed until `ctrl-x` clears it; a completed record only shows details and cannot reopen or rerun a command. `ctrl-x` on a live command closes it and clears its record. Plain shells leave no record when they exit. Command records are not agent conversations and have no resume, task protocol or worked-time accounting.

The picker asks the configured fish shell for `history --null`; this starts fish with its non-interactive configuration, so custom history functions and startup settings can affect the result. Bash/zsh history files are parsed as data using Perl. Commands still buffered by another shell may not be visible. `HISTFILE` overrides bash/zsh defaults when exported; fish uses its exported history name and XDG data directory. Timestamped bash history can preserve multiline entries; without timestamps each line is treated as a separate entry because command boundaries are ambiguous. History entries are not executed while loading, and unsupported shells still allow a new query. This records command text and result, not terminal output or a transcript of later interactive commands.

All shell message and target guards also apply to command panes. Borders show only their name; they are not agent peers. `tmux-ask` refuses them, including `--any`, `--reply` and queued retries. `tmux-connect`, `tmux-rename` and `tmux-spawn --for` or `--split` refuse shell targets. `tmux-peek SHELL` may read a live shell owned by you or one of your descendants.

## Checking CI

Output is limited to 20 lines, including a failing job’s log tail.

Run `tmux-agents ci` in a Git repository to summarize GitHub Actions runs for
`HEAD`, or pass a commit or branch as `REF`. Add `--watch` to wait for the runs
already found to complete. It requires an authenticated GitHub CLI (`gh`).
The command exits with `0` for passing checks, `1` for failures and `2` for
pending checks or no runs yet; failures include a short log excerpt.

## Standard input

For `tmux-ask` and `tmux-spawn`, positional text conflicts with immediately available non-empty stdin. Empty stdin and open idle pipes are accepted without waiting. Stdin-only input must reach EOF within two seconds, including when a producer sends data but leaves its pipe open. A timeout rejects the whole body. `--message-file` still ignores stdin. Inputs are read and validated before identity or queue locks; lock acquisition fails after five seconds with the lock path. A single `tmux-ask` argument that is not a known recipient fails with `missing recipient`; supply the recipient before the body, or use `--reply -- "body"`.

Hook reports read protocol payloads, including Claude JSON. Connection pickers read interactive selection; dismissal confirmations use `/dev/tty`. Agent lists use generated rows for fzf and terminal keypresses. Shell popup metadata uses an internal here-string; shell history reads files and subprocess output, while history confirmation and shell-run keypresses use the terminal. These inputs are not agent message files.

## Installation

To try installation safely, run `./install.sh --home /tmp/tmux-agents-home`.
The installer creates that home, keeps inherited `CODEX_HOME`, `TMUX_AGENTS_CODEX_HOMES`
entries and `BIN_DIR` only when they resolve inside it, and defaults commands to
`DIR/.local/bin`. It skips turn-state migration, and
prints configuration paths for the sandbox. `--dry-run` previews without writing.
Without `--home`, linked worktrees and destinations outside `$HOME` are refused
before any write, including in dry-run mode. `--force` explicitly overrides those
guards for a normal install and also backs up and replaces conflicting real files.
Codex homes outside `$HOME` therefore need `--force`. Sandbox installs still cannot
write outside their home, and `/` is refused as HOME even with `--force`.
All installs discover Codex accounts only from environment variables, never tmux
settings; export the account map before installing profiles configured only in tmux.
Runtime discovery is unchanged: empty account maps still fall back to tmux settings.

## Agent selection and manual delivery

### Choosing an agent

`tmux-agents start AGENT`, `tmux-spawn [AGENT]`, chain role settings and `tmux-agents chain-config` accept `claude`, `codex`, configured Codex profiles and executable basenames on PATH. A configured profile takes precedence over a same-named executable. Supply a command name, not a path or a shell command string. `start chain` retains its special meaning as the chain launcher.

Prefer `tmux-spawn --role ROLE` for chain helpers. A user-requested agent override can precede options. After `--role ROLE`, only `claude`, `codex` or configured profiles are recognized as agent selectors; other executable overrides must precede options. Inspect the printed resolution and any role-args warning. A leading single word is validated as an agent selector; use the existing options-first task form for a bare task instead. `tmux-agents start AGENT -- ...` and `tmux-spawn AGENT [options] -- ARGS...` pass explicit agent arguments through unchanged; spawn records them and restores them on resume. Other executables receive no injected initial prompt and no Claude/Codex flags, but still receive arguments after `--`. Validation by `chain-config` does not run the executable, and its role/value/source output is unchanged.

### Sending the first task

For an unknown executable, a task supplied to `tmux-spawn` is **not sent**. The existing spawn result explains the manual step. Keep the task text: once the new agent is visibly at its input prompt, the sender must resend the actual brief with `tmux-ask`, using the full assigned name. There is no automatic first-task delivery when the prompt appears.

See the [manual first-task recipe](../guides/agents.md#sending-the-first-task).

Add `--from ME` for unpinned Codex or an unknown executable whose identity is not pinned. Put the goal, paths and constraints directly in the body; add `--summary TEXT` for a large report to retain its full body and deliver a `tmux-read` pointer. Do not assume that the other agent can load an installed skill. The envelope supplies the sender, receiver and reply command; that agent needs shell access and permission to execute it. Unknown executables use explicit `--from` for replies and later commands.

Normal queue rules still apply after you send: `queued` means the message is retained, so do not send it again. That differs from a spawn task reported as not sent. Use `tmux-ask --pending` to inspect undelivered messages. Closing an unsupported conversation does not make it resumable; a new launch is a new conversation.

### Chains and waiting

Other executables may be selected for main, secondary or worker. A new chain with an unknown main receives **no initial chain prompt**; send the actual chain brief manually once that main is at its prompt. There is no agent-chain skill integration for these tools, and naming an executable does not teach it how to coordinate the chain. Main and secondary are particularly risky choices because delegation and coordination depend on that protocol. Supervise them; a known Claude/Codex coordinator with a manually instructed worker is easier to operate.

For an unknown secondary, the main must send the role and actual goal manually after the prompt is ready. With `--for`, the owner receives the introduction brief as usual and must send the worker its actual task when ready. Do not tell unknown agents to load an unavailable skill.

Waiting logic is unchanged: a live untracked child can leave a tracked parent working indefinitely. The status chip cannot prove that the unknown agent finished or needs permission. Inspect its pane and explicitly dismiss it when its work is complete. No new automatic completion or parent-wait behavior is implied by accepting its executable name.

## Message kinds and replies

A request saying “no reply needed” still starts work and leaves the sender awaiting a reply. Replies carry no request-ID matching. Nameless replies choose the latest requester; name the peer when several requests are open. Only explicit `tmux-read` pointers identify retained content; a delivered header token alone does not.

A decision request includes the proposed default and what is blocked. Top-level agents needing the user appear in the default list and chip. The question remains as activity through turn end; ordinary progress or a non-notice turn start clears it, while notice-only turns preserve it.
