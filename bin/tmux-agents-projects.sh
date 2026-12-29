# shellcheck disable=SC2154,SC2088
# here is assigned by the launcher; quoted tildes are literal config syntax.
# Shared project launcher settings, records and socket selection.
projects_settings() {
  settings_get projects_socket TMUX_MAIN_SEQUENCE_SOCKET @tmux_agents_main_sequence_socket ''
  if [ -n "$projects_socket" ]; then
    # Resolve settings on the requested socket, never the caller's server.
    # Called by the sourcing launchers.
    # shellcheck disable=SC2329
    tmux() { command tmux -L "$projects_socket" "$@"; }
    if tmux has-session 2>/dev/null; then
      local socket
      socket="$(tmux display -p '#{socket_path}')"
      case "$socket" in ''|*/default) die 'unsafe named project socket' ;; esac
      export TMUX="$socket"
    fi
    settings_invalidate
  fi
  settings_get projects_session TMUX_MAIN_SEQUENCE_SESSION @tmux_agents_main_sequence_session main
  settings_get projects_override TMUX_MAIN_SEQUENCE_CONFIG @tmux_agents_projects_config ''
  settings_get projects_agent TMUX_MAIN_SEQUENCE_AGENT @tmux_agents_main_sequence_agent ''
  settings_get projects_scan TMUX_CHAIN_SCAN_ROOT @tmux_agents_chain_scan_root ''
  projects_write="${projects_override:-${XDG_CONFIG_HOME:-$HOME/.config}/tmux-agents/projects}"
  projects_read="$projects_write"
  if [ -z "$projects_override" ] && [ ! -e "$projects_read" ] && [ -f "$HOME/.config/tmux-main-sequence/projects" ]; then
    projects_read="$HOME/.config/tmux-main-sequence/projects"
  fi
}
projects_records() { "$here/tmux-agents-project-config" records "$projects_read" "$projects_write"; }
projects_canonical() {
  local path="$1"
  case "$path" in '~') path="$HOME" ;; '~/'*) path="$HOME/${path#\~/}" ;; esac
  (CDPATH='' cd -- "$path" 2>/dev/null && pwd -P)
}
projects_start_chain() {
  local dir="$1" target="$2" name="$3" resume="$4" socket_path socket_pane pane
  local args=(start chain "$dir" --new-window) window_args=(-P -F '#{pane_id}')
  [ -z "$target" ] || args+=(--target "$target")
  [ -z "$name" ] || args+=(--name "$name")
  [ -z "$resume" ] || args+=(--main-resume "$resume")
  if [ -n "$projects_agent" ]; then
    if [ -n "$resume" ]; then printf 'warning: resume is unsupported for a custom main-sequence agent command; starting fresh\n' >&2; fi
    if [ -z "$target" ]; then target="$(tmux display -p '#{session_id}'):"; else window_args+=(-d); fi
    case "$target" in *:*) ;; *) target="$target:" ;; esac
    [ -n "$name" ] || name="${dir##*/}"
    pane="$(tmux new-window "${window_args[@]}" -t "$target" -n "${name:-root}" -c "$dir" "$projects_agent")" || return
    tmux set-option -w -t "$pane" automatic-rename off
    tmux set-option -w -t "$pane" allow-rename off
    printf '%s\n' "$pane"
  elif [ -n "$projects_socket" ]; then
    tmux has-session || return 1
    socket_path="$(tmux display -p '#{socket_path}')" || return 1
    case "$socket_path" in ''|*/default) die 'unsafe named project socket' ;; esac
    socket_pane="$(tmux display -p '#{pane_id}')" || return 1
    TMUX="$socket_path" TMUX_PANE="$socket_pane" FROM_PANE="$socket_pane" "$here/tmux-agents" "${args[@]}"
  else
    "$here/tmux-agents" "${args[@]}"
  fi
}

