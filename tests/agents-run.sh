#!/usr/bin/env bash
# The run entry point's usage. Cargo covers the relay (rust/crates/term, cmd/run.rs).
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
export XDG_STATE_HOME="$tmp"
"$here/bin/tmux-agents" run --help | grep -F 'Usage: tmux-agents run <AGENT> [ARGS]...'
# A missing agent is a usage error (2); the agent owns every later word.
if "$here/bin/tmux-agents" run 2> "$tmp/err"; then exit 1; else [ "$?" = 2 ]; fi
grep -F 'required arguments were not provided' "$tmp/err"
