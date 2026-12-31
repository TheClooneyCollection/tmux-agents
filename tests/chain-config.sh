#!/usr/bin/env bash
# Read-only chain role resolution, precedence, validation and unavailable sockets.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
B="$here/bin"
sock="tmux-chain-config-$$"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-chain-config.XXXXXX")"
# Isolate every inherited chain row and account mapping from the calling agent.
for key in $(env | sed -n 's/^\(TMUX_AGENTS_CHAIN_[A-Z_]*\)=.*/\1/p'); do unset "$key"; done
unset TMUX_AGENTS_CODEX_HOMES
export HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/config"
mkdir -p "$HOME"
export XDG_STATE_HOME="$tmp/state"
. "$here/tests/helpers/cleanup.sh"
# Invoked by EXIT trap.
# shellcheck disable=SC2329
cleanup() { cleanup_test_server || return; rm -rf "$tmp"; }
trap cleanup EXIT
fail=0
check() { local label="$1"; shift; if "$@"; then echo "ok    $label"; else echo "FAIL  $label"; fail=1; fi; }
query() { "$B/tmux-agents" chain-config "$@"; }
# Invoked by check.
# shellcheck disable=SC2329
reject() {
  if query "$@" >"$tmp/out" 2>"$tmp/err"; then return 1; fi
  test ! -s "$tmp/out" && test -s "$tmp/err"
}
# A tmux sentinel proves no-session queries never contact the default server.
mkdir -p "$tmp/no-server"
cat >"$tmp/no-server/tmux" <<'STUB'
#!/bin/sh
printf 'unexpected tmux call\n' >>"$CHAIN_TMUX_CALLS"
exit 1
STUB
chmod +x "$tmp/no-server/tmux"
export CHAIN_TMUX_CALLS="$tmp/tmux-calls"
check 'no-session never consults default server' test "$(PATH="$tmp/no-server:$PATH" query main)" = claude
check 'no-session makes no tmux calls' test ! -e "$CHAIN_TMUX_CALLS"
check 'no-session defaults in fixed TSV order' test "$(query)" = $'main\tclaude\ndesigner\tclaude\ninterface\tclaude\nworker\tcodex\nreviewer\tclaude\nrunner\tclaude\nresearcher\tclaude'
check 'no-session default sources' test "$(query --sources)" = $'main\tclaude\tdefault\ndesigner\tclaude\tdefault\ninterface\tclaude\tdefault\nworker\tcodex\tdefault\nreviewer\tclaude\tdefault\nrunner\tclaude\tdefault\nresearcher\tclaude\tdefault'
check 'no-session env works' test "$(TMUX_AGENTS_CHAIN_MAIN=codex query main --sources)" = $'main\tcodex\tenv'
tmux -L "$sock" -f /dev/null new-session -d -s work -c "$tmp" /bin/cat
tmux -L "$sock" set -g default-shell /bin/sh
tmux -L "$sock" has-session || { echo 'ABORT: test server unavailable'; exit 1; }
S="$(tmux -L "$sock" display -p '#{socket_path}')"
case "$S" in ''|*/default) echo 'ABORT: unsafe socket'; exit 1 ;; esac
export TMUX="$S,1,0" TMUX_PANE=%0
tmux set -p -t %0 @agent_id a000000000001
check 'unnamed pinned pane keeps standalone defaults' test "$(TMUX_AGENTS_ID=a000000000001 query worker)" = codex
if TMUX_AGENTS_ID=a000000000001 query --from %0 worker >"$tmp/out" 2>"$tmp/err"; then check 'explicit unnamed caller is rejected' false; fi
before="$(tmux list-panes -a -F '#{pane_id} #{@agent} #{@agent_id} #{@tracked}')"
for role in main interface worker; do
  case "$role" in main) role_env=TMUX_AGENTS_CHAIN_MAIN; default=claude ;; interface) role_env=TMUX_AGENTS_CHAIN_SECONDARY; default=claude ;; worker) role_env=TMUX_AGENTS_CHAIN_WORKER; default=codex ;; esac
  check "$role scalar default" test "$(query "$role")" = "$default"
  tmux set -g "@tmux_agents_chain_$role" codex
  check "$role option source" test "$(query "$role" --sources)" = "$(printf '%s\tcodex\toption' "$role")"
  check "$role env beats option" test "$(env "$role_env=claude" "$B/tmux-agents" chain-config "$role" --sources)" = "$(printf '%s\tclaude\tenv' "$role")"
  check "$role explicit beats env" test "$(env "$role_env=claude" "$B/tmux-agents" chain-config "$role" "--$role" codex --sources)" = "$(printf '%s\tcodex\texplicit' "$role")"
  check "$role empty env falls back" test "$(env "$role_env=" "$B/tmux-agents" chain-config "$role" --sources)" = "$(printf '%s\tcodex\toption' "$role")"
  tmux set -g "@tmux_agents_chain_$role" ''
  check "$role empty option falls back" test "$(query "$role" --sources)" = "$(printf '%s\t%s\tdefault' "$role" "$default")"
  tmux set -gu "@tmux_agents_chain_$role"
  tmux set-environment -g "$role_env" codex
  check "$role ignores legacy server environment" test "$(query "$role" --sources)" = "$(printf '%s\t%s\tdefault' "$role" "$default")"
  tmux set-environment -gu "$role_env"
  check "$role duplicate flag rejected without output" reject "--$role" codex "--$role" claude
  check "$role explicit empty rejected without output" reject "--$role" ''
  check "$role missing flag value rejected" reject "--$role"
  check "$role unknown kind rejected" reject "--$role" unknown-agent
  check "$role non-codex profile preserved" test "$(TMUX_AGENTS_CODEX_HOMES="extra=$tmp/profile" query "$role" "--$role" extra)" = extra
