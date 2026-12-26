# Connect and message

Connect agents when you want them to exchange work. Use quiet notes for progress you want to read later.

## Connecting agents

Press `prefix + A` to choose panes, or tell your agent “connect codex and ask it to review this diff”. In the picker, `ctrl-a` includes other windows.

```sh
tmux-connect --from ME codex
tmux-peers --from ME
tmux-ask --from ME PEER 'Review the current diff'
tmux-ask --from ME --reply PEER 'Review complete'
tmux-ask --from ME --notice PEER 'CI failed; details follow'
tmux-ask --from ME --note PEER 'Parser checks passed'
tmux-notes --from ME
```

Replace `ME` and `PEER` with full agent names. Managed Claude and pinned Codex can omit `--from` when the agent ID matches their pane. If you typed `claude` directly or use unpinned Codex, pass `--from ME`. Agents started before the ID check need an explicit name until restarted. For an unnamed Claude pane, restart with `tmux-agents start claude` before connecting. Connections link pairs: connecting A to B and B to C does not connect A to C.

## How messages flow

- Requests assign work; replies return the awaited result. Follow the reply command attached to the request.
- Notices deliver information immediately. Notes store progress without interrupting a turn.
- `tmux-notes --all` includes read notes; `--since 2h` limits the period and `--keep-unread` preserves unread entries.
- Typing or scrolling can defer delivery. `queued` means the message is saved: avoid sending it twice.
- Inspect `tmux-ask --pending`; use `tmux-ask --retry --to PEER` when the receiver is available again.

## Long messages

Add `--summary` when you want the receiver to see a short summary and a `tmux-read` pointer to the full body. Retained bodies last seven days. From a shell, send a quoted heredoc:

```sh
tmux-ask --from ME --reply PEER --summary 'Review complete; details retained.' <<'MSG'
Full report, paths and validation results.
Shell syntax such as $HOME stays literal.
MSG
```

Codex agents use one quoted multi-line positional argument; see the [agent messaging instructions](../../skills/tmux-agents/SKILL.md#long-messages).

Details: [delivery and notes](../reference/commands/messages.md#how-messages-flow), [input rules](../reference/commands/messages.md#standard-input), [digest interval](../reference/configuration/interaction.md#note-digests).
