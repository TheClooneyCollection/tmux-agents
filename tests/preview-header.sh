#!/usr/bin/env bash
# Real fzf preview follow keeps a seven-line fixed header over long captures.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
sock="tmux-preview-header-$$"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-preview-header.XXXXXX")"
export XDG_STATE_HOME="$tmp/state"
# shellcheck source=tests/helpers/cleanup.sh
. "$here/tests/helpers/cleanup.sh"
# Called by the EXIT trap.
# shellcheck disable=SC2329
cleanup() {
  [ ! -s "$tmp/picker-errors" ] || cat "$tmp/picker-errors" >&2
  [ ! -s "$tmp/proxy-pid" ] || kill "$(cat "$tmp/proxy-pid")" 2>/dev/null || true
  cleanup_test_server || return; rm -rf "$tmp"
}
trap cleanup EXIT
command -v fzf >/dev/null || { echo 'SKIP: fzf unavailable'; exit 0; }
real_fzf="$(command -v fzf)"
tmux -L "$sock" -f /dev/null new-session -d -x 140 -y 32 -s window-secret -c "$tmp" cat
tmux -L "$sock" has-session
socket="$(tmux -L "$sock" display-message -p '#{socket_path}')"
case "$socket" in ''|*/default) echo 'unsafe socket' >&2; exit 1;; esac
export TMUX="$socket,1,0" TMUX_PANE=%0
tmux set -g default-shell /bin/sh
B="$here/bin"
cat >"$tmp/long" <<'SH'
#!/bin/sh
i=1
while [ "$i" -le 350 ]; do printf 'BODY-ROW-%03d\n' "$i"; i=$((i+1)); done
while IFS= read -r line; do
  i=$((i+1)); printf 'LIVE-TICK-%03d\n' "$i"
done
SH
chmod +x "$tmp/long"
long="$(tmux new-window -d -P -F '#{pane_id}' "$tmp/long")"
short="$(tmux new-window -d -P -F '#{pane_id}' "printf 'SHORT-TAIL\n'; exec cat")"
tmux set -p -t "$long" @agent preview-long-agent
tmux set -p -t "$long" @tracked 1; tmux set -p -t "$long" @state working
tmux set -p -t "$long" @worked 0
# Start beyond the seconds-only display to exercise minute-resolution timing.
tmux set -p -t "$long" @turn_start "$(( $(date +%s) - 120 ))"
tmux set -p -t "$long" @activity '长活动 needs to stay visible while the pane output follows its last line'
tmux set -p -t "$short" @agent preview-short-agent
# Keep this capture shorter than the preview body (avoid trailing blank rows).
tmux resize-window -t "$(tmux display -p -t "$short" '#{window_id}')" -y 8
mkdir "$tmp/shim"
: >"$tmp/polls"
: >"$tmp/actions"
# The production loop interval, set explicitly: paused waits are measured in it.
interval=0.5
tmux set -g @tmux_agents_preview_secs "$interval"
export PREVIEW_ROOT="$tmp" PREVIEW_FZF="$real_fzf" PREVIEW_LONG="$long" PREVIEW_SHORT="$short"
for var in PREVIEW_ROOT PREVIEW_FZF PREVIEW_LONG PREVIEW_SHORT; do
  tmux set-environment -g "$var" "${!var}"
done
# Stands between the refresh loop and fzf's --listen port: each POST the loop
# sends is one poll, counted, then passed on to fzf with fzf's answer back.
cat >"$tmp/proxy.py" <<'PYTEST'
import os,pathlib,socket,sys
root=pathlib.Path(os.environ['PREVIEW_ROOT'])
upstream=int(sys.argv[1])
s=socket.socket(); s.bind(('127.0.0.1',0)); s.listen()
root.joinpath('proxy-port.tmp').write_text('%d\n'%s.getsockname()[1])
os.rename(root/'proxy-port.tmp',root/'proxy-port')
while True:
    c,_=s.accept()
    with root.joinpath('polls').open('a') as polls: polls.write('.\n')
    request=b''
    while b'\r\n\r\n' not in request:
        chunk=c.recv(4096)
        if not chunk: break
        request+=chunk
    head,_,body=request.partition(b'\r\n\r\n')
    length=next((int(l.split(b':',1)[1]) for l in head.split(b'\r\n') if l.lower().startswith(b'content-length:')),0)
    while len(body)<length:
        chunk=c.recv(4096)
        if not chunk: break
        body+=chunk
    try:
        u=socket.create_connection(('127.0.0.1',upstream),timeout=5)
        u.sendall(request[:len(head)+4]+body)
        c.sendall(u.recv(4096))
        u.close()
    except OSError:
        pass
    c.close()
