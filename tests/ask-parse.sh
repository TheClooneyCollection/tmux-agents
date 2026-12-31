#!/usr/bin/env bash
# Exercise the parser module directly even when Rust handles the whole ask command.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
agents_module() { "$TMUX_AGENTS_RS" __unit "$@"; }
tmp="$(mktemp -d "${TMPDIR:-/tmp}/ask-parse.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT
export TMUX_ASK_MCP_ID=m0123456789ab

agents_module fixture ask-parse --from sender receiver 'a request' >"$tmp/actual"
printf '%s\0' send receiver sender '' request request 0 0 0 '' '' 1 'a request' "$TMUX_ASK_MCP_ID" '' >"$tmp/expected"
cmp "$tmp/expected" "$tmp/actual"

agents_module fixture ask-parse --reply --summary 'done' -- --literal text >"$tmp/actual"
printf '%s\0' send '' '' '' reply report 1 0 0 '' 'done' 1 '--literal text' "$TMUX_ASK_MCP_ID" \
  $'\nRead the full message here: tmux-read '"$TMUX_ASK_MCP_ID" >"$tmp/expected"
cmp "$tmp/expected" "$tmp/actual"

if agents_module fixture ask-parse --note --reply >"$tmp/actual" 2>"$tmp/error"; then
  echo 'FAIL: accepted a quiet reply' >&2
  exit 1
else
  [ "$?" -eq 1 ]
fi
[ ! -s "$tmp/actual" ]
printf '%s\n' 'tmux-ask: --note conflicts with --reply and --notice' >"$tmp/expected"
cmp "$tmp/expected" "$tmp/error"
echo 'PASS: ask parser request and reply fields and conflicting flags'
