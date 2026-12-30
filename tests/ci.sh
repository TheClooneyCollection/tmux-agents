#!/usr/bin/env bash
# CI reports all workflows, bounded failure tails, pending and watch outcomes.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-ci.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/bin" "$tmp/project"
# Missing mypy is optional locally and fatal whenever CI is set.
(
  unset CI
  PATH="$tmp/bin" /bin/bash "$here/ci/typecheck.sh" 2>"$tmp/err"
  grep -q 'SKIP: mypy' "$tmp/err"
  if CI=true PATH="$tmp/bin" /bin/bash "$here/ci/typecheck.sh" 2>"$tmp/err"; then exit 1; fi
  grep -q 'ERROR: mypy' "$tmp/err"
)
git -C "$tmp/project" init -q
git -C "$tmp/project" -c user.name=Test -c user.email=test@example.com -c commit.gpgsign=false commit -qm initial --allow-empty
cat > "$tmp/bin/gh" <<'STUB'
#!/usr/bin/env bash
set -euo pipefail
case "$1 $2" in
  'run list') [ "${CI_OFFLINE:-0}" = 0 ] || exit 1; cat "$CI_FIXTURE/runs" ;;
  'run watch') printf '%s\n' "$3" >> "$CI_FIXTURE/watched" ;;
  'run view')
    if [ "$4" = --log-failed ]; then
      for ((i=1;i<=50;i++)); do echo "failed job line $i"; done
    else cat "$CI_FIXTURE/result"; fi ;;
  *) echo 'unexpected gh invocation' >&2; exit 1 ;;
esac
STUB
chmod +x "$tmp/bin/gh"
export PATH="$tmp/bin:$PATH" CI_FIXTURE="$tmp"
cd "$tmp/project"
run() { "$here/bin/tmux-agents" ci "$@"; }
printf '1\tcompleted\tsuccess\tLinux\n2\tcompleted\tskipped\tMac\n' > "$tmp/runs"
run > "$tmp/out"
grep -qx 'CI passed' "$tmp/out"
printf '1\tcompleted\tfailure\tLinux\n2\tin_progress\t\tMac\n' > "$tmp/runs"
if run > "$tmp/out"; then exit 1; else [ "$?" = 1 ]; fi
grep -qx 'CI failed' "$tmp/out"
grep -qx 'failed job line 50' "$tmp/out"
[ "$(wc -l < "$tmp/out")" -le 20 ]
printf '2\tin_progress\t\tMac\n' > "$tmp/runs"
if run > "$tmp/out"; then exit 1; else [ "$?" = 2 ]; fi
grep -qx 'CI pending' "$tmp/out"
printf 'completed\tsuccess\n' > "$tmp/result"
run --watch HEAD > "$tmp/out"
grep -qx 2 "$tmp/watched"
grep -qx 'CI passed' "$tmp/out"
printf 'completed\tcancelled\n' > "$tmp/result"
if run --watch > "$tmp/out"; then exit 1; else [ "$?" = 1 ]; fi
: > "$tmp/runs"
if run > "$tmp/out"; then exit 1; else [ "$?" = 2 ]; fi
if CI_OFFLINE=1 run > "$tmp/out" 2> "$tmp/err"; then exit 1; fi
grep -q 'cannot list CI runs' "$tmp/err"
if run missing-ref > "$tmp/out" 2> "$tmp/err"; then exit 1; fi
if run --unknown > "$tmp/out" 2> "$tmp/err"; then exit 1; fi
# Nonpassing rows must remain visible after the passing-row budget is used.
: > "$tmp/runs"
for ((i=1;i<=7;i++)); do printf '%s\tcompleted\tsuccess\tPassing%s\n' "$i" "$i" >> "$tmp/runs"; done
printf '8\tcompleted\tfailure\tLateFailure\n9\tin_progress\t\tLatePending\n10\tcompleted\tcancelled\tLateCancelled\n' >> "$tmp/runs"
if run > "$tmp/out"; then exit 1; else [ "$?" = 1 ]; fi
grep -qx 'LateFailure: failure (8)' "$tmp/out"
grep -qx 'LatePending: pending (9)' "$tmp/out"
grep -qx 'LateCancelled: cancelled (10)' "$tmp/out"
[ "$(grep -c '^Passing' "$tmp/out")" = 5 ]
echo 'ok CI success, failure, pending, watch, empty and offline'

# Exercise the real suite runner in a disposable repository with tiny suites.
export TMUX_AGENTS_IMPL=bash
mkdir -p "$tmp/runner/ci" "$tmp/runner/tests/helpers"
cp "$here/ci/suites.sh" "$tmp/runner/ci/"
cp "$here/tests/helpers/environment.sh" "$tmp/runner/tests/helpers/"
printf '0 a.sh\n1 b.sh\n2 c.sh\n3 d.sh\n' > "$tmp/runner/ci/shards.txt"
for name in a b c d unlisted; do
  printf '#!/bin/bash\n[ ! -t 0 ]\necho %s\n' "$name" > "$tmp/runner/tests/$name.sh"
done
for shard in 0 1 2 3; do
  SHARD="$shard/4" /bin/bash "$tmp/runner/ci/suites.sh" "$tmp/logs-$shard" > "$tmp/out" 2> "$tmp/err"
  grep -q 'WARNING: unlisted suite unlisted.sh; running in shard 0' "$tmp/err"