PYTEST
cat >"$tmp/shim/fzf" <<'SH'
#!/bin/sh
exec python3 "$PREVIEW_ROOT/filter.py" "$@"
SH
cat >"$tmp/with-shell" <<'SH'
#!/bin/sh
printf '%s\n' "$2" >>"$PREVIEW_ROOT/actions"
case "$2" in *--preview-loop*)
  python3 "$PREVIEW_ROOT/proxy.py" "$FZF_PORT" </dev/null >/dev/null 2>"$PREVIEW_ROOT/proxy-errors" &
  printf '%s\n' "$!" >"$PREVIEW_ROOT/proxy-pid"
  while [ ! -s "$PREVIEW_ROOT/proxy-port" ]; do sleep .01; done
  FZF_PORT="$(cat "$PREVIEW_ROOT/proxy-port")"; export FZF_PORT;;
esac
exec bash "$@"
SH
cat >"$tmp/filter.py" <<'PYTEST'
import os,pathlib,sys
root=pathlib.Path(os.environ['PREVIEW_ROOT'])
args=sys.argv[1:]
preview=args[args.index('--preview')+1]
root.joinpath('original-preview').write_text(preview.replace('{1}', '"$1"'))
preview='bash "$PREVIEW_ROOT/gated-preview" {1}'
window=next(a for a in args if a.startswith('--preview-window='))
assert window=='--preview-window=right,55%,follow,~7',window
root.joinpath('rows').write_text(os.environ['PREVIEW_LONG']+'\n'+os.environ['PREVIEW_SHORT']+'\n')
root.joinpath('state-dir').write_text(os.environ.get('TMUX_AGENTS_PREVIEW_DIR',''))
binds=[]
for i,arg in enumerate(args[:-1]):
    if arg!='--bind': continue
    value=args[i+1]
    assert 'page-up:' not in value and 'page-down:' not in value, value
    if value.startswith('start:'):
        # Same production refresh-loop startup; static rows need no reload.
        value='start:execute-silent'+value.split('+execute-silent',1)[1]
    elif not value.startswith(('focus:','f11:','f12:','shift-up:','alt-up:','preview-scroll-up:','shift-scroll-up:','ctrl-f:')):
        continue
    if 'change-preview-window' in value:
        for spec in value.split('change-preview-window(')[1:]: assert '~7' in spec.split(')',1)[0],value
    binds.extend(['--bind',value])
os.dup2(os.open(root/'rows',os.O_RDONLY),0)
os.execv(os.environ['PREVIEW_FZF'],[os.environ['PREVIEW_FZF'],'--listen','--with-shell',str(root/'with-shell')+' -c','--layout=reverse','--preview',preview,window,*binds])
PYTEST
# Hold a completed real preview at the result boundary, without changing fzf
# bindings or native scrolling. The FIFO makes release an explicit test action.
cat >"$tmp/gated-preview" <<'SH'
#!/bin/bash
if [ ! -p "$PREVIEW_ROOT/release" ]; then
  exec bash "$PREVIEW_ROOT/original-preview" "$1"
