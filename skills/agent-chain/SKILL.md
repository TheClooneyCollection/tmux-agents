---
name: agent-chain
description: Run mission-based agent teams through tmux-agents. Use for "start the chain", "end the chain", an assigned chain role, or when the user names a chain role ("main role", "resume main", "you are main") or hands over numbered missions.
---

# Agent chain

Load `tmux-agents` for identity, messaging and lifecycle rules. A role brief joins the existing mission; only the agent receiving "start the chain" starts a new chain as main. `secondary` remains an alias for `interface`, including existing agent names.

## Roles

Read `tmux-agents status` for the configured agents, model args and sources.

| Role | Spawned by | Lifetime |
| --- | --- | --- |
| main | user | long-lived |
| designer | main | per design |
| interface (secondary) | main after plan approval | per mission |
| worker | interface | per task |
| reviewer | interface or main, when the project reviews | per review |
| runner | main or interface, when needed | per task |
| researcher | whoever needs facts | per task |

- **Main talks and decides; it does not do.** Its long-lived context is the most expensive, so keep it for the user: talk, read mission state, write briefs, send messages and make quick lookups of one or two tool calls. Delegate anything needing more than two calls or any waiting to the cheapest capable role: commands/watches to runner, research to researcher, landing to the mission interface, design to designer. If a delegate cannot solve a problem, decide or ask the user; never fix it yourself.
- **Designer** discusses directly with the user in its pane and writes the smallest plan solving confirmed problems, split by file ownership with fixed interfaces.
- **Interface** dispatches the plan, one worker per part, and lands its own mission through `done` (below). Send plan gaps to main; main grants landing turns together for a batch. Keep the pane free of prose: communicate only through `tmux-ask` and `tmux-agent-report`, and end the turn immediately after dispatch.
- **Worker** implements and tests one part in its own worktree, then integrates it into the mission branch using the compare-and-swap flow below, with no sub agents. Tests are the project's own, or its existing tests if it names none. Stop and report an unworkable plan to interface. Log started, blocked, part integrated, tests failing and tests passing with `tmux-agent-report --mission ID "..."`. The notes digest already summarizes progress for main; no extra progress reports are needed.
- **Reviewer** reviews a branch when the project asks for review or the user requests one. Use Fable for review or design only when the user asks, overriding reviewer or designer with `-- --model fable`.
- **Runner** handles ad hoc commands and, when the project wants it, CI watching; prefer scripts for repeatable runs.
- **Researcher** reads code and returns a short summary to whoever requested the facts.