done
check 'defaults include args in fixed order' test "$(query --args)" = $'main\tclaude\t-\ndesigner\tclaude\t-\ninterface\tclaude\t--model sonnet\nworker\tcodex\t-\nreviewer\tclaude\t-\nrunner\tclaude\t--model haiku\nresearcher\tclaude\t--model sonnet'
check 'reviewer environment selects chain agent' test "$(TMUX_AGENTS_CHAIN_REVIEWER=codex query reviewer)" = codex
check 'secondary query canonical row' test "$(query secondary --args --sources)" = $'interface\tclaude\t--model sonnet\tdefault'
check 'alias duplicate rejected' reject --secondary claude --interface codex
check 'reverse alias duplicate rejected' reject --interface codex --secondary claude
check 'duplicate args rejected' reject --args --args
for role in designer reviewer runner researcher; do
  tmux set -g "@tmux_agents_chain_$role" codex
  check "$role option overrides and drops default args" test "$(query "$role" --args --sources)" = "$(printf '%s\tcodex\t-\toption' "$role")"
  tmux set -g "@tmux_agents_chain_${role}_args" '--model custom'
  check "$role explicit args survive agent override" test "$(query "$role" --args)" = "$(printf '%s\tcodex\t--model custom' "$role")"
  tmux set -gu "@tmux_agents_chain_$role"
  tmux set -gu "@tmux_agents_chain_${role}_args"
done
tmux set -g @tmux_agents_chain_secondary codex
check 'legacy secondary option fallback' test "$(query interface --sources)" = $'interface\tcodex\toption'
tmux set -g @tmux_agents_chain_interface claude
check 'interface option wins over alias' test "$(query secondary)" = claude
check 'secondary env wins over interface option' test "$(TMUX_AGENTS_CHAIN_SECONDARY=codex query interface)" = codex
tmux set -g @tmux_agents_chain_secondary_args '--model legacy'
check 'legacy args fallback' test "$(query interface --args)" = $'interface\tclaude\t--model legacy'
tmux set -g @tmux_agents_chain_interface_args none
check 'none clears args and wins over alias' test "$(query interface --args)" = $'interface\tclaude\t-'
# Literal escapes and quoted values survive tmux's output encoding unchanged.
for literal in 'back\slash' 'literal\tword' '--model "custom"' "single'quote"; do
  tmux set -g @tmux_agents_chain_interface_args "$literal"
  check "literal option survives: $literal" test "$(query interface --args)" = "$(printf 'interface\tclaude\t%s' "$literal")"
done
for invalid in $'--model\tbad' $'--model\nbad' $'--model\rbad'; do
  tmux set -g @tmux_agents_chain_interface_args "$invalid"
  check 'control character args rejected without output' reject --args
