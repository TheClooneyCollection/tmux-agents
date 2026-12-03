# Multi-line mission dispatch text

`mission send` dispatches briefs like `tmux-ask`; applying record-field validation to the brief rejected multi-line plans.

Accept one quoted multi-line TEXT argument unchanged. When TEXT is omitted or `-`, read stdin with the shared bounded message reader. Empty bodies and missing text on terminal stdin fail. Live delivery and spawned-interface briefs retain the full text.

Flatten tab, LF and CR to spaces only in the stored continuation goal. Keep mission fields and TSV log entries single-line, and retain validation for `add`, `set`, `done` and `log`. Rejecting multi-line briefs or flattening delivered text would lose the intended message structure.
