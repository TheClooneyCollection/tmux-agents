# Agent lifecycle

## Status and resuming

`tmux-agents status [--notes] [--handoff] [--missions full] [PEER]` gathers the routine orientation checks; `resume` is an alias. It shows your identity, role, parent, depth and kind; peers with state, age and waiting descendants; the configured roles; open project missions with the last three log lines for missions you own; unread-note counts and senders; queued-message counts; and the project-root `HANDOFF.md` state. Empty sections are omitted. Role lookup uses `@role`, falling back to the name suffix. `tmux-peers --me` prints just your name.

When the caller has no `@parent` or `@role`, status prints a claim hint; `status PEER` never prints it. Run `tmux-agents role ROLE [--from ME]` to claim your own live named top-level pane as `main`, `designer`, `interface`, `worker`, `reviewer`, `runner` or `researcher`; `secondary` aliases `interface`. Missing tracking starts idle and a missing agent ID is created. A missing recorded kind is recovered from the pane process tree (Claude, Codex or a configured Codex profile); a Claude resume UUID is saved when available. Codex profiles are identified from the matched process's `CODEX_HOME`; unavailable or unmatched environments retain `codex`. Existing kinds and conversation IDs are preserved. If detection fails, the command reports it and still claims the role. Repeating the same role preserves state; a different existing role is refused. Parented helpers keep their spawn role and cannot claim any role. Trusted panes may omit `--from`; unpinned Codex supplies its verified name.

`--notes` prints unread notes and marks them read. `--missions full` expands mission details. Plain `status` never prints the handoff body: it reports absent/present, tracking and ignore state, and warns if tracked. `--handoff` explicitly includes the body. Resume after a context clear belongs to the separately maintained wrap-up skill; `status` remains a read-only orientation command. `status PEER` shows that agent's state and last five screen lines.

## Opening an agent

Run `tmux-agents open NAME` to show an exact live agent name to the user. It uses the most recently active client showing the caller's session. Hidden agent sessions schedule the same popup viewer as the list without waiting for it to close; other panes become the client's active pane. Detaching the viewer returns to the list. Unknown or exited agents and sessions without a client produce an error. No peer connection is required.

## Starting agents

A chain is your team: one main agent you talk to, plus the helpers it spawns by role.

From your project directory:

```sh
tmux-agents start AGENT [--name NAME [--exact]] [--role ROLE] [-- AGENT ARGS]
tmux-agents start ROLE [--name NAME] [-- AGENT ARGS]
```

Choose `claude`, `codex`, a configured Codex profile or an executable basename on PATH; profiles take precedence over same-named executables. The launcher names the pane. For Claude/Codex it pins identity and supplies turn tracking without editing global agent configuration. Other executables have [limited support](../../guides/agents.md), without automatic tracking, permission setup or resume. It keeps the agent's permission defaults. Arguments after `--` pass through unchanged, including resume arguments; top-level sessions cannot be reopened with `tmux-spawn --resume`.

`start main` (or designer, interface, worker, reviewer, runner, researcher) uses the configured role agent and arguments and names the pane `<project>-<role>` exactly, with project taken from the current directory basename. `--name` overrides that exact name; `secondary` aliases interface. Arguments after `--` replace role defaults; a bare `--` clears them. For Claude roles only, `-- --resume ID` keeps role defaults before the resume arguments. In configured Claude role arguments, `{name}` expands to the final pane name, including any collision suffix; explicit CLI arguments and other agents keep it literal. `start AGENT --role ROLE` assigns the role without changing the selected agent or supplying role arguments. Both forms validate roles like `tmux-agents role ROLE`. Status and explicit needs-you warn on stderr when a tracked caller has no role; claim it with `tmux-agents role ROLE --from NAME`. Exit resume hints preserve the role.

Plain Claude/Codex launches start idle. Incoming requests, progress reports or turn-start hooks start work; opaque agent arguments do not change the initial state. Agents without tracking show `-` and no worked time, but can still exchange messages. Codex shell wrappers pin identity only; prefer `start` for tracking.

Exiting saves work, clears agent state and returns to the shell. Reusing a named pane from its own terminal retains its name and connections; `--name` can rename it first. Invalid or taken names refuse without changing it. Another terminal cannot take over a named pane.

```sh
tmux-agents start chain [DIR] [--new-window] [--target session[:index]] [--name NAME] [--profile NAME] [--pick|--no-pick] [--main AGENT] [--main-resume ID] [--interface AGENT] [--worker AGENT] [--designer AGENT] [--reviewer AGENT] [--runner AGENT] [--researcher AGENT]
```

Inside tmux, this runs the selected main in the current interactive shell pane, in DIR (default `$PWD`). It preserves the window, its existing label and rename settings at launch (the existing tmux rename policy still applies to agent output), and returns the agent exit status to the original shell without changing that shell’s directory. It requires the actual pane terminal and refuses occupied agent panes. Use `--new-window` or `--name NAME` to open and focus a separate window in the calling session. Outside tmux, it creates a session named after DIR's basename (`root` for `/`, with `.` and `:` replaced by `_`), or adds a new window to an existing session of that exact name. When both stdin and stdout are terminals, it attaches to that session. Otherwise it leaves the session running and writes exactly the new pane ID followed by a newline to stdout. Attachment failure returns an error without switching another client. Plain agent and role launches outside tmux use the same session behavior, with the current directory as DIR. With `--target session[:index]`, it creates a detached window in an existing session without changing focus; a bare session uses its next free window index. Target mode needs no caller pane or `TMUX` variable when tmux can reach the existing server. The window name is `--name NAME`, or DIR's basename by default (`root` for the filesystem root). Both `automatic-rename` and `allow-rename` are disabled before the agent starts. Chain `--name` names the window; `start AGENT --name` names the agent pane.

