#!/usr/bin/env bash
# Naming and resume checks on an isolated server with stub agents.
set -eu
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
. "$here/tests/helpers/spawn-names.sh"
expect_spawn claude-project-review claude claude --name review
expect_spawn codex-project-build codex codex --name build
expect_spawn codex-project-profile codex extra --name profile
expect_spawn codex-project-1 codex extra
TMUX_AGENTS_KIND=claude expect_spawn codex-project-own-kind codex codex --name own-kind
TMUX_AGENTS_KIND=codex expect_spawn claude-project-own-kind claude claude --name own-kind
TMUX_AGENTS_KIND=extra expect_spawn codex-project-inherited codex --name inherited
expect_spawn codex-project-codex-project-existing codex codex --name codex-project-existing
expect_spawn codex-project-build-2 codex codex --name build
expect_spawn codex-project-build-3 codex codex --name build
expect_spawn codex-project-Auth-Review codex codex --name "Auth Review"
check "exact refuses spaces rather than sanitising" reject codex --name "Auth Review" --exact
expect_spawn raw codex codex --name raw --exact
expect_spawn raw-2 codex codex --exact --name raw
# Home must use ~, based on the caller directory rather than this script's cwd.
home_pane="$(tmux new-window -d -t work -c "$HOME" -P -F '#{pane_id}' cat)"
tmux set -p -t "$home_pane" @agent home-parent
caller=home-parent expect_spawn 'claude-~-home' claude claude --name home
# Automatic names retain their existing format even with exact preference.
TMUX_AGENTS_NAME_FORMAT=exact expect_spawn codex-project-2 codex codex
FZF_PROMPT='agents · all windows> ' "$B/tmux-agents" --list | tr '\0' '\n' >"$tmp/list"
check 'prefixed agent is abbreviated under its project in list' grep -Fq 'codex·build' "$tmp/list"
check '--exact requires a given name' reject codex --exact
check '--name requires a value' reject codex --name ''
check 'resume rejects --exact' reject --resume claude-project-review --exact
check 'resume rejects --name' reject --resume claude-project-review --name replacement
"$B/tmux-dismiss" --from main claude-project-review >"$tmp/dismiss"
TMUX_AGENTS_NAME_FORMAT=exact spawn --resume claude-project-review >"$tmp/resume"
check 'resume keeps the original prefixed name' grep -Fq 'reopened claude-project-review (' "$tmp/resume"
check 'resumed prefixed agent runs stub' ready "$(pane_of claude-project-review)" claude
expect_spawn legacy claude claude --exact --name legacy
"$B/tmux-dismiss" --from main legacy >"$tmp/dismiss"
TMUX_AGENTS_NAME_FORMAT=prefixed spawn --resume legacy >"$tmp/resume"
check 'resume keeps legacy bare name under prefixed format' grep -Fq 'reopened legacy (' "$tmp/resume"
check 'resumed bare agent runs stub' ready "$(pane_of legacy)" claude
[ "$fail" -eq 0 ] && echo "all $count passed" || echo 'some failed'
exit "$fail"
