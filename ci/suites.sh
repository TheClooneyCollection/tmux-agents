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
if [ -z "${TMUX_AGENTS_IMPL:-}" ]; then
  case ${TMUX_AGENTS_RUST:-} in
    none) export TMUX_AGENTS_IMPL=bash ;;
    *) export TMUX_AGENTS_IMPL=rust ;;
  esac
fi
suites=("$here"/tests/*.sh)
if [ "${TMUX_AGENTS_IMPL:-}" = rust ]; then
  suites=()
  for marker in "$here"/rust/ported/*; do
    [ -f "$marker" ] || continue
    [ -s "$marker" ] || { echo "ERROR: empty marker $marker" >&2; exit 2; }
    while IFS= read -r name || [ -n "$name" ]; do
      if [[ "$name" != *.sh || "$name" == */* || ! -f "$here/tests/$name" ]]; then
        echo "ERROR: invalid suite '$name' in $marker" >&2
        exit 2
      fi
      suites+=("$here/tests/$name")
    done <"$marker"
  done
  if [ "${#suites[@]}" -gt 0 ]; then
    selected="$(printf '%s\n' "${suites[@]}" | sort -u)"
    suites=()
    while IFS= read -r suite; do suites+=("$suite"); done <<<"$selected"
  else
    echo 'No Rust markers: nothing is ported yet.'
  fi
fi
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
# With both units selected, list-build fuses list and render rows, so these
# markers are proved by a leg that selects only their unit.
solo_markers=' list render.rows '
# One Rust leg: the suite with TMUX_AGENTS_RUST=$1, then every marker that
# names it and belongs to this leg must show its unit handled in the trace.
rust_leg() {
  local leg=$1 marker unit
  export TMUX_AGENTS_RUST_TRACE="$logs/$name.$leg.trace"
  : >"$TMUX_AGENTS_RUST_TRACE" || return 1
  TMUX_AGENTS_RUST_LEG=$leg /bin/bash "$suite" || return $?
  for marker in "$here"/rust/ported/*; do
    grep -Fxq -- "$name" "$marker" || continue
    unit="${marker##*/}"
    case "$leg:$solo_markers" in
      all:*" $unit "*) continue ;;
      all:*) ;;
      *:*" $unit "*) [ "${unit%%.*}" = "$leg" ] || continue ;;
      *) continue ;;
    esac
    unit="${unit%%.*}"
    if ! grep -Fxq -- "$unit"$'\thandled' "$TMUX_AGENTS_RUST_TRACE"; then
      echo "ERROR: $name trace missing handled unit $unit ($marker, TMUX_AGENTS_RUST=$leg)" >&2
      return 1
    fi
  done
}
run_suite() {
  local marker leg legs=all
  if [ "${TMUX_AGENTS_IMPL:-}" != rust ]; then
    /bin/bash "$suite"
    return $?
  fi
  for marker in "$here"/rust/ported/*; do
    case "$solo_markers" in *" ${marker##*/} "*) ;; *) continue ;; esac
    grep -Fxq -- "$name" "$marker" || continue
    leg="${marker##*/}"
    leg="${leg%%.*}"
    case " $legs " in *" $leg "*) ;; *) legs="$legs $leg" ;; esac
  done
  for leg in $legs; do
    echo "== TMUX_AGENTS_RUST=$leg"
    rust_leg "$leg" || return $?
  done
}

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
