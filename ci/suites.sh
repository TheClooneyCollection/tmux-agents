#!/usr/bin/env bash
# Run every offline regression suite, preserving logs and all failure statuses.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
if [ "$#" -gt 1 ]; then echo 'usage: ci/suites.sh [LOGS_DIR]' >&2; exit 2; fi
logs="${1:-${TMUX_CI_LOGS_DIR:-$here/ci-logs/suites}}"
# The committed map has four shards. Reject typos rather than silently skipping tests.
case "${SHARD:-}" in
  '') ;;
  [0-3]/4) ;;
  *) echo 'ERROR: SHARD must be 0/4, 1/4, 2/4 or 3/4' >&2; exit 2 ;;
esac
# The binary is the only implementation (M151 T97w2): every suite runs on it.
# TMUX_AGENTS_IMPL only picks the shard rows until the bash leg goes (T97x).
export TMUX_AGENTS_IMPL="${TMUX_AGENTS_IMPL:-rust}"
suites=("$here"/tests/*.sh)
# Bash rows are "shard suite"; Rust-leg rows are "rust shard suite".
if [ -n "${SHARD:-}" ]; then
  table=bash label=
  [ "${TMUX_AGENTS_IMPL:-}" != rust ] || { table=rust; label='Rust-leg '; }
  selected="$(awk -v shard="${SHARD%/*}" -v table="$table" -v label="$label" '
    FILENAME == ARGV[1] {
      if ($0 ~ /^#/ || NF == 0) next
      if ($1 == "rust") {
        if (table != "rust") next
        sub(/^rust[ \t]+/, "")
      } else if (table == "rust") next
      if (NF != 2 || $1 !~ /^[0-3]$/ || seen[$2]++) {
        print "ERROR: invalid or duplicate shard assignment: " $0 > "/dev/stderr"
        invalid=1
      }
      assigned[$2]=$1
      next
    }
    $0 != "" {
      path=$0; sub(/^.*\//, "", $0)
      if (!($0 in assigned)) {
        print "WARNING: unlisted " label "suite " $0 "; running in shard 0" > "/dev/stderr"
        assigned[$0]=0
      }
      if (assigned[$0] == shard) print path
    }
    END { if (invalid) exit 2 }
  ' "$here/ci/shards.txt" <(printf '%s\n' ${suites[@]+"${suites[@]}"}))"
  suites=()
  while IFS= read -r suite; do
    [ -z "$suite" ] || suites+=("$suite")
  done <<<"$selected"
fi
mkdir -p "$logs"
logs="$(cd "$logs" && pwd)"
. "$here/tests/helpers/environment.sh"
# Hosted runners vary in speed. Structural process/snapshot budgets stay strict.
export TMUX_LIST_BUDGET_SKIP_TIME=1
run_suite() { /bin/bash "$suite"; }

passed=0
failed=0
: >"$logs/summary.txt"
for suite in ${suites[@]+"${suites[@]}"}; do
  name="${suite##*/}"
  printf 'RUN  %s\n' "$name"
  if run_suite </dev/null >"$logs/$name.log" 2>&1; then
    passed=$((passed + 1))
    printf 'PASS %s\n' "$name" | tee -a "$logs/summary.txt"
  else
    status=$?
    failed=$((failed + 1))
    printf 'FAIL %s (exit %s)\n' "$name" "$status" | tee -a "$logs/summary.txt"
    cat "$logs/$name.log"
  fi
done
printf '%s passed; %s failed. Logs: %s\n' "$passed" "$failed" "$logs" | tee -a "$logs/summary.txt"
[ "$failed" -eq 0 ]