done
for option in interface secondary interface_args secondary_args; do tmux set -gu "@tmux_agents_chain_$option"; done
check 'unknown role rejected' reject observer
check 'duplicate role rejected' reject main main
check 'two roles rejected' reject main worker
check 'unknown option rejected' reject --unknown
check 'duplicate sources flag rejected' reject --sources --sources
check 'selected role ignores invalid other explicit value' test "$(query main --worker missing)" = claude
check 'selected role ignores invalid other setting' test "$(TMUX_AGENTS_CHAIN_WORKER=missing query main)" = claude
if TMUX_AGENTS_CHAIN_WORKER=missing query >"$tmp/out" 2>"$tmp/err"; then check 'invalid last setting fails' false; fi
check 'invalid last setting has empty stdout' test ! -s "$tmp/out"
# Expanded by the child shell.
# shellcheck disable=SC2016
check 'invalid setting reports role value and source' bash -c 'grep -q worker "$1" && grep -q missing "$1" && grep -q env "$1"' _ "$tmp/err"
# Shell syntax in a role is data and must never run.
malicious="\$(touch $tmp/EXECUTED)"
check 'shell expression rejected as data' reject --main "$malicious"
check 'shell expression was not evaluated' test ! -e "$tmp/EXECUTED"
check 'query leaves pane identity and tracking untouched' test "$(tmux list-panes -a -F '#{pane_id} #{@agent} #{@agent_id} #{@tracked}')" = "$before"
check 'query creates no state directory' test ! -e "$XDG_STATE_HOME/tmux-agents"
# A running legacy main opts into a named selection; descendants query the root,
# even when their inherited role environment still describes the old launch.
. "$here/tests/helpers/fixtures.sh"
# Initialize no overrides for the runtime fixture.
# shellcheck disable=SC2119
chain_options_parse
chain_profile_name=teamA chain_profile_revision=revA chain_profile_codex_homes="extra=$tmp/account"
for role in "${CHAIN_ROLES[@]}"; do
  printf -v "chain_$role" %s codex
  printf -v "chain_${role}_args" %s ''
  printf -v "chain_${role}_source" %s profile:teamA
