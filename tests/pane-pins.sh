#!/usr/bin/env bash
# Direct wrappers and stale agent identity, isolated from the user's server.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-pane-pins.XXXXXX")"
sock="tmux-pane-pins-$$"
export XDG_STATE_HOME="$tmp/state" PATH="$tmp:$here/bin:$PATH" PIN_TEST="$tmp"
cat > "$tmp/codex" <<'STUB'
#!/bin/sh
[ -z "${TMUX_AGENTS_ID:-}${CLAUDECODE:-}${TMUX_AGENTS_PINNED:-}" ] || exit 1
printf '%s\n' "${CODEX_HOME:-}" > "$PIN_TEST/home"
printf '%s\n' "$@" > "$PIN_TEST/args"
STUB
chmod +x "$tmp/codex"
tmux -L "$sock" -f /dev/null new-session -d -s work cat
tmux -L "$sock" has-session
S="$(tmux -L "$sock" display -p '#{socket_path}')"
case "$S" in ''|*/default) exit 1 ;; esac
export TMUX="$S,1,0" TMUX_PANE=%0 TMUX_AGENTS_CODEX_HOMES="work=$tmp/with spaces"
. "$here/tests/helpers/cleanup.sh"
cleanup() { cleanup_test_server || return; rm -rf "$tmp"; }
trap cleanup EXIT
tmux set -g default-shell /bin/sh
cd "$here"
run_wrapper() {
  if [ "$shell" = fish ]; then
    fish --no-config -c 'source integrations/fish/functions/__codex_tmux_pins.fish; source integrations/fish/functions/codex.fish; codex "two words"'
  else
    "$shell" -fc '. integrations/sh/codex.sh; codex "two words"'
  fi
}
export CODEX_HOME="$tmp/codex-home"
mkdir -p "$CODEX_HOME"
aid=''
export TMUX_AGENTS_ID=a000000000099 CLAUDECODE=1 TMUX_AGENTS_PINNED=1
for shell in bash zsh fish; do
  command -v "$shell" >/dev/null || continue
  printf '%s\n' '[mcp_servers.other]' 'command = "other"' > "$CODEX_HOME/config.toml"
  run_wrapper
  if grep -q '^mcp_servers' "$tmp/args"; then exit 1; fi
  printf '%s\n' '[mcp_servers.tmux-agents]' 'command = "tmux-agents"' >> "$CODEX_HOME/config.toml"
  run_wrapper
  [ -n "$aid" ] || aid="$(tmux show -pqv -t %0 @agent_id)"
  [ -n "$aid" ]
  grep -Fxq "mcp_servers.tmux-agents.env.TMUX_AGENTS_ID=\"$aid\"" "$tmp/args"
  grep -Fxq "shell_environment_policy.set.TMUX_AGENTS_ID=\"$aid\"" "$tmp/args"
  grep -Fxq "shell_environment_policy.set.TMUX_AGENTS_CODEX_HOMES=\"$TMUX_AGENTS_CODEX_HOMES\"" "$tmp/args"
  grep -Fxq 'two words' "$tmp/args"
  echo "ok $shell wrapper pins $aid"
  tmux set -p -t %0 @shell 1
  run_wrapper 2>"$tmp/warning"
  grep -q 'unpinned' "$tmp/warning"
  [ "$(cat "$tmp/args")" = 'two words' ]
  if [ "$shell" != fish ]; then
    CODEX_HOME="$tmp/.codex-work" "$shell" -fc '. integrations/sh/codex.sh; __codex_tmux_launch work "profile task"' 2>"$tmp/warning"
    grep -q 'unpinned' "$tmp/warning"
    [ "$(cat "$tmp/args")" = 'profile task' ]
    [ "$(cat "$tmp/home")" = "$tmp/.codex-work" ]
  fi
  tmux set -pu -t %0 @shell
  echo "ok $shell warns and launches without pins in a shell pane"
done
unset CLAUDECODE TMUX_AGENTS_PINNED
tmux set -p -t %0 @agent original
export TMUX_AGENTS_ID="$aid"
[ "$(tmux-peers --me)" = original ]
tmux set -p -t %0 @agent replacement
tmux set -p -t %0 @agent_id a123456789abc
reject() {
  if "$@" > "$tmp/out" 2> "$tmp/err"; then exit 1; fi
  grep -q 'pass --from' "$tmp/err"
}
reject tmux-peers --me
reject tmux-agent-report stale
tmux-peers > "$tmp/peers"
grep -q '^warning:' "$tmp/peers"
[ "$(tmux-peers --from replacement --me)" = replacement ]
unset TMUX_AGENTS_ID
TMUX_AGENTS_PINNED=1 reject tmux-peers --me
CLAUDECODE=1 reject tmux-peers --me
grep -q 'tmux-agents start claude' "$tmp/err"
CLAUDECODE=1 reject tmux-connect --list
grep -q 'restart' "$tmp/err"
CODEX_THREAD_ID=unwrapped reject tmux-agent-report unwrapped
echo 'ok recycled pane, explicit sender and leaked markers'