# One quoting boundary for tmux's shell-command strings (also supports fish).
projects_quote() {
  local value escape="'\\''"
  for value in "$@"; do printf "'%s' " "${value//\'/$escape}"; done
}
# Hooks live in the global array, never a session array: a session-level value
# makes tmux stop consulting the user's own global hooks for that session.
# The sync command filters by session itself (see tmux-agents-project-sync --hook).
projects_hook_names='window-linked window-unlinked window-renamed session-window-changed client-session-changed after-new-window'
# An emptied session array still hides the global one, so drop the whole hook
# when nothing of the user's is left in it.
projects_unhook() {
  local target="$1" hook="$2"
  tmux set-hook -u -t "$target" "${hook}[46]" 2>/dev/null || return 0
  if ! tmux show-hooks -t "$target" 2>/dev/null | grep -q "^$hook\\["; then tmux set-hook -u -t "$target" "$hook" 2>/dev/null || true; fi
}
projects_hooks() {
  local target="${1:-}" hook command
  command="$(projects_quote env "HOME=$HOME" "XDG_STATE_HOME=${XDG_STATE_HOME:-$HOME/.local/state}" "TMUX=$(tmux display -p '#{socket_path}')" "$here/tmux-agents-project-sync" --hook)"
  for hook in $projects_hook_names; do
    # Drop the legacy session-level entry so the session sees global hooks again.
    [ -z "$target" ] || projects_unhook "$target" "$hook"
    tmux set-hook -g "${hook}[46]" "run-shell -b $(projects_quote "$command '#{session_id}' >/dev/null 2>&1")"
  done
}
projects_enable() {
  local owner="$1" id group name pane
  tmux set-option -t "$owner" @main_sequence_read "$projects_read"
  tmux set-option -t "$owner" @main_sequence_write "$projects_write"
  while IFS='|' read -r id name group; do
    if [ "$id" = "$owner" ] || [ "$group" = "$projects_session" ]; then projects_hooks "$id" "$owner"; fi
  done < <(tmux list-sessions -F '#{session_id}|#{session_name}|#{session_group}')
  while IFS= read -r pane; do
    tmux set-option -w -t "$pane" @main_sequence_owner "$owner"
  done < <(tmux list-windows -t "$owner" -F '#{pane_id}')
}
projects_start_main() {
  local dir="$1" target="$2" name="$3" resume="$4" owner="$5" named="${6:-0}" pane board gate command shell main_kind
  local args=("$here/tmux-agents" start main)
  # Only an explicit name= row names the agent; otherwise start main derives <project>-main.
  if [ "$named" = 1 ]; then args+=(--name "$name"); fi
  # The resolver and adapter helpers assign/read these dynamically scoped locals.
  # shellcheck disable=SC2034
  local chain_main chain_main_args chain_main_source codex_homes chain_main_override=''
  if [ -n "$resume" ]; then
    # start main uses the legacy role resolver even inside a named chain.
    # Keep the resolved account map for adapter detection, with role values local.
    chain_roles_resolve main
    main_kind="$chain_main"
    if [ "$main_kind" != claude ] && full_agent_kind "$main_kind"; then
      args+=(-- resume "$resume")
    else args+=(-- --resume "$resume"); fi
  fi
  gate="main-sequence-$$-$RANDOM"
  shell="$(tmux show-option -gv default-shell)"
  command="$(projects_quote env "HOME=$HOME" "PATH=$PATH" "TMUX_SPAWN_BIN=${TMUX_SPAWN_BIN:-}" "XDG_STATE_HOME=${XDG_STATE_HOME:-$HOME/.local/state}" "TMUX_AGENTS_CHAIN_MAIN=${TMUX_AGENTS_CHAIN_MAIN:-}" "CODEX_HOME=${CODEX_HOME:-$HOME/.codex}" "CLAUDE_CONFIG_DIR=${CLAUDE_CONFIG_DIR:-$HOME/.claude}" "TMUX_AGENTS_CODEX_HOMES=${TMUX_AGENTS_CODEX_HOMES:-}" "${args[@]}")"
  # Use /bin/sh for control flow even when the user's default shell is fish.
  command="tmux wait-for '$gate'; $command; exec $(projects_quote "$shell")"
  pane="$(tmux new-window -d -t "$target" -n "$name" -c "$dir" -P -F '#{pane_id}' /bin/sh -c "$command")"
  tmux set-option -w -t "$pane" automatic-rename off
  tmux set-option -w -t "$pane" allow-rename off
  tmux set-option -w -t "$pane" @main_sequence_owner "$owner"
  tmux set-option -w -t "$pane" @main_sequence_pane "$pane"
  tmux set-option -w -t "$pane" @main_sequence_shell 0
  tmux set-option -w -t "$pane" @main_sequence_resume "$resume"
  board="$(tmux split-window -h -d -t "$pane" -c "$dir" -P -F '#{pane_id}' env "XDG_STATE_HOME=${XDG_STATE_HOME:-$HOME/.local/state}" "$here/tmux-agents" board --watch)"
  tmux split-window -v -d -t "$board" -c "$dir"
  tmux select-pane -t "$pane"
  tmux wait-for -S "$gate"
  printf '%s\n' "$pane"
}
projects_services() {
  local owner="$1" port startup command module_argv
  [ "$(tmux show-option -qv -t "$owner" @main_sequence_services)" != 1 ] || return 0
  settings_get port TMUX_AGENTS_BOARD_PORT @tmux_agents_board_port 8765
  settings_get startup TMUX_MAIN_SEQUENCE_STARTUP @tmux_agents_main_sequence_startup ''
  [[ "$port" =~ ^[0-9]+$ ]] && [ "$port" -le 65535 ] || die 'board port must be between 0 and 65535'
  tmux set-option -t "$owner" @main_sequence_services 1
  _agents_argv board-serve
  command="$(projects_quote env "HOME=$HOME" "XDG_STATE_HOME=${XDG_STATE_HOME:-$HOME/.local/state}" "TMUX=$(tmux display -p '#{socket_path}')" "${module_argv[@]}" "$port" --ensure --session "$owner")"
  tmux run-shell -b "$command"
  [ -z "$startup" ] || tmux run-shell -b "$startup"
}
