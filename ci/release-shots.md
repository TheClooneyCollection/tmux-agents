# Release screenshots

Use screenshots only when the [release-note policy](../AGENTS.md#commits-and-releases) calls for them. When included, lead with the full-window shot, then the board and web close-ups. All captures come from `ci/release-demo.py` on a private tmux socket with stub agents. It needs tmux, fish and Chrome (`CHROME_BIN` overrides the macOS default). Keep outputs under TMPDIR.

1. `python3 ci/release-demo.py --window /tmp/release-review` writes `window.png`: a macOS-framed tmux window with the main agent's chat on the left, a live `board --watch` top right and a fish prompt bottom right, plus real pane headers and the chip line. A second private tmux server attaches to the demo server, so tmux draws the whole window. The chat replays the committed `ci/fixtures/demo-chat.ansi`.
2. `python3 ci/release-demo.py /tmp/release-review` writes the close-ups: `focused-board.png` from a live `--watch --serve` pane, and the web close-ups: `web-list.png` (`web-board.png` is its compatibility copy), `web-picker.png` (the project popover open), `web-lanes.png`, `web-dossier.png`, `web-dossier-worker.png` and `web-legend.png`. The dossier captures verify that all six demo teammates are visible and that selecting Worker A isolates its two timeline entries. `CLICOLOR_FORCE` and `FORCE_COLOR` do not colour redirected board output; only the live pane capture works.
3. Extend `Demo.build_scene` for the release's visible changes, in v2.1.0's style: full colour, realistic relative times, a needs-you agent, mission history and nested agents. The scene includes a six-person M3 team with handoffs, a second mission with two workers, and missions in three projects: demo-studio, demo-trails and demo-workshop. The picker capture checks that all three projects are offered. Keep `Demo.window_scene` in step with what the chat says (the idle M2 designer, M4, worker-m4 and its progress note).
4. Open every PNG. Show the window shot about 900px wide and each close-up at most about 400px tall.
5. Upload the PNGs with `gh release upload vX.Y.Z`, then link their asset URLs in the notes, window shot first, each with a one-line caption.

If the chat in `window.png` no longer looks like current Claude Code, re-record it: [release-recording.md](release-recording.md).

`RELEASE_DEMO_TEST=1 bash tests/release-shots.sh </dev/null` checks the board, web and window shots end to end, including colour, scene content and cleanup. Without the variable, the suite checks colour rejection, PNG sizing, scrubbing and the fixture's privacy, without starting tmux.
