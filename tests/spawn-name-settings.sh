#!/usr/bin/env bash
# Name format, mission, depth and profile checks on an isolated server with stub agents.
set -eu
here="$(cd "$(dirname "$0")/.." && pwd)"
. "$here/tests/helpers/environment.sh"
. "$here/tests/helpers/spawn-names.sh"
# Both option values, environment overrides and the unset-option default.
tmux set -g @tmux_agents_name_format exact
expect_spawn option-exact claude claude --name option-exact
TMUX_AGENTS_NAME_FORMAT=prefixed expect_spawn codex-project-env-prefixed codex codex --name env-prefixed
tmux set -g @tmux_agents_name_format prefixed
expect_spawn claude-project-option-prefixed claude claude --name option-prefixed
TMUX_AGENTS_NAME_FORMAT=exact expect_spawn env-exact codex codex --name env-exact
check 'invocation override is not forwarded to child' grep -Fq 'FORMAT=unset' "$tmp/screen"
TMUX_AGENTS_NAME_FORMAT=prefixed expect_spawn flag-wins claude claude --exact --name flag-wins
tmux set -gu @tmux_agents_name_format
TMUX_AGENTS_NAME_FORMAT=exact expect_spawn env-default codex codex --name env-default
expect_spawn codex-project-default codex codex --name default
# Mission IDs precede the implicit role name; collision suffixes stay last.
mission_id="$("$B/tmux-agents" mission add --from main 'Role names stay visible')"
mission_name="m${mission_id#M}"
expect_spawn "codex-project-$mission_name-worker" codex codex --role worker --mission "$mission_id"
expect_spawn "claude-project-$mission_name-runner" claude claude --role runner --mission "$mission_id"
expect_spawn "codex-project-$mission_name" codex codex --mission "$mission_id"
expect_spawn "codex-project-$mission_name-worker-2" codex codex --role worker --mission "$mission_id"
TMUX_AGENTS_NAME_FORMAT=exact expect_spawn "codex-project-$mission_name-worker-3" codex codex --role worker --mission "$mission_id"
expect_spawn codex-project-mission-custom codex codex --role worker --mission "$mission_id" --name mission-custom
expect_spawn mission-exact codex codex --role worker --mission "$mission_id" --name mission-exact --exact
FZF_PROMPT='agents · all windows> ' "$B/tmux-agents" --list | tr '\0' '\n' >"$tmp/list"
check 'picker retains mission before role' grep -Fq "codex·$mission_name-worker" "$tmp/list"
"$B/tmux-dismiss" --from main "claude-project-$mission_name-runner" >"$tmp/dismiss"
spawn --resume "claude-project-$mission_name-runner" >"$tmp/resume"
check 'resume keeps mission before role' ready "$(pane_of "claude-project-$mission_name-runner")" claude
# Previously assigned names stay intact when new mission agents start and resume.
legacy_name="claude-project-runner-$mission_name"
expect_spawn "$legacy_name" claude claude --name "$legacy_name" --exact --mission "$mission_id"
expect_spawn "codex-project-$mission_name-worker-4" codex codex --role worker --mission "$mission_id"
check 'existing role-first mission name stays live' ready "$(pane_of "$legacy_name")" claude
"$B/tmux-dismiss" --from main "$legacy_name" >"$tmp/dismiss"
spawn --resume "$legacy_name" >"$tmp/resume"
check 'resume preserves old role-first mission name' ready "$(pane_of "$legacy_name")" claude
# Depth reads the live option, with the invocation environment taking priority.
TMUX_AGENTS_DEPTH=2 check 'default depth limit is two' reject codex --name depth-default
tmux set -g @tmux_agents_max_depth 1
TMUX_AGENTS_DEPTH=1 check 'option lowers depth limit' reject codex --name depth-option
TMUX_AGENTS_DEPTH=1 TMUX_AGENTS_MAX_DEPTH=2 expect_spawn codex-project-depth-env codex codex --name depth-env
tmux set -g @tmux_agents_max_depth 3
TMUX_AGENTS_DEPTH=2 expect_spawn codex-project-depth-option codex codex --name depth-option
tmux set -gu @tmux_agents_max_depth
# Profiles resolve from the option before the legacy global environment.
unset TMUX_AGENTS_CODEX_HOMES
tmux set-environment -gu TMUX_AGENTS_CODEX_HOMES
tmux set -g @tmux_agents_codex_homes "work=$tmp/option-home"
expect_spawn codex-project-option-profile codex work --name option-profile
check 'option profile reaches the launched agent' grep -Fq "HOME=$tmp/option-home " "$tmp/screen"
check 'resolved option profile map reaches child helpers' grep -Fq "HOMES=work=$tmp/option-home" "$tmp/screen"
TMUX_AGENTS_CODEX_HOMES="work=$tmp/env-home" expect_spawn codex-project-env-profile codex work --name env-profile
check 'environment profile wins and reaches the child' grep -Fq "HOME=$tmp/env-home HOMES=work=$tmp/env-home" "$tmp/screen"
tmux set-environment -g TMUX_AGENTS_CODEX_HOMES "work=$tmp/legacy-home"
expect_spawn codex-project-option-over-legacy codex work --name option-over-legacy
check 'option wins over legacy global environment' grep -Fq "HOME=$tmp/option-home " "$tmp/screen"
tmux set -gu @tmux_agents_codex_homes
expect_spawn codex-project-legacy-profile codex work --name legacy-profile
check 'legacy global environment remains a fallback' grep -Fq "HOME=$tmp/legacy-home " "$tmp/screen"
tmux set-environment -gu TMUX_AGENTS_CODEX_HOMES
[ "$fail" -eq 0 ] && echo "all $count passed" || echo 'some failed'
exit "$fail"
