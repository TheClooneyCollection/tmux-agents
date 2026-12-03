# Work with sub agents

Helpers handle a bounded task while you stay with the main agent. Open their panes whenever you need to inspect progress or answer a question.

## Start a helper

Ask your main to choose the configured role and an existing mission:

```sh
tmux-spawn --role reviewer --mission M5 'Review src/auth.ts'
```

Use the full name printed by spawn. Helpers normally open in hidden windows; ask for `--split` when you want one beside a visible pane. Claude/Codex helpers default to auto permissions, but can still need your approval.

## Watch and navigate

| Key | Action |
| --- | --- |
| `prefix + a` | Agent list with live preview |
| `prefix + A` | Connect panes |
| `prefix + C-s` | Pick or type a command |
| `prefix + S` | Open a shell popup |
| `prefix + d` | Leave the popup, keeping its pane running; close the list when in it |

In the list: `enter` opens an agent, `ctrl-o` jumps to it, and `ctrl-x` dismisses it.

`prefix + a` opens the list with activity, parent, project and live preview. It starts with this window and its descendants, including hidden helpers. Attention from other windows appears first, longest wait first. The status chip shows global counts and highlights attention.

| Key | Action |
| --- | --- |
| `enter` | Open a hidden agent in a popup; jump to a visible pane. |
| `ctrl-o` | Jump full screen; `prefix + L` returns. |
| `prefix + d` | Leave an agent popup for the list, or close the list. |
| `ctrl-x` | Dismiss the selected agent and descendants. |
| `ctrl-d` | Confirm cleanup of done/exited subtrees, excluding members and unfinished work. |
| `ctrl-a` | Toggle helpers / every named pane; remembered. |
| `ctrl-t` | Toggle this window / all windows. |
| `ctrl-r` | Refresh. |
| Mouse wheel, `shift-up/down`, `alt-up/down` | Scroll the preview, pausing follow and refresh; Alt moves half pages. |
| `ctrl-f` | Resume following new output; selecting another agent also resumes. |
| `page-up/down` | Page the agent list. |

Names shorten under project headings. Search parts, such as `claude tmux interface`, rather than a full hyphenated name. A hidden agent's bell displays an alert; it alone proves neither completion nor a blocker.

A full-screen jump destroys an unattached grouped session (for example, `main-1`) when it has `destroy-unattached` enabled. In that case, `prefix + L` has no last session to return to; use `prefix + s` to choose a session or `prefix + a` to choose an agent.

## States and worked time

| State | Meaning and next action |
| --- | --- |
| `⠹ working` | A turn is running. |
| `○ idle` | No task yet, or a top-level turn ended; ready for the next prompt. |
| `✓ done` | A sub agent ended its turn. Its task or background command may still be unfinished. |
| `⚠ permission` | Waiting for approval; open its pane. Auto mode is configurable, not a guarantee against prompts. |
| `◆ needs you` | Explicit user attention or a Claude question/input dialog; inspect its question. An unanswered request alone does not set this state. |
| `✉ message waiting` | Delivery has waited past the attention threshold; finish typing/scrolling, do not resend. |
| `✗ exited` | Process exited; its pane/history remains until closed. |
| `- untracked` | No turn tracking or worked time; messaging still works. |

A display such as `4m · worked 1h5m` separates time in the current state from active work across turns. Waiting for input does not count as working time. A done turn can still have unfinished background work: inspect its report before closing it.

## Close and reopen

Parents close finished helpers with `tmux-dismiss --from ME PEER`; this also closes descendants. Closed conversations remain in the list for seven days by default. Enter reopens one, while `ctrl-x` forgets its record.

Use `tmux-spawn --list-closed` to find its stable ID, then `tmux-spawn --resume-id ID` to reopen it. Add `--here` from an interactive shell to reuse that pane. Top-level conversations resume with `tmux-agents start` instead.

## Members and ownership

A `--member` helper stays attached to its owner for ongoing work and is excluded from ordinary done cleanup. A chain's interface is a member; its task workers are ordinary helpers. Close members explicitly when their work is complete.

## Renaming agents

Run `tmux-rename --from ME PEER main` to rename yourself or a descendant, adding `--exact` for a verbatim label. Use the printed full name afterward; saved history and queued messages follow the same identity.

Details: [spawn and lifecycle](../reference/commands/sub-agents.md#sub-agents), [naming](../reference/commands/sub-agents.md#renaming-agents), [state accounting](../design/state-and-protocol.md#working-time-accounting).
