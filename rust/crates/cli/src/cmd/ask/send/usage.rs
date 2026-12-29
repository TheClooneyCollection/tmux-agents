//! `usage` from `bin/tmux-ask`, byte for byte.

pub(super) const USAGE: &str = r#"usage: tmux-ask [--from ME] [--any] [name] [--reply | --notice | --note] [--summary TEXT] [message...]

Sends message (arguments, stdin, or --message-file) to the connected pane name
and submits it. Requests tell the receiver how to reply. Replies are
marked as needing no response, which stops endless back-and-forth.

  tmux-ask codex "review the diff in src/auth"
  tmux-ask --reply -- "Review complete."
  tmux-ask --summary "Review complete; details attached." codex "Full report..."

--pending: list queued and undelivered messages, including legacy files
--retry [--to NAME]: retry undelivered messages by receiver name

--reply: reply to the latest delivered requester when no name is supplied;
         use --reply -- "body" for nameless positional text, or stdin
--summary TEXT: retain the positional or stdin body for 7 days, delivering
                TEXT plus a tmux-read pointer; conflicts with --message-file
--request-id ID: deprecated; accepted and ignored
--message-file PATH: use a readable regular text file (max 1 MiB; no symlinks)
              alone: paste the full file as the message, without archiving it
              with positional message text: that text is the summary; retain
              the file for 7 days and append a tmux-read pointer to the summary
              --summary TEXT also accepts a file body (no positional text)
              stdin is ignored in both modes; put options before the summary
--from ME: your own name (needed where $TMUX_PANE is wrong, e.g. Codex)
--note:    store a quiet note without pasting or starting a turn
--mission ID: override sender @mission; label and log requests/replies/notices;
              with a retained summary, link the report to the mission
--notice:  a message that needs no answer (tmux-connect sends one when
           it connects agents in different windows)
--any:     send to a named pane you aren't connected to (the reply
           instructions include --any too)

Positional text rejects non-empty stdin without waiting for idle pipes.
Stdin-only input must close within two seconds; queue lock waits time out
after five seconds. Input is read before taking any queue lock.

Messages are never truncated or split. Choose --summary TEXT
when the full text would flood the receiver. Otherwise send it in full.
Replies change message formatting; turn hooks determine completion.
If the user is typing or scrolling in the receiver's pane, the message
is queued and sent once they stop typing or leave copy mode. A pane
left in copy mode with no keys for TMUX_ASK_COPY_IDLE_SECS is taken out
of it, so the message goes through.

Settings (environment overrides option):
  idle seconds: option @tmux_agents_ask_idle_secs, env TMUX_ASK_IDLE_SECS (8)
  escalation seconds: option @tmux_agents_ask_queue_secs, env TMUX_ASK_QUEUE_SECS (1800)
  copy-mode idle seconds: option @tmux_agents_ask_copy_idle_secs,
    env TMUX_ASK_COPY_IDLE_SECS (300; 0 = never leave automatically)
  paste-to-Enter seconds: option @tmux_agents_ask_enter_delay, env TMUX_ASK_ENTER_DELAY (0.5)
"#;