done
cat "$tmp"/logs-*/summary.txt | sed -n 's/^PASS //p' | sort > "$tmp/actual"
printf '%s\n' a.sh b.sh c.sh d.sh unlisted.sh > "$tmp/expected"
cmp "$tmp/expected" "$tmp/actual"
SHARD='' /bin/bash "$tmp/runner/ci/suites.sh" "$tmp/all" > "$tmp/out"
grep -q '5 passed; 0 failed' "$tmp/out"
for bad in 4/4 0/3 invalid 00/4; do
  if SHARD="$bad" /bin/bash "$tmp/runner/ci/suites.sh" "$tmp/bad" > "$tmp/out" 2>&1; then exit 1; fi
  grep -q 'SHARD must be' "$tmp/out"
done
printf 'exit 7\n' > "$tmp/runner/tests/a.sh"
if SHARD=0/4 /bin/bash "$tmp/runner/ci/suites.sh" "$tmp/failure" > "$tmp/out" 2>&1; then exit 1; fi
grep -q 'FAIL a.sh (exit 7)' "$tmp/failure/summary.txt"
grep -q 'PASS unlisted.sh' "$tmp/failure/summary.txt"
printf '1 a.sh\n' >> "$tmp/runner/ci/shards.txt"
if SHARD=0/4 /bin/bash "$tmp/runner/ci/suites.sh" "$tmp/duplicate" > "$tmp/out" 2>&1; then exit 1; fi
grep -q 'invalid or duplicate shard assignment' "$tmp/out"
# An empty assignment file still runs every suite in shard 0.
: > "$tmp/runner/ci/shards.txt"
SHARD=3/4 /bin/bash "$tmp/runner/ci/suites.sh" "$tmp/empty" > "$tmp/out" 2> "$tmp/err"
grep -q '0 passed; 0 failed' "$tmp/out"
if SHARD=0/4 /bin/bash "$tmp/runner/ci/suites.sh" "$tmp/fallback" > "$tmp/out" 2> "$tmp/err"; then exit 1; fi
grep -q '4 passed; 1 failed' "$tmp/out"
# Rust-leg rows shard only the marker-selected suites; bash ignores them.
printf '#!/bin/bash\necho a\n' > "$tmp/runner/tests/a.sh"
printf '0 a.sh\n0 b.sh\nrust 2 a.sh\nrust 1 b.sh\n' > "$tmp/runner/ci/shards.txt"
mkdir -p "$tmp/runner/rust/ported"
printf 'a.sh\nb.sh\n' > "$tmp/runner/rust/ported/unit"
SHARD=0/4 /bin/bash "$tmp/runner/ci/suites.sh" "$tmp/bash-rows" > "$tmp/out" 2> "$tmp/err"
grep -q '^PASS a.sh' "$tmp/bash-rows/summary.txt"
grep -q '^PASS b.sh' "$tmp/bash-rows/summary.txt"
# The stub suites never trace the unit, so each Rust run fails; only the selection matters.
rust_runs() {
  env -u TMUX_AGENTS_IMPL -u TMUX_AGENTS_RUST SHARD="$1" /bin/bash "$tmp/runner/ci/suites.sh" "$tmp/rust-${1%/*}" 2> "$tmp/err" |
    sed -n 's/^RUN  //p' | tr '\n' ' '
}
[ "$(rust_runs 1/4)" = 'b.sh ' ]
[ "$(rust_runs 2/4)" = 'a.sh ' ]
[ "$(rust_runs 3/4)" = '' ]
printf 'c.sh\n' >> "$tmp/runner/rust/ported/unit"
[ "$(rust_runs 0/4)" = 'c.sh ' ]
grep -q 'WARNING: unlisted Rust-leg suite c.sh; running in shard 0' "$tmp/err"
rm -r "$tmp/runner/rust"
TMUX_AGENTS_IMPL=rust SHARD=3/4 /bin/bash "$tmp/runner/ci/suites.sh" "$tmp/rust-none" > "$tmp/out"
grep -q '0 passed; 0 failed' "$tmp/out"
# Ensure the committed map covers every real suite once and matches the matrix.
python3 - "$here" <<'PYTEST'
import pathlib
import sys
root = pathlib.Path(sys.argv[1])
lines = [line.split() for line in (root / 'ci/shards.txt').read_text().splitlines() if line and not line.startswith('#')]
rows = [row for row in lines if row[0] != 'rust']
rust_rows = [row[1:] for row in lines if row[0] == 'rust']
suites = {path.name for path in (root / 'tests').glob('*.sh')}
for table in (rows, rust_rows):
    names = [row[1] for row in table]
    assert all(len(row) == 2 for row in table), 'malformed shard row'
    assert len(names) == len(set(names)), 'duplicate suite assignment'
    assert set(names) <= suites, 'regenerate ci/shards.txt'
    assert {row[0] for row in table} == {'0', '1', '2', '3'}
assert {row[1] for row in rows} == suites, 'regenerate ci/shards.txt'
text = (root / '.github/workflows/ci.yml').read_text()
for job, end, artifact in (('suites', 'rust', 'suite-logs-'), ('suites-rust', 'install', 'suite-logs-rust-')):
    workflow = text.split(f'\n  {job}:\n', 1)[1].split(f'\n  {end}:\n', 1)[0]
    for setting in ('fail-fast: false', 'shard: [0, 1, 2, 3]', 'SHARD: ${{ matrix.shard }}/4', 'timeout-minutes: 30',
                    'name: ' + artifact + '${{ matrix.os }}-${{ matrix.shard }}'):
        assert setting in workflow, (job, setting)
PYTEST
echo 'ok suite shards cover every test once, preserve local runs and report failures'
