#!/usr/bin/env bash
# Spawned Claude and Codex folder trust: attention, parent notice, manual choice, profiles,
# normal startup, and identity-safe cleanup. Only stub agents/private socket.
set -eu
here="$(cd "$(dirname "$0")/.." && pwd)"
B="$here/bin"
sock="tmux-agents-codex-startup-$$"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-agents-codex-startup.XXXXXX")"
. "$here/tests/helpers/cleanup.sh"
# shellcheck disable=SC2329
cleanup() { cleanup_test_server || return; rm -rf "$tmp"; }
trap cleanup EXIT
mkdir -p "$tmp/bin" "$tmp/project" "$tmp/profile"
cat >"$tmp/bin/codex" <<'STUB'
#!/usr/bin/env python3
import os, sys
print("STUB CODEX", "resume" if "resume" in sys.argv else "new", flush=True)
normal = any("normal-start" in arg for arg in sys.argv)
if normal:
    # Publish the quoted transcript and ready prompt together.
    print("Folder access /example; Trust this folder?; 1. Trust and continue; 2. Back to Agent Command Center\n› ", end="", flush=True)
else:
    print("Folder access " + os.getcwd())
    print("Trust this folder?")
    print("Codex can read, edit, and run files here, subject to your permission settings.")
    print("Folder settings can run code automatically, even without a model request.")
    print("Continue only if you trust these files. Your trust decision will be saved.")
    print("1. Trust and continue")
    print("2. Back to Agent Command Center")
    print("enter continue · esc back", flush=True)
for line in sys.stdin:
    print("STUB INPUT " + repr(line), flush=True)
    print("\033[2J\033[H› ", end="", flush=True)
STUB
cat >"$tmp/bin/claude" <<'STUB'
#!/usr/bin/env python3
import os, sys
print("STUB CLAUDE", "resume" if "--resume" in sys.argv else "new")
if any("normal-start" in arg for arg in sys.argv):
    # Only -J would join the wrapped phrase.
    print("Accessing workspace:")
    print(" " * (os.get_terminal_size().columns - 10) + "Yes, I trust this folder")
    print("❯ ", end="", flush=True)
else:
    dialog = """ Accessing workspace:

 /private/var/folders/.../T/tmp.XXXXXXXXXX

 Quick safety check: Is this a project you created or one you trust? (Like your own code, a well-known open source project, or work from
 your team). If not, take a moment to review what's in this folder first.

 Claude Code'll be able to read, edit, and execute files here.

 Security guide

 ❯ No, exit
   Yes, I trust this folder

 Enter to confirm · Esc to cancel"""
    # Dim option one and park the cursor after ❯ so it also passes the prompt check.
    print(dialog.replace("No, exit", "\033[2mNo, exit\033[0m") + "\033[3A\033[4G", end="", flush=True)
for line in sys.stdin:
    print("\033[2J\033[HREADY\n❯ ", end="", flush=True)
