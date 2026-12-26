# tmux-agents: a codex wrapper for bash and zsh. Source it from ~/.bashrc or
# ~/.zshrc. Inside tmux it pins this pane's identity, because Codex runs
# shell commands in a shared daemon that keeps the environment of
# whichever pane started it. For an extra account (a TMUX_AGENTS_CODEX_HOMES
# profile such as work=$HOME/.codex-work), define one like:
#   codex-work() {
#     local IFS='
# '
#     CODEX_HOME="$HOME/.codex-work" command codex $(__codex_tmux_pins work) "$@"
#   }

__codex_tmux_pins() {
  [ -n "${TMUX_PANE:-}" ] || return 0
  command tmux-agents --codex-pins "${1:-codex}"
}

codex() (
  unset TMUX_AGENTS_ID TMUX_AGENTS_PINNED CLAUDECODE
  local IFS='
'
  local pins arg
  pins="$(__codex_tmux_pins codex)" || return 1
  local -a args
  args=()
  if [ -n "$pins" ]; then
    while IFS= read -r arg; do args+=("$arg"); done <<< "$pins"
  fi
  command codex ${args[@]+"${args[@]}"} "$@"
)
