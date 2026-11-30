# Refuse conflicting spawn briefs

A positional one-line task caused `tmux-spawn` to silently discard a full brief supplied on stdin. Helpers started without the intended goal.

The user chose to reject positional task text combined with non-empty non-terminal stdin, including an explicitly empty positional argument. Use one brief source: positional text, stdin, or `--message-file`. Do not concatenate briefs or silently prefer positional text.

The check only examines immediately available input and never waits for a pipe writer. Empty pipes and `/dev/null` remain valid with positional text. An open idle pipe is ignored; later input is not awaited. Stdin-only tasks retain their existing read-to-EOF behavior. `--message-file` retains its existing positional conflict and ignores stdin.
