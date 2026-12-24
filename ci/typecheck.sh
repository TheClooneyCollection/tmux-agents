#!/usr/bin/env bash
set -euo pipefail
if ! command -v mypy >/dev/null; then
  if [ "${CI+x}" ]; then
    echo 'ERROR: mypy is required in CI' >&2
    exit 1
  fi
  echo 'SKIP: mypy not found (install with python3 -m pip install mypy==1.18.2)' >&2
  exit 0
fi

cd "$(dirname "$0")/.."
# Library modules are strict. Older scripts and tests start with default checks.
mypy --strict bin/tmux_*.py
mypy bin/*.py bin/tmux-agents-{attach,mcp,run} ci/*.py tests/*.py