fi
bash "$PREVIEW_ROOT/original-preview" "$1" >"$PREVIEW_ROOT/held-result"
: >"$PREVIEW_ROOT/ready"
IFS= read -r release <"$PREVIEW_ROOT/release"
cat "$PREVIEW_ROOT/held-result"
SH
chmod +x "$tmp/shim/fzf" "$tmp/with-shell"
# Keep the actual picker parent, startup and EXIT cleanup; inject only static
# rows and the production preview bindings into real fzf.
ui="$(tmux new-window -d -P -F '#{pane_id}' "PATH='$tmp/shim:$PATH' '$B/tmux-agents' 2>'$tmp/picker-errors'")"
wait_view() {
  local name="$1" body="$2" i
  for ((i=0;i<100;i++)); do
    tmux capture-pane -p -t "$ui" >"$tmp/screen"
    if grep -q "$name" "$tmp/screen" && grep -q "$body" "$tmp/screen" && grep -q 'started' "$tmp/screen" && grep -q '─' "$tmp/screen"; then return 0; fi
    sleep .05
  done
  cat "$tmp/screen" >&2
  return 1
}
wait_view preview-long-agent BODY-ROW-350
echo 'ok real fzf follow keeps name, timing and separator above the final captured line'
# Check exact visible rows, including screen line numbers: an offset drift can
# still show old BODY rows, so merely checking that LIVE-TICK is absent is weak.
body_view() { grep -n -o 'BODY-ROW-[0-9]*' "$tmp/screen"; }
# Derive the viewport from its borders and the seven fixed header lines, not
# the number of BODY matches: even the initial tail can be partly painted.
body_first="$(awk '/╭.*╮/ { print NR + 8; exit }' "$tmp/screen")"
body_bottom="$(awk '/╰.*╯/ { print NR - 1; exit }' "$tmp/screen")"
[ -n "$body_first" ] && [ -n "$body_bottom" ]
body_lines="$((body_bottom - body_first + 1))"
[ "$body_lines" -gt 8 ]
complete_body() {
  body_view | awk -F: -v first="$body_first" -v lines="$body_lines" -v top="${1:-}" '
    {
      row = substr($2, 10) + 0
      if ($1 != first + NR - 1 || (NR > 1 && row != previous + 1) ||
          (NR == 1 && top != "" && $2 != top)) invalid = 1
      previous = row
    }
    END { exit (invalid || NR != lines) }
  '
}
frame_failure() {
  printf 'frame: body_first=%s body_lines=%s polls=%s actions=%s paused=%s\n' \
    "$body_first" "$body_lines" "$(wc -l <"$tmp/polls")" "$(wc -l <"$tmp/actions")" \
    "$(cat "$(cat "$tmp/state-dir")/paused" 2>/dev/null || true)" >&2
  tmux display -p -t "$ui" 'pane=#{pane_id} size=#{pane_width}x#{pane_height} dead=#{pane_dead} command=#{pane_current_command}' >&2
  cat "$tmp/screen" >&2
}
# Reproduce the CI capture: new top rows 020..027 followed by old tail rows
# 322..336. Seeing BODY-ROW-020 alone used to accept this torn baseline.
cp "$tmp/screen" "$tmp/initial-frame"
awk -v first="$body_first" -v last="$body_bottom" 'NR >= first && NR <= last { n++; $0 = sprintf("BODY-ROW-%03d", n <= 8 ? 19+n : 313+n) } { print }' \
  "$tmp/initial-frame" >"$tmp/screen"
if complete_body BODY-ROW-020; then echo 'FAIL mixed redraw accepted'; exit 1; fi
awk -v first="$body_first" -v last="$body_bottom" 'NR >= first && NR <= last { n++; $0 = sprintf("BODY-ROW-%03d", 19+n) } { print }' \
  "$tmp/initial-frame" >"$tmp/screen"
