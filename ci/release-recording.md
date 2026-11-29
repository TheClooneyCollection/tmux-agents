# Re-record the demo chat

`ci/fixtures/demo-chat.ansi` is a scrubbed capture of one real Claude Code session. Re-record it only when Claude Code's UI changes noticeably, in at most three takes. `--record` is the only recipe mode that starts a real agent.

1. Start `python3 ci/release-demo.py --record /tmp/release-record` in the background. It builds the same window as `--window`, with one real `claude` in a throwaway demo-studio repo, then prints the private socket and the capture trigger.
2. Drive the left pane with `tmux -L SOCKET send-keys -t work:demo-studio.0`. Send text with `-l`, then `Enter` separately, and wait for each `· done` line before the next turn. Accept the folder trust prompt (Down, Enter). Then send `Add a dark mode toggle to the settings page. Open a mission for it and hand it to a worker.` and wait for the worker's progress notice: the recorder sends it about 20 seconds after the worker appears. Next send `What's waiting on me?`. Finally type `Go with the shorter copy` without Enter.
3. `touch /tmp/release-record/capture-now`. The recorder captures the visible chat pane, replaces scratch paths, user and host names, and refuses to write the fixture if private text remains; the raw capture then stays in the output directory. It then kills the server, which ends claude.
4. Read the fixture as plain text, match `Demo.window_scene` to it (the mission title, for example), then render `--window` and look at the result.

## Pitfalls from the first recording

- Start the turns soon after launch: the recorder waits at most an hour for the worker, and the scene's times are backdated from launch.
- The third reply must name reviewer-m3 as needing you. If it says nothing is waiting, the stub lost `@explicit_needs_you` and the state migration demoted it; fix that and retake.
- User and host names are replaced as whole words; the host `pro` once turned "progress" into "studiogress". Scan the fixture for damage like this.
- A global `window-size manual` crashes tmux 3.5a on `new-window`, so the recipe sets it per window.
- Each take leaves a session record under `~/.claude/projects`.