Add `--main-resume ID` to resume only the main conversation; mission agents start fresh. Claude receives `--resume ID`, then the launcher waits for its empty input prompt, submits `/rc`, and sends the chain brief. If `/rc` opens the already-connected Remote Control management dialog, the launcher uses its Esc-to-continue action first. Codex and configured Codex profiles receive `resume ID` with the brief, without `/rc`. Resume does not change naming: both placements, with or without a named profile, default to `<kind>-<project>-main`, with `-2`, `-3` and so on for actual collisions. The option expects a conversation UUID from Claude's project session file or a rollout file in the selected Codex home. Missing, malformed, unavailable or wrong-kind IDs warn on stderr and start a fresh main; unsupported executables also warn and start fresh. Window launches without attachment print only the new pane ID. If Claude does not reach an empty prompt within about a minute, a warning appears in its pane and the brief is not sent; resolve startup dialogs and send the brief manually.

Profile picker: when no default chain profile is saved, an interactive `start chain` with no `--profile`, no role flag and no `--target` shows an fzf list of saved profiles (one row each with a one-line role summary, and a preview of the full role table). Enter is the same as `--profile NAME`; Esc cancels with a short stderr message, a non-zero exit and nothing created. The picker uses the terminal, so stdout still carries only the new pane ID. It works in the current pane and with `--new-window`. It is skipped when stdin or stdout is not a terminal, fzf is missing, or at most one profile exists. A saved default (`chain-profile default`) is used directly with no picker. `--pick` forces the picker even then, marks the default and preselects it; it conflicts with `--no-pick`, `--profile` and role flags, and is still skipped for `--target`, no terminal, no fzf or one profile. `--no-pick` never asks.

Select a complete [named chain profile](../configuration/roles.md#named-chain-profiles) with `--profile NAME`, or set a separate default with `chain-profile default set NAME`. Without either, the launcher uses legacy role settings. Explicit role flags override a named row; a different agent clears that row's args with a warning. The named main's args reach the actual process. `chain-profile use NAME --from MAIN` switches future role launches in that live main's chain, including launches by existing interfaces, while running agents keep their work and launch settings.

Inspect future roles and arguments with `tmux-agents chain-config --args --sources` (unpinned callers add `--from ME`). Roles accept Claude, Codex, configured accounts or executable basenames on PATH. For a named chain, `status` shows its active profile/revision and future rows separately from each live member's recorded launch agent, arguments and revision. Missing historical fields are `unknown`; launch args are not a verified current model. Without a named selection, all seven agents and args use the legacy launch snapshot; `@role main` identifies the main pane. A main started outside the chain launcher claims it with `tmux-agents role main --from ME`, so the board pins its tree. See [Chain roles](../configuration/roles.md#chain-roles) for settings and precedence.

Options can appear before or after DIR. All seven role choices are validated before changing pane or window state. Window launches without attachment write exactly the new pane ID followed by a newline to stdout. Current-pane launches use the terminal directly and print no dedicated pane-ID line. Without a usable local terminal, use `--new-window` or `--target` instead; errors go to stderr with a nonzero exit status.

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

Saying “start the chain” to an existing top-level agent keeps it as main. Legacy role settings affect new chains only; `chain-profile use` explicitly changes future role launches in one live chain. Main keeps its permission defaults; Claude/Codex members use `sub_auto` (default `on`). Codex main has identity pins and turn-end notify but no turn-start hook. Use a plain `tmux-agent-report "<task>"` to show directly typed work before turn end.

## Connecting agents

Press `prefix + A` to connect existing panes. The popup previews this window's panes; `ctrl-a` switches to every window and remembers that choice. For unnamed panes, ↑/↓ selects name fields, typing edits and Enter accepts.

Or tell your agent “connect codex and ask it to review this diff”. It runs `tmux-connect --from ME codex`, then sends the request. Agent mode generates names without a form. `claude`/`codex` selects that type in this window; multiple matches require choosing an exact name or pane ID.

For another window, use `codex@stone-age` (project name or part), `claude@2` (window) or `claude@work:2` (session and window). `tmux-connect --from ME --list` lists candidates when the description is less specific. Cross-window connections send the other agent a notice. Type and `kind@window` shortcuts are Claude/Codex only; connect other agents by exact name or pane ID.

The COMMAND column in `tmux-peers` and `tmux-connect --list` shows the recorded agent kind or Codex profile for tracked agents, rather than a launcher shell. It adds `(exited)` when that executable is absent from the pane process tree. Untracked and shell panes retain the raw foreground command. Type shortcuts use the same agent identity.

Borders show `name ⇄ peers`. Links are one-to-one: A↔B and B↔C do not link A↔C. See [naming](../../guides/sub-agents.md#renaming-agents) for generated labels.