complete_body BODY-ROW-020 || { echo 'FAIL complete redraw rejected'; exit 1; }
# Even a contiguous prefix is incomplete until the whole viewport is painted.
head -n "$((body_first + 7))" "$tmp/screen" >"$tmp/partial-frame"
cp "$tmp/partial-frame" "$tmp/screen"
if complete_body BODY-ROW-020; then echo 'FAIL partial redraw accepted'; exit 1; fi
: >"$tmp/screen"
if complete_body; then echo 'FAIL empty redraw accepted'; exit 1; fi
cp "$tmp/initial-frame" "$tmp/screen"
echo 'ok frame readiness rejects mixed, partial and empty redraws'
# A ticking header proves live refresh works, not that all results drained.
wait_live_frame() {
  local previous i worked polls
  previous="$(grep 'worked ' "$tmp/screen")"
  polls="$(wc -l <"$tmp/polls")"
  # The formatter drops seconds after one minute. Advance the stored work
  # explicitly so the next timer frame is observable at either resolution.
  worked="$(tmux show-options -pqv -t "$long" @worked)"
  tmux set -p -t "$long" @worked "$((worked + 60))"
  for ((i=0;i<100;i++)); do
    tmux capture-pane -p -t "$ui" >"$tmp/screen"
    if [ "$(grep 'worked ' "$tmp/screen")" != "$previous" ] && grep -q 'BODY-ROW' "$tmp/screen" &&
      [ "$(wc -l <"$tmp/polls")" -gt "$polls" ]; then return 0; fi
    sleep .05
  done
  echo 'FAIL live preview did not tick' >&2
  return 1
}
wait_body_change() {
  local previous="$1" action="$2" i
  for ((i=0;i<100;i++)); do
    tmux capture-pane -p -t "$ui" >"$tmp/screen"
    [ "$(body_view)" = "$previous" ] || return 0
    sleep .05
  done
  printf 'FAIL scroll did not move (%s)\nPrevious:\n%s\n' "$action" "$previous" >&2
  frame_failure
  return 1
}
# A paused loop posts nothing, so its polls are not visible: wait out N
# production intervals and check the loop is still there to poll.
wait_intervals() {
  local loop
  sleep "$(awk -v n="$1" -v s="$interval" 'BEGIN { print n * s + 0.1 }')"
  read -r loop <"$(cat "$tmp/state-dir")/loop"
  kill -0 "$loop" 2>/dev/null || { echo 'FAIL preview loop stopped polling' >&2; return 1; }
}
assert_stable() {
  local expected actual before actions
  expected="$(body_view)"
  [ -n "$expected" ]
  cp "$tmp/screen" "$tmp/frozen"
  actions="$(wc -l <"$tmp/actions")"
  before="$(wc -l <"$tmp/polls")"
  tmux send-keys -t "$long" "tick-$before" Enter
  # Three production loop intervals, during which a paused loop posts nothing.
  wait_intervals 3
  [ "$(wc -l <"$tmp/polls")" -eq "$before" ] || { echo 'FAIL paused preview loop posted'; frame_failure; exit 1; }
  tmux capture-pane -p -t "$ui" >"$tmp/screen"
  actual="$(body_view)"
  [ "$actual" = "$expected" ] || { printf 'FAIL exact preview offset drift\nBefore:\n%s\nAfter:\n%s\n' "$expected" "$actual"; frame_failure; exit 1; }
  cmp "$tmp/frozen" "$tmp/screen" || { echo 'FAIL paused preview changed'; frame_failure; exit 1; }
  [ "$(wc -l <"$tmp/actions")" -eq "$actions" ] || { echo 'FAIL paused preview launched a shell'; exit 1; }
}
# Exercise the accepted in-flight first-scroll reset deterministically. Pause
# the timer, observe it polling while paused, then start one held F11 result.
# F11 supersedes earlier previews; after releasing this result and observing
# its actual first body row, steady-state scroll assertions have no late result.
held_first_scroll() {
  local action="$1" i previous top
  state_dir="$(cat "$tmp/state-dir")"
  printf held >"$state_dir/paused"
  # Two intervals let a trigger sent before the pause drain.
  wait_intervals 2
  rm -f "$tmp/ready"
  mkfifo "$tmp/release"
  tmux send-keys -t "$ui" F11
  for ((i=0;i<100;i++)); do
    [ ! -e "$tmp/ready" ] || break
    sleep .05
  done
  [ -e "$tmp/ready" ] || { echo 'FAIL held preview not ready'; exit 1; }
  tmux capture-pane -p -t "$ui" >"$tmp/screen"
  previous="$(body_view)"
  if [ "$action" = wheel-up ]; then
    tmux send-keys -l -t "$ui" $'\033[<64;100;15M'
  else
    tmux send-keys -t "$ui" "$action"
  fi
  wait_body_change "$previous" "first $action with result held"
  # Distinguish our producer gate from the production first-scroll pause.
  for ((i=0;i<100;i++)); do
    [ "$(cat "$state_dir/paused")" != 1 ] || break
    sleep .05
  done
  [ "$(cat "$state_dir/paused")" = 1 ] || { echo "FAIL first $action did not pause"; exit 1; }
  # Seven fixed header lines: derive the body boundary from the real result,
  # not a hard-coded BODY-ROW number (capture depth varies with tmux version).
  top="$(sed -n '8s/.*\(BODY-ROW-[0-9]*\).*/\1/p' "$tmp/held-result")"
  [ -n "$top" ] || { echo 'FAIL held result missing first body row'; exit 1; }
  # This held result starts at its first body row and has hundreds of BODY
  # rows. Unlike follow or a one-line scroll near the tail, it fills the whole
  # viewport with consecutive BODY rows before we freeze the baseline.
  printf 'release\n' >"$tmp/release"
  for ((i=0;i<100;i++)); do
    tmux capture-pane -p -t "$ui" >"$tmp/screen"
    if complete_body "$top" && ! grep -q 'Loading \.\.' "$tmp/screen"; then break; fi
    sleep .05
  done
  if ! complete_body "$top" || grep -q 'Loading \.\.' "$tmp/screen"; then
    echo "FAIL released first-scroll result did not reach top ($action, $top)"
    frame_failure; exit 1
  fi
  rm "$tmp/release"
  echo "ok held result after first $action reaches actual top boundary $top"
}
wait_live_frame
held_first_scroll M-Up
assert_stable
echo 'ok exact first-scroll content and offset stay frozen across output and timer ticks'
# Start down from the observed top; each inverse pair has room to move.
for key in S-Down S-Up M-Down M-Up; do
  previous="$(body_view)"
  actions="$(wc -l <"$tmp/actions")"
  tmux send-keys -t "$ui" "$key"
  wait_body_change "$previous" "$key"
  [ "$(wc -l <"$tmp/actions")" -eq "$actions" ] || { echo "FAIL shell per $key"; exit 1; }