Spawn by role; use the printed full name and check its resolution line. Trusted panes omit `--from`; unpinned Codex supplies its verified name. Pass briefs directly using the [message forms](../tmux-agents/SKILL.md#long-messages).

```sh
tmux-spawn --role designer --mission M5 --open 'Discuss M5 with the user and write the plan.'
tmux-agents mission send M5 'Dispatch the approved plan; spawn helpers with --role and --mission M5.'
tmux-spawn --role worker --mission M5 'Implement the assigned parser tests.'
tmux-spawn --role reviewer --mission M5 'Review the mission branch against the approved plan.'
tmux-spawn --role runner --mission M5 'Run tmux-agents ci --watch and reply with the result.'
tmux-spawn --role researcher --mission M5 'Check the specified behavior and return evidence.'
```

Pass `tmux-spawn --mission ID` when spawning for mission work: it keeps the default role name in `<kind>-<project>-m<N>-<role-name>` (for example `codex-tmux-agents-m23-worker`); without a role name, it uses `<kind>-<project>-m<N>`. Collisions add `-2`, `-3`, ... at the very end of the name. The command logs the spawn. It sets each spawned agent's `@mission` metadata for the mission board and preserves the mission owner. Transfer responsibility explicitly with `mission set ID --owner NAME` when needed. Explicit `--name`/`--exact` override mission naming; without `--mission`, role naming is unchanged. `-- ARGS` replaces role args; a bare `--` clears them. Explicit AGENT overrides are for user-requested changes and warn when role args are dropped. Only the user or main changes live defaults with `tmux-agents chain-config set ROLE AGENT [-- ARGS]`; Codex prompts for approval. Args are space-separated words without shell quoting. The command prints persistent tmux.conf lines. A named chain uses its live main's active profile for future role launches, including launches by an existing interface. Only that main runs `tmux-agents chain-profile use NAME` (unpinned main adds `--from ME`); it leaves running agents and the persistent default unchanged. Inspect future rows and members' launch settings separately with `status`. Saving an edited profile requires another `use NAME` to apply it. Without a named selection, the chain retains its legacy launch snapshot. Apply instruction-file preferences through launch flags or legacy settings; preserve an explicitly selected named profile at spawn. See [role settings](../../docs/reference/configuration/roles.md#chain-roles). Other executables need [manual brief delivery](../../docs/guides/agents.md#sending-the-first-task).

Interface is main's `--member` at depth 1. Its workers, reviewer and runner are ordinary sub agents at depth 2 and cannot spawn further. A depth-2 agent needing research asks its interface to dispatch it. Only main is long-lived. Hidden windows are the default; use `--split` only when the user asks for a layout.

## Resuming as main

To relaunch the configured main from its shell, use `tmux-agents start main -- --resume ID` for Claude, or `tmux-agents start main -- resume ID` for Codex. This restores the main role and the exact `<project>-main` name; use `--name NAME` to retain a different label.

After a clear, "resume main role" (or a HANDOFF.md naming you main) restores your main role in this chain. The separately maintained wrap-up skill reads HANDOFF.md; this skill restores the role and dispatch flow. Run `tmux-agents status`, then follow the mission flow below: brief designers directly and dispatch approved work with `mission send`. For a small mission, ask the user once whether to dispatch it or do it directly.

## Starting the chain (main agent)

1. Run `tmux-agents status`; keep your name. The chain launcher records `@role main`. Only a depth-0 agent with no claimed role runs `tmux-agents role main --from ME` when status shows the claim hint, including when told it is the main of an existing chain.
2. Create missions with the CLI below. Start independent missions immediately, with no cap; anything that does not depend on a pending design or result starts now.
3. For each mission, follow the flow below. Existing role briefs never start another chain.

## Missions

Mission state is `${XDG_STATE_HOME:-$HOME/.local/state}/tmux-agents/missions/<project>/ID.mission` (key=value), with optional `ID.log`. Only the owner writes its mission; main may set any mission. Main creates missions with `tmux-agents mission add TITLE --goal TEXT` and sends new mission tasks, including the first dispatch, through `tmux-agents mission send ID [TEXT|-]`. Use `show ID`, `list` or `tmux-agents board --watch`. Changes go through the CLI:

- Designers and workers register plans, reports and decision docs with `tmux-agents mission set ID --doc PATH`; send retained mission reports with `tmux-ask --summary "result" --mission ID PEER "full report"`.
- `tmux-agents mission set ID --status S [--notify PEER] [--notice]` changes state and optionally sends a quiet note, or an interrupting notice. `--owner NAME` transfers ownership separately when needed.
- `tmux-agents mission done ID "report path or summary" [--notify NAME]` marks done, logs completion and optionally notifies. Send the awaited reply separately before dismissal.
- Plain `tmux-ask --mission ID` messages, `tmux-ask --note PEER --mission ID "progress"` and `tmux-agent-report --mission ID "progress"` append one local entry using explicit `--mission` or the sender pane’s `@mission`. Use `mission log ID TEXT --kind K` for other log kinds.

Statuses: `design`, `plan-ready`, `active`, `needs-decision`, `ready-to-push`, `done`. Log kinds and dossier fields are documented in the [mission guide](../../docs/guides/missions.md#project-missions). Use `tmux-ask --mission ID` for mission requests and replies: it adds `[ID title]` unless the body already starts with that mission label, and logs the message. Log kinds: `spawn`, `status`, `report` (reports/replies), `request`, `note`, `decision`, `done`; legacy `progress` stays readable. Untagged main supplies `--mission`; hooks never log. Retained reports use `--summary --mission ID` to link the report. With `--summary`, start the summary with the label. Briefs include goal, constraints and known paths.

1. **Design.** Main adds a mission, spawns `--role designer --mission ID --open` with status `design`. The user discusses the design there; designer logs decisions in the decision doc, writes the plan, registers plan and decision paths with `mission set ID --doc PATH`, then sets `mission set ID --status plan-ready` without notification flags and sends main one request with the plan path and a short summary. After a revision, send the updated summary directly; resetting the same status is not a notification.
2. **Dispatch.** After user approval, main uses `mission send ID [TEXT|-]` with the approved plan path. It starts an interface member when needed, or sends the current interface a request. Interface dispatches every independent part immediately with `--role worker --mission ID`, one worker and worktree per part. Briefs fix file ownership and interfaces. Use `mission send --base BRANCH` for an explicit dispatch base, otherwise resolve the project base branch from [project configuration](../../docs/reference/configuration/projects.md#project-base-branch). For a branch behind it, include its name and ahead commits from `git log --oneline HEAD..origin/BASE | head -5` (replace `BASE` with the configured branch).
3. **Integrate and check.** Review, tests and CI are the project's call: follow its AGENTS.md or the docs it links. With no gate stated, workers run the project's existing tests, review is optional and CI is not watched. Each mission has its own branch, kept unchecked out in every worktree during integration. Interface gives workers its branch name and expected old commit. Each worker rebases its part onto that commit, tests it, and runs `git update-ref refs/heads/BRANCH NEW OLD`, where NEW is its tested head and OLD is the given mission tip. If the ref moved, read the new tip with `git rev-parse BRANCH`, rebase the part onto it, rerun affected checks and retry with that tip as OLD. Never overwrite a newer tip. Interface, reviewer and runner inspect and check the integrated branch in a detached worktree created with `git worktree add --detach PATH BRANCH`; never check out the mission branch itself. Interface runs the checks the project requires, spawning a reviewer or runner with `--mission ID` only when it does, then sets `ready-to-push`; workers fix and integrate findings through the same flow. Plan gaps become `needs-decision` requests to main. Record the resolved decision with `mission log ID TEXT --kind decision`; this clears `needs-decision` to `active`.
4. **Land and complete.** After user push approval, main uses `mission send ID --landing "approved landing instructions"` to grant landing turns together when several missions are landing or `ready-to-push`, on either `main` or `dev`. Each interface immediately rebases onto the target branch, lands with `git merge --ff-only` and pushes, without per-landing CI waits. On a rejected push, fetch, rebase and retry. A `dev` rebase onto `main` pushes with `--force-with-lease`; on lease failure, fetch and redo the rebase before retrying. Each interface runs `mission done ID "handoff/report path" --notify MAIN` and replies with the landed head. If the project watches CI, main spawns one fresh runner after the last landing reply to check the final heads, and a red result becomes a fix mission; otherwise nothing waits. Speed comes first, especially on `dev`. Main dismisses each interface subtree and designer only after its landing reply; a CI runner, if any, owns the remaining check. Keep agents while their changes are unclean or unlanded, their assigned checks are running, or push approval is pending.

New follow-up tasks and a series of finishing tasks also go through `mission send`. Landing turns (`--landing`, automatic for `ready-to-push`) always go to the current interface, even at the helper limit. For other tasks it counts helpers and, at the limit (default 5), immediately creates a sub-mission and fresh interface without waiting for the old one. Main uses the new ID printed by `mission send` for subsequent tasks; sending to the full root again opens another sub-mission. Below the limit, a closed interface is replaced in the same mission with recent log context. `mission show` displays `helpers N/LIMIT`.

Sub-missions have real `M<root>-<n>` IDs, such as `M21-1` and `M21-2`, with task-derived titles and goals beginning `Continues M21.`; the original stays M21, without `-0`. Roots with legacy children titled `M21-1: ...` continue numbering past those children. Sending to a full root creates the next child rather than forwarding to an existing child; no warn-only over-limit records are created. Each gets its own branch from the selected base (`--base BRANCH` or the project base branch, default `main`). When work depends on unlanded parent changes, pass `--from-parent` to record the parent's latest branch commit as the starting point, and land the parent first. Combined with `--base`, the parent remains the starting point and the explicit base is the landing target. Repeat `--base` on later sends that need the override. The old interface finishes, lands, marks its mission done and is dismissed through the existing flow. Landing follows the batch flow in step 4; later interfaces rebase before landing and resolve conflicts through that flow.

Sibling interfaces are not peers. When missions share a seam, main relays the handoff or links the interfaces with `tmux-connect`. Agents update mission state and send notes; main reads the board when the user asks. Only plan-ready, a decision request, completion, CI failure or push approval interrupts main. Batch user decisions across missions into one numbered list.

## Claiming mission tasks

For pooled work, claim one ready task with `tmux-agents mission task claim ID --next --from ME` or replace `--next` with a task ID. Automatic claims skip titles starting with `Gate:`. Claim a gate by task ID. Read the returned task document. Finish with `tmux-agents mission task done ID TID "summary" --from ME` or return unfinished work with `tmux-agents mission task release ID TID "reason" --from ME`. Interfaces use `tmux-agents mission task list ID --claimed` to check holders across rotations. See [mission tasks](../../docs/reference/missions/records.md#mission-tasks).

## Messages and checks

Only when you have asked the user a question or need their decision, run `tmux-agent-report --from <you> --needs-you "<question in a few words>"`; Claude's `AskUserQuestion` already sets it through hooks. Awaiting new work stays idle.

Follow the [message rules](../tmux-agents/SKILL.md#receiving-a-message): notes by default in both directions, replies for awaited results, requests for decisions (state the default and what is blocked). Main does not restate interface messages the user already sees.

Main sends new tasks and dispatches through `mission send`. Corrections and scope changes for in-flight work go directly to the live owner through `tmux-ask`; other agent requests also use `tmux-ask`. Notes are for FYI/progress requiring no action; they do not interrupt ongoing work.

Pass long briefs and reports directly: Claude uses quoted heredoc stdin; Codex one quoted multi-line argument. For `mission send ID [TEXT|-]`, omit TEXT or use `-` to read stdin; terminal stdin without text and empty bodies fail. Briefs keep their newlines and tabs; stored continuation goals flatten tab/LF/CR to spaces. Add `--summary` for large reports so the receiver gets a summary and retained `tmux-read` pointer. Copy the exact reply command from the generated request footer. Codex uses `tmux-ask --reply -- "answer"`; Claude uses `tmux-ask --reply NAME` with quoted heredoc stdin. Nameless replies are safe only with a single open request; otherwise name the requester. Forward the original pointer and message kind, not the body. Keep each tmux command standalone.

Codex checks `tmux-agents status --notes` at turn start. Main reads notes on request or at a natural pause. `waiting on` reflects working descendants; idle/done means the turn ended. Inspect the last report or `tmux-peek` before chasing a slow result. Direct user instructions win; tell the affected agents what changed.

## Ending the chain

`tmux-dismiss --from ME INTERFACE` closes one mission's interface subtree; dismiss its designer separately. End all missions to end the chain, respecting the completion guards above. Reopening and membership preservation follow the tmux-agents skill; old `secondary` names remain valid.

## Working across projects

Requests go interface to interface, or to the other project's current agent if it has no chain. Include goal, paths, constraints and deliverable; that project decides who implements and edits its own files. User decisions return through the requesting chain's main. Use `tmux-ask --any` only when the user asks.
