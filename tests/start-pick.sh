#!/usr/bin/env bash
# start chain profile picker: stub fzf only; no tmux server, no real agents.
set -eu
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-agents-start-pick.XXXXXX")"
trap 'if [ -f "$tmp/pty.timeout" ]; then cat "$tmp/pty.timeout" >&2; fi; rm -rf "$tmp"' EXIT
mkdir -p "$tmp/bin" "$tmp/config" "$tmp/state"
export XDG_CONFIG_HOME="$tmp/config" XDG_STATE_HOME="$tmp/state" HOME="$tmp/home" TEST_LOG="$tmp"
unset TMUX TMUX_PANE
cat > "$tmp/bin/claude" <<'STUB'
#!/bin/sh
exit 0
STUB
cp "$tmp/bin/claude" "$tmp/bin/codex"; chmod +x "$tmp/bin/claude" "$tmp/bin/codex"
cat > "$tmp/bin/fzf" <<'STUB'
#!/bin/sh
printf '%s\n' "$*" > "$TEST_LOG/fzf.args"
cat > "$TEST_LOG/fzf.stdin"
: > "$TEST_LOG/fzf.called"
case "${FZF_STUB:-pick-second}" in
  cancel) exit 130 ;;
  error) exit 2 ;;
  bogus) printf 'nosuchprofile\tx\n' ;;
  pick-second) sed -n 2p "$TEST_LOG/fzf.stdin" ;;