done
assert_stable
tmux send-keys -t "$ui" C-f
wait_view preview-long-agent LIVE-TICK
echo 'ok ctrl-f explicitly refreshes and restores follow'
wait_live_frame
held_first_scroll wheel-up
# At this boundary the old unconditional second wheel-up expectation fails.
# Down then up must move exactly one signed row and launch no action shell.
for direction in down up; do
  first="$(grep -o 'BODY-ROW-[0-9]*' "$tmp/screen" | head -1)"
  actions="$(wc -l <"$tmp/actions")"
  previous="$(body_view)"
  if [ "$direction" = down ]; then
    delta=1
    tmux send-keys -l -t "$ui" $'\033[<65;100;15M'
  else
    delta=-1
    tmux send-keys -l -t "$ui" $'\033[<64;100;15M'
  fi
  wait_body_change "$previous" "native wheel-$direction"
  second="$(grep -o 'BODY-ROW-[0-9]*' "$tmp/screen" | head -1)"
  [ "$((10#${second##*-}-10#${first##*-}))" -eq "$delta" ] || {
    echo "FAIL native wheel-$direction step: $first -> $second (expected $delta)"; exit 1
  }
  [ "$(wc -l <"$tmp/actions")" -eq "$actions" ] || { echo "FAIL shell per wheel-$direction tick"; exit 1; }
done
assert_stable
echo 'ok native one-line wheel movement and exact frozen content without per-tick processes'
tmux send-keys -t "$ui" NPage
wait_view preview-short-agent SHORT-TAIL
echo 'ok native PageDown navigates the list and keeps the fixed header'
tmux send-keys -t "$ui" PPage
wait_view preview-long-agent LIVE-TICK
echo 'ok native PageUp navigates the list and focus change restores follow'
# Focus must rearm first-scroll pause as well as resume follow.
wait_live_frame
held_first_scroll M-Up
assert_stable
state_dir="$(cat "$tmp/state-dir")"
read -r loop_pid <"$state_dir/loop"
tmux send-keys -t "$ui" C-c
for ((i=0;i<100;i++)); do
  if [ ! -e "$state_dir" ] && ! kill -0 "$loop_pid" 2>/dev/null; then
    echo 'ok picker exit while paused removes owned files and stops refresh loop'
    exit 0
  fi
  sleep .05
done
echo 'FAIL picker cleanup leaked state or refresh process' >&2
exit 1
