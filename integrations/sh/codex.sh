# tmux-agents: a codex wrapper for bash and zsh. Source it from ~/.bashrc or
# ~/.zshrc. Inside tmux it pins this pane's identity, because Codex runs
# shell commands in a shared daemon that keeps the environment of
# whichever pane started it. For an extra account (a TMUX_AGENTS_CODEX_HOMES
# profile such as work=$HOME/.codex-work), define one like:
#   codex-work() {
#     CODEX_HOME="$HOME/.codex-work" __codex_tmux_launch work "$@"
#   }

__codex_tmux_pins() {
  [ -n "${TMUX_PANE:-}" ] || return 0
  command tmux-agents --codex-pins "${1:-codex}"
}

__codex_tmux_launch() (
  unset TMUX_AGENTS_ID TMUX_AGENTS_PINNED CLAUDECODE
  local kind="$1" pins arg
  shift
  if ! pins="$(__codex_tmux_pins "$kind")"; then
    printf '%s\n' 'tmux-agents: cannot pin this pane, launching Codex unpinned. Pass --from ME.' >&2
    pins=''
  fi
  local -a args
  args=()
  if [ -n "$pins" ]; then
    while IFS= read -r arg; do args+=("$arg"); done <<< "$pins"
  fi
  command codex ${args[@]+"${args[@]}"} "$@"
)

codex() {
  __codex_tmux_launch codex "$@"
}
