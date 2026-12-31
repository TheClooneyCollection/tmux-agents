# Document reader and server constraints

## Document reader

Registered docs open as readable HTML at `/doc`, using the same theme and a back
link to the dossier. Supported Markdown includes headings, paragraphs, nested
lists, fenced/inline code, emphasis, blockquotes and tables. The reader escapes
raw HTML and displays image descriptions without fetching images. Inline and
reference links allow HTTP(S), anchors and relative `.md` paths registered for the
same mission. Other links display their labels as text.
File access is restricted to registered `.md` files resolved inside
the project repository or mission worktree, capped at 512 KiB. Registered,
unexpired retained reports use the same unique nonsymlink message lookup as
`tmux-read`; missing, ambiguous, expired, oversize or unsafe requests return 404.
This does not expose a general file browser. Stop the foreground server with Ctrl-C.

## Server constraints

The server accepts
Host headers for `127.0.0.1:PORT`, `localhost:PORT` and `*.ts.net` only, rejecting
other hosts with HTTP 403. The server checks every request, including requests
on an existing HTTP/1.1 connection. A loopback listener forwards traffic to
`tiny_http` through a Unix socket in an owner-only temporary directory under
`/tmp`. Tailscale Serve preserves the incoming Host for HTTP
backends. Idle connections time out after ten seconds and do not block other clients.
Combine `--watch --serve [PORT]` in either order to run both boards. Watch starts
only after the server is listening; startup errors exit before opening watch.
The wrapping footer shows the listening address, including the chosen port
when using `0`. Quitting with `q`, Ctrl-C, TERM or HUP, or a watch error, stops
and reaps the server. With watch, `--current-all`, `--running`, `--projects` and `--all` set only
the terminal's initial view; the web page keeps its own view switcher.
Without watch, these view flags cannot combine with `--serve`. `--json` and
`--log` cannot combine with `--serve` in either mode.
