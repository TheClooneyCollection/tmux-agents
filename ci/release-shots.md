# Release screenshots

Use screenshots only when the [release-note policy](../docs/agents/releasing.md) calls for them. When included, lead with the full-window shot, then the board and web close-ups. All captures come from `ci/release-demo.py` on a private tmux socket with stub agents. It needs tmux, fish and Chrome (`CHROME_BIN` overrides the macOS default). Keep outputs under TMPDIR.

1. `python3 ci/release-demo.py --window /tmp/release-review` writes `window.png`: a macOS-framed tmux window with the main agent's chat on the left, a live `board --watch` top right and a fish prompt bottom right, plus real pane headers and the chip line. A second private tmux server attaches to the demo server, so tmux draws the whole window. The chat replays the committed `ci/fixtures/demo-chat.ansi`.
2. `python3 ci/release-demo.py /tmp/release-review` writes the close-ups: `focused-board.png` from a live `--watch --serve` pane, and the web close-ups: `web-list.png` (`web-board.png` is its compatibility copy), `web-picker.png` (the project popover open), `web-lanes.png`, `web-dossier.png`, `web-dossier-worker.png` and `web-legend.png`. The dossier captures verify that all six demo teammates are visible and that selecting Worker A isolates its two timeline entries. `CLICOLOR_FORCE` and `FORCE_COLOR` do not colour redirected board output; only the live pane capture works.
3. Extend `Demo.build_scene` for the release's visible changes, in v2.1.0's style: full colour, realistic relative times, a needs-you agent, mission history and nested agents. The scene includes a six-person M3 team with handoffs, a second mission with two workers, and missions in three projects: demo-studio, demo-trails and demo-workshop. The picker capture checks that all three projects are offered. Keep `Demo.window_scene` in step with what the chat says (the idle M2 designer, M4, worker-m4 and its progress note).
4. Open every PNG. Show the window shot about 900px wide and each close-up at most about 400px tall.
5. Upload the PNGs with `gh release upload vX.Y.Z`, then link their asset URLs in the notes, window shot first, each with a one-line caption.

If the chat in `window.png` no longer looks like current Claude Code, re-record it: [release-recording.md](release-recording.md).

`RELEASE_DEMO_TEST=1 bash tests/release-shots.sh </dev/null` checks the board, web and window shots end to end, including colour, scene content and cleanup. Without the variable, the suite checks colour rejection, PNG sizing, scrubbing and the fixture's privacy, without starting tmux.

## README virtual set

Run `python3 ci/release-demo.py --readme-set` for a terminal photo taken by the
user. This needs only tmux, with no Chrome or real agent calls. It prints an
`env -u TMUX tmux -L ... attach -t work` command for a plain terminal tab and
returns while the private server and its temporary state remain running.
The printed cleanup commands stop only that server and remove its state;
detaching with `prefix + d` keeps the set available for another photo.

The left pane replays the hand-written English `ci/fixtures/readme-chat.ansi` through `ci/readme-chat.py`, which wraps unbroken transcript paragraphs to the live pane width with two-cell side gutters, full-width user-message highlights, ANSI colours, hanging indents and wide-character cell widths, redraws full-width input rules on resize and updates the status clock each minute. Its footer shows illustrative context, unread and usage counts.
The top right is a live `board --watch` with four matching missions, Claude
interfaces and Codex workers, saved model arguments, progress and a pending
screenshot decision. The bottom right runs `$SHELL` (fish for the author) with a neutral prompt. Window
names are home, blog, tmux-agents, api-server and dotfiles. All agent processes
are marker-checked stubs. The user's terminal supplies its own font and colours. This keep-running mode
loads `~/.tmux.conf` on the private server, preserving mouse resizing, theme,
status and chips. The default split is 52% chat, with 75% of the right column
for the board. Fish loads the user's config and prompt, replacing only the
username and hostname with demo values and the displayed directory with `~/Source/Projects/tmux-agents`. The main border connects `tmux-agents-main` to its named mission interfaces.
`README_SET_CONFIG` and `README_SET_SHELL` override the config file and shell
executable for hermetic tests; automated release captures still use their
existing isolated configuration and stub agents.
Live chips/status use the installed tmux-agents copy (`TMUX_AGENTS_BIN` / `~/.local/share/tmux-agents`), while the board pane uses this checkout; install the dev head first for a faithful photo.
The existing release scene and `demo-chat.ansi` are unchanged.

`README_SET_TEST=1 bash tests/release-shots.sh </dev/null` checks the new scene's
privacy, model and mission content, three-pane layout, neutral window names and
retained attach mode on private sockets. `RELEASE_DEMO_TEST=1` includes these
checks alongside the existing release captures. The default suite checks both
fixtures without starting tmux. Inspect the actual terminal photo before
publishing it; do not use the private reference screenshot as a public asset.
