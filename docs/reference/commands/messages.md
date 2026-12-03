# Message delivery

## How messages flow

Claude's `UserPromptSubmit` hook supplies an unread-note summary at turn start, with sender counts, the latest first line and the command to read them; it is silent with no unread notes. Codex has no prompt hook, so its skill requires `tmux-agents status --notes` once at the start of each turn. A hook summary leaves notes unread; a successfully delivered digest advances the cursor to its last included note.

Agent coordination, digest handling and reply rules live in the [tmux-agents skill](../../../skills/tmux-agents/SKILL.md#receiving-a-message).

Notes follow stable agent IDs across closure and reopening for seven days; empty notes are rejected. `--note` excludes `--reply` and `--notice`, and accepts `--any`, summary and file input. Adding `--mission ID` to `tmux-ask --note` appends progress to the local mission log. For requests, replies and notices, `--mission ID` adds `[ID title]` unless the body already starts with that mission label, and appends a `progress` entry. Positional, stdin and file bodies follow the same rule. Unknown mission IDs fail before sending. Retained summaries keep the report behaviour described below. Mission logging is local only.

Read `tmux-notes` to see unread notes grouped by sender, ordered by time within each group, with `HH:MM` and message IDs. Each receiver has one read cursor over increasing note IDs. Reading advances it to the last printed note; `--keep-unread` preserves them. `--all` includes read notes, `--since 10m` or `--since 2h` limits the time range, and `--count` prints only the unread count without consuming notes. Summary attachments still use `tmux-read <id>` for their full text.

For a Claude statusline, bare `tmux-notes --count` reads the current `$TMUX_PANE` with one tmux lookup and no Perl or JSON scan. Missing pane identity or note storage prints `0`. For example, this fragment appends the unread count to an existing statusline script; it does not change Claude configuration:

```sh
unread="$(tmux-notes --count)"
printf '%s unread' "$unread"
```

See [standard input](#standard-input) for body validation and lock timeouts.

`--summary TEXT` retains the full stdin or positional body for seven days and delivers the summary plus `Read the full message here: tmux-read <id>`. It works for requests, replies, notices and quiet notes. Without it, the message is sent in full. Existing `--message-file PATH` input remains compatible; routine messages need no temporary file.

Typing or scrolling delays delivery. `queued` means sent: do not resend. Leaving copy mode or becoming idle allows delivery in order; [configuration](../configuration/README.md) controls idle, copy-mode and attention thresholds. Long waits show `✉`. If the receiver disappears, the message stays saved and the sender is notified; reopening a resumable receiver retries its messages.

Use `tmux-ask --pending` to inspect saved messages and `tmux-ask --retry --to PEER` to retry a live receiver, or omit `--to` for all available receivers. Unavailable destinations stay saved.

Message markers separate agent text from any user draft submitted with it. Agents treat text outside the markers as yours. Keep messages short when possible. When content would flood the receiver's chat, pass the full body with `--summary` as above. Ordinary messages, including file-only sends, are never truncated, split or archived. Retained messages last 7 days even after delivery; requests reuse their request ID, while replies and notices get independent message IDs. Any agent or user in a plain shell can read an ID across socket directories without contacting tmux. Missing or expired IDs produce an error. Read the full text when the summary is not enough. Separate document files are for content that must outlive 7 days or be edited. When relaying a message needing little or no change, add only your own short note and the original pointer line.

## Compatibility flags

Compatibility accepts old `--request-id` arguments but ignores their values with a note. Old report `--waiting` and `--local` forms become plain progress; `--local-done` is a successful no-op. Existing archived `r…` IDs remain readable until expiry. This deprecation window lasts at least through the following release; removing the flags needs a separate decision.

## Standard input

`tmux-agents mission send` reads stdin when TEXT is omitted or `-`, with a two-second deadline. Use a quoted heredoc for Claude or one quoted multi-line TEXT argument for Codex; see [mission send](../missions/dispatch.md#mission-send) for body preservation and validation.

For `tmux-ask` and `tmux-spawn`, positional text conflicts with immediately available non-empty stdin. Empty stdin and open idle pipes are accepted without waiting. Stdin-only input must reach EOF within two seconds, including when a producer sends data but leaves its pipe open. A timeout rejects the whole body. `--message-file` still ignores stdin. Inputs are read and validated before identity or queue locks; lock acquisition fails after five seconds with the lock path. A single `tmux-ask` argument that is not a known recipient fails with `missing recipient`; supply the recipient before the body, or use `--reply -- "body"`.

Hook reports read protocol payloads, including Claude JSON. Connection pickers read interactive selection; dismissal confirmations use `/dev/tty`. Agent lists use generated rows for fzf and terminal keypresses. Shell popup metadata uses an internal here-string; shell history reads files and subprocess output, while history confirmation and shell-run keypresses use the terminal. These inputs are not agent message files.

## Message kinds and replies

A request saying “no reply needed” still starts work and leaves the sender awaiting a reply. Replies carry no request-ID matching. Nameless replies choose the latest requester; name the peer when several requests are open. Only explicit `tmux-read` pointers identify retained content; a delivered header token alone does not.

A decision request includes the proposed default and what is blocked. Top-level agents needing the user appear in the default list and chip. The question remains as activity through turn end; ordinary progress or a non-notice turn start clears it, while notice-only turns preserve it.
