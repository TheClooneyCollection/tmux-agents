# Restore the live main sequence after power loss

The configured project list had fallen behind the user's open windows and main conversations, so restarting it restored an old workspace.

The user chose automatic persistence of window order, names, directories and each main's latest agent session ID. Session-group hooks observe window creation, rename, close and movement; existing launcher and session-ID report hooks observe clear, resume and relaunch. Writes are serialized and atomic. Invalid input must leave the last configuration untouched. No manual save command is needed.

Main rows use `DIR name=NAME role=main resume=ID`. Legacy `resume=` rows, bare `command=claude` / `command=codex` rows and native Claude/Codex resume commands become main rows. Bare commands start fresh with the configured main agent; subsequent session-ID reports save their new conversation. Other commands and shell rows retain their meaning. Launch through `tmux-agents start main`, passing the saved resume ID using the selected agent's CLI syntax. A missing ID starts fresh.

Every main window, including HOME, has the main on the left, its project board above a plain default shell on the right. Start the loopback web board once per sequence, with a configurable port; reuse an existing board listener. A user-configured startup command runs once per sequence for personal integrations. Personal commands such as network publishing do not belong in the implementation.

Rejected: stale hand-maintained resume commands, manual saving, special cases for the author's home window, and hardcoded personal startup commands.

The user accepted the tmux swap notification gap: `swap-window` can change order without emitting a window/session notification. Every installed hook compares a full snapshot and only writes changed content, including `session-window-changed` and `client-session-changed`. Switching windows after a swap therefore saves it. A swap followed by power loss before a subsequent hook event is not saved. No watcher process or extra grouped session is added. Pane-focus and chip-refresh integration are omitted to keep frequent UI refreshes free of snapshot subprocesses.

A configured row that has never had a window in the current base session must survive takeover and subsequent hook saves. Keep session-local history of observed directory/name pairs and their window IDs so a previously opened, now closed window is removed while an unopened row remains pending. `--add-missing` opens these pending rows before its final snapshot. This protection also preserves old unmatched rows, which cannot safely be distinguished from intentional future projects. Installation itself does not start persistence; running main-sequence enables hooks and takes the first snapshot.
