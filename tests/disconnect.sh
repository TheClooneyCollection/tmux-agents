#!/usr/bin/env bash
# tmux-disconnect: usage, named and all-peer unlinks, labels, errors.
# All panes are stubs on an isolated server; run with </dev/null.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
B="$here/bin"
sock="tmux-agents-disconnect-test-$$"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-disconnect-test.XXXXXX")"
export XDG_STATE_HOME="$tmp/state" TMUX_ASK_ENTER_DELAY=0
. "$here/tests/helpers/cleanup.sh"
# Invoked by the EXIT trap.
# shellcheck disable=SC2329
cleanup() { cleanup_test_server || return; rm -rf "$tmp"; }
trap cleanup EXIT
mkdir -p "$tmp/stubs"
for kind in claude codex; do
  printf '#!/bin/sh\nprintf "STUB-%s\\n"\nexec cat\n' "$kind" > "$tmp/stubs/$kind"
  chmod +x "$tmp/stubs/$kind"
done
export TMUX_SPAWN_BIN="$tmp/stubs"
tmux -L "$sock" -f /dev/null new-session -d -s work -x 200 -y 50 cat
tmux -L "$sock" has-session || { echo 'ABORT: test server unavailable'; exit 1; }
S="$(tmux -L "$sock" display -p '#{socket_path}')"
case "$S" in ''|*/default) echo 'ABORT: unsafe socket'; exit 1 ;; esac
export TMUX="$S,1,0"
tmux set -g default-shell /bin/sh
tmux respawn-pane -k -t %0 "$tmp/stubs/claude"
tmux new-window -d "$tmp/stubs/codex"
tmux new-window -d "$tmp/stubs/claude"
tmux new-window -d "$tmp/stubs/codex"
. "$here/tests/helpers/fixtures.sh"
ensure_agent_ids "$tmp/empty-queue"
check() { "$@" || { echo "FAIL: $*"; exit 1; }; echo "ok: $*"; }
captured() { local content; content="$(tmux capture-pane -p -J -S -300 -t "$1")"; case "$content" in *"$2"*) return 0 ;; *) return 1 ;; esac; }
wait_for() { local i; for ((i=0; i<100; i++)); do "$@" && return 0; sleep .05; done; return 1; }
# run_dc NAME STATUS ARGS...: run tmux-disconnect, keep stdout/stderr, check status.
run_dc() {
  local name="$1" want="$2" got=0
  shift 2
  "$B/tmux-disconnect" "$@" >"$tmp/$name.out" 2>"$tmp/$name.err" || got=$?
  [ "$got" = "$want" ] || { echo "status $got, want $want: $*"; cat "$tmp/$name.err"; return 1; }
}
same() { [ "$(cat "$1")" = "$2" ] || { echo "got: $(cat "$1")"; echo "want: $2"; return 1; }; }
empty() { [ ! -s "$1" ] || { echo "not empty: $(cat "$1")"; return 1; }; }
peers_of() { tmux show -pqv -t "$1" @peers; }
names_of() { tmux show -pqv -t "$1" @peer_names; }
for pane in %0 %2; do check wait_for captured "$pane" STUB-claude; done
for pane in %1 %3; do check wait_for captured "$pane" STUB-codex; done
set_name %0 hub; set_name %1 left; set_name %2 right; set_name %3 lone
set_peers %0 '%1 %2'; set_peers %1 %0; set_peers %2 %0
refresh_labels
usage='usage: tmux-disconnect [name] [--from PANE]

Unlinks this pane from name, or from every peer if no name is given.'

# Usage and argument errors leave every link alone.
check run_dc help 0 --help
check same "$tmp/help.out" "$usage"
check empty "$tmp/help.err"
check run_dc short-help 0 -h --from hub left
check same "$tmp/short-help.out" "$usage"
check run_dc bad-flag 1 --bogus
check empty "$tmp/bad-flag.out"
check grep -Fq "unexpected argument '--bogus'" "$tmp/bad-flag.err"
check grep -Fq 'Usage: tmux-disconnect' "$tmp/bad-flag.err"
check run_dc missing-from 1 left --from
check empty "$tmp/missing-from.out"
check test "$(peers_of %0)" = '%1 %2'

# A name that is not a peer fails without touching links.
check run_dc not-peer 1 --from hub lone
check empty "$tmp/not-peer.out"
check grep -Fq "tmux-disconnect: 'lone' is not connected to hub (%0)." "$tmp/not-peer.err"
check test "$(peers_of %0)" = '%1 %2'

# A named disconnect removes both directions and refreshes labels.
check test "$(names_of %0)" = 'left, right'
check run_dc named 0 --from hub left
check same "$tmp/named.out" 'disconnected hub (%0) -/- left (%1)'
check empty "$tmp/named.err"
check test "$(peers_of %0)" = '%2'
check test -z "$(peers_of %1)"
check test "$(peers_of %2)" = '%0'
check test "$(names_of %0)" = right
check test -z "$(names_of %1)"
check test "$(names_of %2)" = hub

# The last argument wins as the target; TMUX_PANE stands in for --from.
set_peers %0 '%1 %2'; set_peers %1 %0
TMUX_PANE=%0 check run_dc last 0 left right
check same "$tmp/last.out" 'disconnected hub (%0) -/- right (%2)'
check test "$(peers_of %0)" = '%1'
check test -z "$(peers_of %2)"

# With no name, every peer goes, in link order.
set_peers %0 '%2 %1'; set_peers %2 %0
check run_dc all 0 --from hub
check same "$tmp/all.out" 'disconnected hub (%0) -/- right (%2)
disconnected hub (%0) -/- left (%1)'
check test -z "$(peers_of %0)"
check test -z "$(peers_of %1)"
check test -z "$(peers_of %2)"
check test -z "$(names_of %0)"

# Nothing left to unlink.
check run_dc none 0 --from hub
check same "$tmp/none.out" 'no connections'
check empty "$tmp/none.err"
check run_dc none-lone 0 --from lone
check same "$tmp/none-lone.out" 'no connections'

# A dead peer is pruned from the list and reported as no connections.
set_peers %3 '%99'
check run_dc dead 0 --from lone
check same "$tmp/dead.out" 'no connections'
check test -z "$(peers_of %3)"
echo 'PASS: disconnect usage, named, last-target, all-peer, empty and dead-peer paths'