done
# Literal model words are intentionally not shell-expanded.
# shellcheck disable=SC2016
chain_worker=extra chain_worker_args='--model "literal" $HOME {name}'
blob="$(_chain_profile_encode)"
chain_profile_decode "$blob"
check 'decode keeps literal args and frozen homes' test "$chain_worker_args|$chain_profile_codex_homes" = "--model \"literal\" \$HOME {name}|extra=$tmp/account"
tmux set -p -t %0 @agent main-agent
tmux set -p -t %0 @agent_id a000000000001
tmux set -p -t %0 @role main
record_set a000000000001 pane %0
chain_profile_publish a000000000001 "$blob"
check 'named rows ignore hostile inherited settings' test "$(TMUX_AGENTS_CHAIN_WORKER=missing query --from main-agent worker --args --sources)" = $'worker\textra\t--model "literal" $HOME {name}\tprofile:teamA'
check 'same-agent override retains args' test "$(query --from main-agent worker --worker extra --args --sources)" = $'worker\textra\t--model "literal" $HOME {name}\texplicit'
check 'different-agent override clears args' test "$(query --from main-agent worker --worker claude --args --sources)" = $'worker\tclaude\t-\texplicit'
check 'named explicit empty args remain empty' test "$(query --from main-agent interface --args)" = $'interface\tcodex\t-'
tmux split-window -d -t %0 /bin/cat
tmux set -p -t %1 @agent old-interface
tmux set -p -t %1 @agent_id a000000000002
tmux set -p -t %1 @parent %0
tmux set -p -t %1 @role interface
record_set a000000000002 parent a000000000001
record_set a000000000002 pane %1
check 'pre-upgrade child discovers named root' test "$(query --from old-interface worker)" = extra
tmux set -p -t %1 @agent renamed-interface
check 'rename preserves membership' test "$(query --from renamed-interface worker)" = extra
# Role variables are consumed indirectly by the encoder.
# shellcheck disable=SC2034
chain_profile_name=teamB chain_profile_revision=revB chain_worker=claude chain_worker_args='--model next'
for role in "${CHAIN_ROLES[@]}"; do printf -v "chain_${role}_source" %s profile:teamB; done
new_blob="$(_chain_profile_encode)"
chain_profile_publish a000000000001 "$new_blob"
check 'existing interface sees switched future rows' test "$(query --from renamed-interface worker --args)" = $'worker\tclaude\t--model next'
if TMUX_AGENTS_ID=a000000000001 query --from renamed-interface worker >"$tmp/out" 2>"$tmp/err"; then check 'trusted query cannot impersonate another pane' false; fi
check 'trusted impersonation rejected without output' test ! -s "$tmp/out"
record_set a000000000002 chain_root a000000000099
check 'mismatched saved root cannot join named chain' test "$(query --from renamed-interface worker --sources)" = $'worker\tcodex\tdefault'
record_set a000000000002 chain_root ''
record_set a000000000002 parent a000000000099
check 'stale parent pane cannot join replacement root' test "$(query --from renamed-interface worker --sources)" = $'worker\tcodex\tdefault'
record_set a000000000002 parent a000000000001
record_set a000000000001 chain_active broken
check 'malformed active fails query without output' reject --from renamed-interface worker
chain_profile_find_root %0
check 'find root permits repairing malformed active' test "$chain_profile_root" = a000000000001
chain_profile_publish a000000000001 "$blob"
# Expanded by the subprocess shell.
# shellcheck disable=SC2016
check 'invalid publication keeps previous selection' bash -c '. "$1/../tests/helpers/fixtures.sh"; ! chain_profile_publish a000000000001 broken' _ "$B"
check 'failed publication preserved active' test "$(query --from renamed-interface worker)" = extra
# Validation consumes canonical rows and emits no data, even for literal argv.
# Literal shell syntax is profile data.
# shellcheck disable=SC2016
rows="$(for role in "${CHAIN_ROLES[@]}"; do printf '%s\tcodex\t%s\n' "$role" '--flag "quoted" $VALUE {name}'; done)"
check 'canonical validation is silent' test "$(printf '%s\n' "$rows" | chain_profile_validate_rows)" = ''
if printf '%s\n' "$rows" | sed 's/researcher\tcodex/researcher\tmissing-agent/' | chain_profile_validate_rows >"$tmp/out" 2>"$tmp/err"; then check 'unknown last row rejected' false; fi
check 'validation error has no stdout' test ! -s "$tmp/out"
if { printf '%s\n' "$rows"; printf '\000'; } | chain_profile_validate_rows >"$tmp/out" 2>"$tmp/err"; then check 'NUL rejected before bash' false; fi
check 'NUL diagnostic available' test -s "$tmp/err"
# Catalog selection is offline, freezes one complete definition, and never
# falls back to inherited rows when an explicit default is broken.
(
  unset TMUX TMUX_PANE
  export PATH="$tmp/no-server:$PATH"
  mkdir -p "$XDG_CONFIG_HOME/tmux-agents/chain-profiles"
  printf '%s\n' "$rows" > "$XDG_CONFIG_HOME/tmux-agents/chain-profiles/saved.tsv"
  # shellcheck disable=SC2119
  chain_options_parse
  chain_profile_select saved
  # Role variables are filled dynamically by the shared selector.
  # shellcheck disable=SC2154
  check 'offline named selection loads complete rows' test "$chain_profile_name|$chain_researcher" = 'saved|codex'
  # Simulate an account configuration disappearing on the next resolution.
  account_rows="$(for role in "${CHAIN_ROLES[@]}"; do printf '%s\twork\t\n' "$role"; done)"
  printf '%s\n' "$account_rows" > "$XDG_CONFIG_HOME/tmux-agents/chain-profiles/account.tsv"
  (
    # The first read succeeds; a second read would freeze an unvalidated map.
    # Dynamic printf assignment is local fixture state, not the shell job ID.
    # shellcheck disable=SC2329,SC2030
    resolve_codex_homes() {
      if [ -e "$tmp/map-read" ]; then printf -v "$1" %s ''
      else touch "$tmp/map-read"; printf -v "$1" %s "work=$tmp/account-home"; fi
    }
    chain_profile_select account
    check 'validation and freeze share the same account mapping' test "$chain_profile_codex_homes" = "work=$tmp/account-home"
    check 'resolved account remains selected' test "$chain_worker" = work
    exit "$fail"
  ) || fail=1
  first_revision="$chain_profile_revision"
  chain_profile_select saved
  check 'reapplying same name creates fresh revision' test "$chain_profile_revision" != "$first_revision"
  printf 'saved\n' > "$XDG_CONFIG_HOME/tmux-agents/chain-profiles/default"
  chain_profile_select
  check 'offline default selects saved name' test "$chain_profile_name" = saved
  printf 'missing\n' > "$XDG_CONFIG_HOME/tmux-agents/chain-profiles/default"
  if chain_profile_select >"$tmp/out" 2>"$tmp/err"; then check 'missing default refuses fallback' false; fi
  check 'failed default emits no selection' test -z "$chain_profile_blob"
  rm "$XDG_CONFIG_HOME/tmux-agents/chain-profiles/default"
  chain_profile_select
  check 'no default returns legacy empty selection' test -z "$chain_profile_blob"
  check 'offline selection never contacts tmux' test ! -e "$CHAIN_TMUX_CALLS"
  exit "$fail"
) || fail=1
# Publication cannot succeed after a root exits while waiting on its record lock.
race_pane="$(tmux new-window -d -P -F '#{pane_id}' /bin/cat)"
race_id=a000000000003
tmux set -p -t "$race_pane" @agent race-main
tmux set -p -t "$race_pane" @agent_id "$race_id"
tmux set -p -t "$race_pane" @role main
record_set "$race_id" pane "$race_pane"
chain_profile_publish "$race_id" "$blob" "$race_pane"
mkfifo "$tmp/release-lock"
perl -MFcntl=:flock -e '
  open(my $lock,">>",$ARGV[0]) or die $!; flock($lock,LOCK_EX) or die $!;
  open(my $ready,">",$ARGV[1]) or die $!; close $ready;
  open(my $release,"<",$ARGV[2]) or die $!; <$release>;