esac
STUB
chmod +x "$tmp/bin/fzf"
export PATH="$tmp/bin:$here/bin:$PATH"
mk() { # name main-agent worker-agent
  printf 'main\t%s\t-\ndesigner\tclaude\t-\ninterface\tclaude\t-\nworker\t%s\t--model gpt-6.3-astra\nreviewer\tclaude\t-\nrunner\tclaude\t-\nresearcher\tclaude\t-\n' "$2" "$3" |
    "$here/bin/tmux-agents-chain-profile" save "$1" - >/dev/null
}
mk alpha claude claude; mk beta claude codex
fail=0
check() { local label="$1"; shift; if "$@"; then echo "ok    $label"; else echo "FAIL  $label"; fail=1; fi; }
# Run the picker under a pty so stdin and stdout are terminals.
PY="$(command -v python3)"
pty() { "$PY" - "$@" <<'PY'
import os, pty, select, signal, subprocess, sys, time

# macOS Python 3.9 can wait forever for terminal EOF in pty.spawn.
# Keep the slave open and drain the picker's short output without waiting for EOF.
master, slave = pty.openpty()
timeout = float(sys.argv[2]) if len(sys.argv) > 2 else 10
with subprocess.Popen(['bash', '-c', sys.argv[1]], stdin=slave, stdout=slave,
                      stderr=slave, start_new_session=True) as child:
    deadline = time.monotonic() + timeout
    while True:
        status = child.poll()
        if time.monotonic() >= deadline:
            if status is None:
                os.killpg(child.pid, signal.SIGKILL)
            with open(os.path.join(os.environ['TEST_LOG'], 'pty.timeout'), 'a') as log:
                print('pty timed out:', sys.argv[1], file=log)
            sys.exit(124)
        if select.select([master], [], [], 0.02 if status is None else 0)[0]:
            data = os.read(master, 4096)
            if not data and status is not None:
                break
            sys.stdout.buffer.write(data)
        elif status is not None:
            break
sys.exit(status)
PY
}
out="$(pty 'test -t 0 && test -t 1 && printf ready; exit 7')" && rc=0 || rc=$?
check 'pty preserves terminal output and exit status' test "$out/$rc" = ready/7
pty 'read -r line' 0.2 && rc=0 || rc=$?
check 'pty times out a blocked child' test "$rc" = 124
rm -f "$tmp/pty.timeout"
# shellcheck disable=SC2016
fn='. "$1/tests/helpers/fixtures.sh"; chain_profile_pick ${PICK_FORCE:-} || exit 7; printf "PICK=[%s]\n" "$chain_pick_name"'
"$here/bin/tmux-agents-chain-profile" default set beta >/dev/null
out="$(pty "set -- '$here'; $fn" 2>&1)"
check 'saved default skips picker' sh -c "[ ! -e '$tmp/fzf.called' ] && printf '%s' '$out' | grep -q 'PICK=\[\]'"
out="$(PICK_FORCE=force pty "set -- '$here'; $fn" 2>&1)" || true
check 'picks selected row' sh -c "printf '%s' '$out' | grep -q 'PICK=\[beta\]'"
check 'rows are name, default mark and summary' sh -c "grep -q '^alpha	main claude' '$tmp/fzf.stdin' && grep -q '^beta	(default) main claude' '$tmp/fzf.stdin' && grep -q 'worker codex gpt-6.3-astra' '$tmp/fzf.stdin'"
check 'default preselected' grep -q 'load:pos(2)' "$tmp/fzf.args"
check 'preview shows role table' grep -q 'show {1}' "$tmp/fzf.args"
rm -f "$tmp/fzf.called"
export FZF_STUB=cancel PICK_FORCE=force
out="$(pty "set -- '$here'; $fn" 2>&1)" && rc=0 || rc=$?
unset FZF_STUB PICK_FORCE
check 'cancel returns non-zero with message' sh -c "[ $rc != 0 ] && printf '%s' '$out' | grep -q 'cancelled, nothing created'"
# Skips: no tty, no fzf, one profile.
rm -f "$tmp/fzf.called"
out="$(bash -c "set -- '$here'; $fn" </dev/null)"
check 'no tty skips' sh -c "[ ! -e '$tmp/fzf.called' ] && printf '%s' '$out' | grep -q 'PICK=\[\]'"
out="$(PATH="$here/bin:/usr/bin:/bin" pty "set -- '$here'; $fn" 2>&1)"
check 'fzf missing skips' sh -c "[ ! -e '$tmp/fzf.called' ] && printf '%s' '$out' | grep -q 'PICK=\[\]'"
"$here/bin/tmux-agents-chain-profile" default clear >/dev/null; "$here/bin/tmux-agents-chain-profile" delete beta >/dev/null
out="$(pty "set -- '$here'; $fn" 2>&1)"
check 'single profile skips' sh -c "[ ! -e '$tmp/fzf.called' ] && printf '%s' '$out' | grep -q 'PICK=\[\]'"
mk beta claude codex
export FZF_STUB=error PICK_FORCE=force
out="$(pty "set -- '$here'; $fn" 2>&1)" && rc=0 || rc=$?
unset FZF_STUB PICK_FORCE
check 'fzf exit 2 is an error, not a cancel' sh -c "[ $rc != 0 ] && printf '%s' '$out' | grep -q 'fzf failed (exit 2)' && ! printf '%s' '$out' | grep -q cancelled"
# start wiring: nothing here may reach a real launch (all paths fail early).
out="$(FZF_STUB=cancel pty "'$here/bin/tmux-agents' start chain '$tmp' --new-window --pick; echo rc=\$?" 2>&1)" || true
check 'start --pick cancel aborts' sh -c "printf '%s' '$out' | grep -q 'cancelled, nothing created' && ! printf '%s' '$out' | grep -q 'rc=0'"
out="$(FZF_STUB=bogus pty "'$here/bin/tmux-agents' start chain '$tmp/missing' --new-window" 2>&1)" && rc=0 || rc=$?
check 'picked profile reaches profile selection' sh -c "[ $rc != 0 ] && [ -e '$tmp/fzf.called' ] && printf '%s' '$out' | grep -q 'could not select chain profile'"
for flags in '--pick --no-pick' '--pick --profile beta' '--pick --worker codex'; do
  out="$(pty "'$here/bin/tmux-agents' start chain '$tmp' --new-window $flags" 2>&1)" && rc=0 || rc=$?
  check "usage error: $flags" sh -c "[ $rc != 0 ] && printf '%s' '$out' | grep -q 'conflicts'"
done
for flags in '--no-pick' '--profile nope' '--worker codex' '--target nosuch'; do
  rm -f "$tmp/fzf.called"
  pty "'$here/bin/tmux-agents' start chain '$tmp/missing' --new-window $flags" >/dev/null 2>&1 || true
  check "no picker with $flags" sh -c "[ ! -e '$tmp/fzf.called' ]"
done
# Negative cases may ignore command failures, but never a timeout.
if [ -f "$tmp/pty.timeout" ]; then
  exit 1
fi
exit "$fail"
