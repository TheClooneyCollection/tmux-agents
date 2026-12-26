#!/usr/bin/env bash
# Trusted panes infer the mission author; explicit authors remain filesystem-only.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-mission-from.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/bin" "$tmp/project"
cat > "$tmp/bin/tmux" <<'STUB'
#!/usr/bin/env bash
case "$1" in
  list-sessions) exit 0 ;;
  list-panes) printf '%%0\n' ;;
  display-message) if [ "$5" = '#{@agent_id}' ]; then echo a000000000001; exit; fi; printf 'trusted-worker\n' ;;
  *) echo "unexpected tmux call: $*" >&2; exit 1 ;;
esac
STUB
chmod +x "$tmp/bin/tmux"
export PATH="$tmp/bin:$PATH" XDG_STATE_HOME="$tmp/state" TMUX="$tmp/test,1,0" TMUX_PANE=%0
cd "$tmp/project"
run() { "$here/bin/tmux-agents" mission "$@"; }
if run add Refused > "$tmp/out" 2> "$tmp/err"; then exit 1; fi
grep -q 'pass --from' "$tmp/err"
[ "$(TMUX_AGENTS_ID=a000000000001 run add Trusted)" = M1 ]
[ "$(CLAUDECODE=1 TMUX_AGENTS_ID=a000000000001 run add Claude)" = M2 ]
run show M1 --from explicit > "$tmp/out"
grep -qx owner=trusted-worker "$tmp/out"
[ "$(run add Explicit --from named)" = M3 ]
run show M3 --from explicit > "$tmp/out"
grep -qx owner=named "$tmp/out"
echo 'ok inferred pinned Codex and Claude authors; untrusted refusal and explicit compatibility'

# Shared path rules use logical PWD, including a symlinked checkout's .git.
mkdir "$tmp/physical" "$tmp/café" "$tmp/checkout"
ln -s "$tmp/physical" "$tmp/alias"
git init -q "$tmp/source"
ln -s "$tmp/source/.git" "$tmp/checkout/.git"
missions="$XDG_STATE_HOME/tmux-agents/missions"
for name in alias café checkout; do
  cd "$tmp/$name"
  expected="$name"
  [ "$name" != café ] || expected=caf--
  [ "$(umask 022; LC_ALL=C run add Path --from tester)" = M1 ]
  [ -f "$missions/$expected/M1.mission" ]
  python3 - "$missions/$expected" <<'PY'
import os, stat, sys
assert stat.S_IMODE(os.stat(sys.argv[1]).st_mode) == 0o755
PY
done
code=0
run set M1 --doc nope.md --from tester 2>"$tmp/err" || code=$?
[ "$code" = 1 ]
[ "$(cat "$tmp/err")" = "document file not found: $(pwd -P)/nope.md" ]
echo 'ok mission directory aliases, byte sanitization, umask and missing documents'