' "$(sessions_dir)/.record-$race_id.lock" "$tmp/lock-ready" "$tmp/release-lock" &
# shellcheck disable=SC2031
lock_pid=$!
for ((attempt=0;attempt<100;attempt++)); do [ ! -f "$tmp/lock-ready" ] || break; sleep .01; done
[ -f "$tmp/lock-ready" ] || exit 1
chain_profile_publish "$race_id" "$new_blob" "$race_pane" >"$tmp/publish-out" 2>"$tmp/publish-err" &
# shellcheck disable=SC2031
publish_pid=$!
tmux kill-pane -t "$race_pane"
printf 'release\n' > "$tmp/release-lock"
wait "$lock_pid"
if wait "$publish_pid"; then check 'exited root cannot publish after lock wait' false; fi
check 'failed locked publication retains previous selection' test "$(record_get "$race_id" chain_active)" = "$blob"
check 'failed locked publication has no success output' test ! -s "$tmp/publish-out"
check 'failed locked publication explains stale identity' test -s "$tmp/publish-err"
if chain_profile_publish a000000000004 "$blob" >"$tmp/out" 2>"$tmp/err"; then check 'missing root cannot be created by publication' false; fi
check 'missing root leaves no new record' test ! -e "$(sessions_dir)/a000000000004"
if TMUX="$tmp/missing-socket,1,0" query >"$tmp/out" 2>"$tmp/err"; then check 'inaccessible socket fails' false; fi
check 'inaccessible socket has no stdout' test ! -s "$tmp/out"
check 'inaccessible socket explains failure' test -s "$tmp/err"
"$B/tmux-agents" generate completion bash >"$tmp/completion"
check 'completion lists chain-config role flags' grep -q -- '--researcher' "$tmp/completion"
check 'completion lists start chain' grep -q -- '--no-pick' "$tmp/completion"
"$B/tmux-agents" generate man >"$tmp/man"
check 'manual lists the family' grep -q 'main\\-sequence' "$tmp/man"
if "$B/tmux-agents" chain-config wokrer >"$tmp/typo" 2>&1; then check 'role typo fails' false; fi
check 'role typo suggests the role' grep -q "similar value exists: .worker." "$tmp/typo"
exit "$fail"