STUB
chmod +x "$tmp/bin/codex" "$tmp/bin/claude"
unset TMUX TMUX_PANE CLAUDECODE CODEX_HOME TMUX_AGENTS_KIND TMUX_AGENTS_PINNED TMUX_AGENTS_DEPTH TMUX_AGENTS_CODEX_HOMES
export XDG_STATE_HOME="$tmp/state" TMUX_SPAWN_BIN="$tmp/bin" TMUX_ASK_ENTER_DELAY=0
tmux -L "$sock" -f /dev/null new-session -d -s work -x 180 -y 50 -c "$tmp/project" 'stty -echo; exec cat'
tmux -L "$sock" has-session || exit 1
S="$(tmux -L "$sock" display-message -p '#{socket_path}')"
case "$S" in ''|*/default) echo 'ABORT: unsafe socket'; exit 1 ;; esac
export TMUX="$S,1,0" TMUX_PANE=%0
tmux set -g default-shell /bin/sh
tmux set -g @tmux_agents_chip_fps 1
tmux set -p -t %0 @agent main
. "$B/lib.sh"
ensure_agent_ids "$tmp/empty-queue"
fail=0 count=0
check() { local label="$1"; shift; count=$((count + 1)); if "$@"; then echo "ok    $label"; else echo "FAIL  $label"; fail=1; fi; }
option() { tmux show-option -pqv -t "$1" "$2"; }
pane_of() { tmux list-panes -a -F '#{pane_id} #{@agent}' | awk -v n="$1" '$2 == n {print $1}'; }
# Invoked through check.
# shellcheck disable=SC2329
wait_option() {
  local i
  for ((i=0; i<100; i++)); do
    [ "$(option "$1" "$2")" = "$3" ] && return 0
    sleep .05
 done
  return 1
}
# Invoked through check.
# shellcheck disable=SC2329
wait_text() {
  local i
  for ((i=0; i<100; i++)); do
    tmux capture-pane -p -t "$1" >"$tmp/screen"
    grep -Fq "$2" "$tmp/screen" && return 0
    sleep .05
 done
  return 1
}
# Invoked through check.
# shellcheck disable=SC2329
wait_permission() {
  local i
  for ((i=0; i<100; i++)); do
    [ -n "$(option "$1" @codex_startup_wait)" ] && return 0
    sleep .05
 done
  return 1
}
for kind in codex codex-test claude; do
  marker='STUB CODEX' dialog='Trust this folder?' prompt='›'
  reason='waiting for folder trust confirmation' notice="is $reason."
  if [ "$kind" = claude ]; then
    marker='STUB CLAUDE' dialog='Yes, I trust this folder' prompt=READY
    reason='trust this folder?' notice="asks: $reason"
  fi
  tmux set -g @tmux_agents_codex_homes "codex-test=$tmp/profile"
  "$B/tmux-spawn" "$kind" --from main --exact --name "$kind-trust" 'trust-start' >"$tmp/spawn"
  pane="$(pane_of "$kind-trust")"
  check "$kind stub launched" wait_text "$pane" "$marker"
  check "$kind folder trust requests permission" wait_permission "$pane"
  check "$kind permission timestamp set" test -n "$(option "$pane" @perm_since)"
  if [ "$kind" = claude ]; then
    check "Claude choice resembles prompt" chain_prompt_input "$pane" "$(pane_agent_id "$pane")" ❯
  fi
  check "$kind work clock paused" test -z "$(option "$pane" @turn_start)"
  check "$kind retains trust screen, no automatic choice" wait_text "$pane" "$dialog"
  check "$kind reason visible" test "$(option "$pane" @activity)" = "$reason"
  "$B/tmux-agents" --chip >"$tmp/chip"
  check "$kind chip shows permission" grep -qi 'PERMISSION' "$tmp/chip"
  FZF_PROMPT='agents · all windows> ' "$B/tmux-agents" --list | tr '\0' '\n' >"$tmp/list"
  check "$kind list shows permission" grep -q '⚠ permission' "$tmp/list"
  check "$kind parent learns task did not start" wait_text %0 "$kind-trust $notice The task has not started."
  # Only the test user makes this choice; the observer must never send keys.
  tmux send-keys -t "$pane" Enter
  check "$kind manual choice reaches prompt" wait_text "$pane" "$prompt"
  check "$kind permission cleared after choice" wait_option "$pane" @perm_since ''
  check "$kind startup marker cleared" test -z "$(option "$pane" @codex_startup_wait)"
  check "$kind work resumes" test -n "$(option "$pane" @turn_start)"
  tmux capture-pane -p -S -100 -t %0 >"$tmp/parent"
  check "$kind parent notified once" test "$(grep -Fc "$kind-trust $notice" "$tmp/parent")" = 1
  "$B/tmux-dismiss" --from main "$kind-trust" >/dev/null
