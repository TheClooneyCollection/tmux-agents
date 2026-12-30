#!/usr/bin/env bash
# Exercise switching without a Rust build or a running tmux server.
set -euo pipefail
here="$(cd "${BASH_SOURCE[0]%/*}/.." && pwd)"
. "$here/tests/helpers/environment.sh"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
export HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/config"
export TMUX_AGENTS_RS="$tmp/stub binary"
unset TMUX_AGENTS_RUST TMUX_AGENTS_RUST_STRICT
cat >"$TMUX_AGENTS_RS" <<'STUB'
#!/bin/bash
[ -z "${TMUX_AGENTS_RUST_SKIP+x}" ] || exit 9
printf '<%s>' "$@"
STUB
chmod +x "$TMUX_AGENTS_RS"
cli="$here/bin/tmux-agents"
notes="$here/bin/tmux-notes"
expect() {
  local want=$1 actual
  shift
  actual="$("$@")"
  [ "$actual" = "$want" ] || { printf 'wanted %s, got %s\n' "$want" "$actual" >&2; exit 1; }
}
expect '<agents><list>' "$cli" list
expect '<notes><--count>' "$notes" --count
expect $'configured: all\nselected: all\nported:\n<--ported>' "$cli" rust status
TMUX_AGENTS_RUST=none expect 0 "$notes" --count
"$cli" rust disable notes >/dev/null
expect '<read><arg>' "$here/bin/tmux-read" arg
expect 0 "$notes" --count
"$cli" rust none >/dev/null
"$cli" rust enable notes read notes | grep 'configured: notes read' >/dev/null
expect '<notes><a b><>' "$notes" 'a b' ''
TMUX_AGENTS_RUST=none expect 0 "$notes" --count
TMUX_AGENTS_RUST="read" expect 0 "$notes" --count
TMUX_AGENTS_RUST=all expect '<agents><list>' "$cli" list
TMUX_AGENTS_RUST=all TMUX_AGENTS_RUST_SKIP=1 expect '<status><arg>' "$cli" status arg
TMUX_AGENTS_RUST=core expect '<core><names>' "$cli" list
TMUX_AGENTS_RUST=mission expect '<mission><run><show><M1>' "$cli" mission show M1
"$cli" rust all >/dev/null
expect '<notes><--count>' "$notes" --count
"$cli" rust disable notes >/dev/null
expect 0 "$notes" --count
expect '<read><arg>' "$here/bin/tmux-read" arg
"$cli" rust none >/dev/null
expect 0 "$notes" --count
"$cli" rust status | grep '<--ported>' >/dev/null
printf 'notes\nread\n' >"$XDG_CONFIG_HOME/tmux-agents/rust"
expect '<notes><--count>' "$notes" --count
TMUX_AGENTS_RUST_SKIP=1 expect '0' "$notes" --count
export TMUX_AGENTS_RS="$tmp/missing"
expect 0 "$notes" --count 2>"$tmp/error"
[ ! -s "$tmp/error" ]
if TMUX_AGENTS_RUST_STRICT=1 "$notes" --count 2>"$tmp/error"; then exit 1; fi
grep -q missing "$tmp/error"
(
  export TMUX_AGENTS_IMPL=rust TMUX_AGENTS_RUST_TRACE="$tmp/trace"
  . "$here/tests/helpers/environment.sh"
  [ "$TMUX_AGENTS_RUST" = all ]
  [ "$TMUX_AGENTS_RUST_STRICT" = 1 ]
  [ "$TMUX_AGENTS_RS" = "$here/rust/target/release/tmux-agents-rs" ]
  [ "$TMUX_AGENTS_RUST_TRACE" = "$tmp/trace" ]
)
echo 'PASS: Rust selection, command and module arguments, fallback and strict mode'
