#!/usr/bin/env bash
# Run one suite with the same caller-environment isolation as ci/suites.sh.
set -euo pipefail
if [ "$#" -eq 0 ]; then echo 'usage: tests/helpers/run.sh SUITE [ARGS...]' >&2; exit 2; fi
. "$(dirname "$0")/environment.sh"
exec /bin/bash "$@" </dev/null