done
"$B/tmux-spawn" codex --from main --exact --name normal 'normal-start' >"$tmp/spawn"
pane="$(pane_of normal)"
check 'normal stub reaches prompt' wait_text "$pane" '›'
/bin/bash "$B/tmux-agents-startup.sh" "$pane" "$(pane_agent_id "$pane")" "$$"
# The spawned observer owns cleanup; the foreground observer can finish first.
check 'normal startup with quoted trust text has no permission' wait_option "$pane" @perm_since ''
"$B/tmux-spawn" claude --from main --exact --name claude-normal 'normal-start' >"$tmp/spawn"
check 'Claude stub runs normally' wait_text "$(pane_of claude-normal)" 'STUB CLAUDE'
normal="$(pane_of claude-normal)"
check 'Claude normal prompt visible' wait_text "$normal" '❯'
# Bound a regression that would otherwise wait forever on a false positive.
sleep 5 &
guard=$!
/bin/bash "$B/tmux-agents-startup.sh" "$normal" "$(pane_agent_id "$normal")" "$guard" claude
check 'Claude exits observation at prompt despite wrapped text' kill -0 "$guard"
check 'Claude normal startup has no permission' test -z "$(option "$normal" @perm_since)"
# Guarded cleanup cannot modify a replacement or erase another permission.
id="$(pane_agent_id "$pane")"
_agent_work "$pane" startup-perm on '' "$id"
tmux set -p -t "$pane" @agent_id a111111111111
tmux set -p -t "$pane" @perm_since 123
_agent_work "$pane" startup-perm '' '' "$id"
check 'old observer cannot clear replacement permission' test "$(option "$pane" @perm_since)" = 123
tmux set -p -t "$pane" @agent_id "$id"
_agent_work "$pane" startup-perm '' '' "$id"
check 'observer preserves a newer permission' test "$(option "$pane" @perm_since)" = 123
tmux set -pu -t "$pane" @perm_since
# Exercise the same launcher used by top-level roles and chain mains.
for kind in claude codex; do
  for mode in new resume; do
    resume=""
    if [ "$mode" = resume ]; then resume=12345678-1234-1234-1234-123456789abc; fi
    label="start-$kind-$mode"
    pane="$(tmux new-window -d -P -F '#{pane_id}' -c "$tmp/project" \
      "TMUX_START_CHAIN_RESUME=$resume '$B/tmux-agents' start $kind --name $label --exact")"
    if [ "$kind" = claude ]; then marker=CLAUDE; else marker=CODEX; fi
    check "$label stub receives launch mode" wait_text "$pane" "STUB $marker $mode"
    check "$label trust detected" wait_permission "$pane"
    if [ -z "$(option "$pane" @perm_since)" ]; then
      tmux list-panes -a -F '#{pane_id} #{@agent} #{@perm_since} #{@tracked} #{@activity} #{pane_width}x#{pane_height}'
      tmux capture-pane -p -t "$pane"
    fi
    check "$label permission set" test -n "$(option "$pane" @perm_since)"
    "$B/tmux-agents" --chip >"$tmp/chip"
    check "$label chip shows permission" grep -qi PERMISSION "$tmp/chip"
    FZF_PROMPT='agents · all windows> ' "$B/tmux-agents" --list | tr '\0' '\n' >"$tmp/list"
    # shellcheck disable=SC2016 # $0 is the awk record.
    check "$label in global attention" awk -v label="$label" 'index($0,label) && /⚠ permission/ {found=1} END {exit !found}' "$tmp/list"
    if [ "$kind" = claude ]; then
      if chain_claude_prompt "$pane" "$(pane_agent_id "$pane")"; then
        check "$label rejects trust selector as delivery target" false
      fi
    fi
    tmux send-keys -t "$pane" Enter
    check "$label permission cleared" wait_option "$pane" @perm_since ''
    tmux kill-pane -t "$pane"
  done
done
printf '%s checks, %s failures\n' "$count" "$fail"
exit "$fail"
