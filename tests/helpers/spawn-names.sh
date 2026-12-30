# Shared fixture sourced by the naming suites; caller supplies here and reads fail.
# shellcheck disable=SC2154,SC2034
B="$here/bin"
sock="tmux-agents-spawn-names-$$"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-agents-spawn-names.XXXXXX")"
. "$here/tests/helpers/cleanup.sh"
# Invoked by the EXIT trap.
# shellcheck disable=SC2329
cleanup() { cleanup_test_server || return; rm -rf "$tmp"; }
trap cleanup EXIT
mkdir -p "$tmp/bin" "$tmp/project"
for a in claude codex; do
  # Expanded by the child shell, Perl, or generated script, not this shell.
  # shellcheck disable=SC2016
  printf '#!/bin/sh\nprintf "STUB READY %s FORMAT=%%s HOME=%%s HOMES=%%s\\n" "${TMUX_AGENTS_NAME_FORMAT-unset}" "${CODEX_HOME-unset}" "${TMUX_AGENTS_CODEX_HOMES-unset}"\nexec cat\n' "$a" >"$tmp/bin/$a"
  chmod +x "$tmp/bin/$a"
done
unset TMUX TMUX_PANE CLAUDECODE CODEX_HOME TMUX_AGENTS_KIND TMUX_AGENTS_PINNED TMUX_AGENTS_DEPTH TMUX_AGENTS_NAME_FORMAT
export XDG_STATE_HOME="$tmp/state" TMUX_SPAWN_BIN="$tmp/bin" TMUX_ASK_ENTER_DELAY=0
export TMUX_AGENTS_CODEX_HOMES="extra=$tmp/codex-home"
tmux -L "$sock" -f /dev/null new-session -d -s work -x 180 -y 50 -c "$tmp/project" cat
tmux -L "$sock" has-session 2>/dev/null || { echo 'ABORT: test server not up'; exit 1; }
S="$(tmux -L "$sock" display-message -p '#{socket_path}')"
case "$S" in ''|*/default) echo "ABORT: unsafe socket '$S'"; exit 1 ;; esac
export TMUX="$S,1,0" TMUX_PANE=%0
# No personal shell startup files may run in spawned test panes.
tmux set -g default-shell /bin/sh
tmux set -p -t %0 @agent main
. "$here/tests/helpers/fixtures.sh"
ensure_agent_ids "$tmp/empty-queue"
fail=0 count=0
check() { local label="$1"; shift; count=$((count + 1)); if "$@"; then echo "ok    $label"; else echo "FAIL  $label"; fail=1; fi; }
pane_of() { tmux list-panes -a -F '#{pane_id} #{@agent}' | awk -v n="$1" '$2 == n {print $1}'; }
spawn() { "$B/tmux-spawn" "$@" --from "${caller:-main}" </dev/null; }
# Invoked indirectly by test helpers or by commands under test.
# shellcheck disable=SC2329
reject() { if spawn "$@" >"$tmp/error" 2>&1; then return 1; else return 0; fi; }
# Invoked indirectly by test helpers or by commands under test.
# shellcheck disable=SC2329
ready() {
  local p="$1" kind="$2" i
  [ -n "$p" ] || return 1
  for ((i=0; i<100; i++)); do
    tmux capture-pane -p -J -t "$p" -S -100 >"$tmp/screen"
    if grep -q "STUB READY $kind " "$tmp/screen"; then return 0; fi
    sleep 0.05
  done
  return 1
}
expect_spawn() {
  local expected="$1" kind="$2"; shift 2
  spawn "$@" >"$tmp/spawn"
  check "prints $expected" grep -Fq " as $expected," "$tmp/spawn"
  spawned="$(pane_of "$expected")"
  check "$expected has the $kind stub" ready "$spawned" "$kind"
}
