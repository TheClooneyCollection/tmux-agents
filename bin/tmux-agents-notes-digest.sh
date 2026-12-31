#!/bin/sh
stub=$0
while [ -L "$stub" ]; do
  target=$(readlink "$stub") || exit 1
  case "$target" in
    /*) stub=$target ;;
    *) stub=${stub%/*}/$target ;;
  esac
done
binary=${TMUX_AGENTS_RS:-${stub%/*}/tmux-agents-rs}
if [ ! -x "$binary" ] && [ -z "${TMUX_AGENTS_RS:-}" ]; then
  for file in "${XDG_DATA_HOME:-$HOME/.local/share}/tmux-agents-rs"/*/*/tmux-agents-rs; do
    [ -f "$file" ] && [ -x "$file" ] && { [ ! -x "$binary" ] || [ "$file" -nt "$binary" ]; } && binary=$file
  done
fi
[ -x "$binary" ] || { echo 'tmux-agents: run install.sh' >&2; exit 1; }
exec "$binary" __unit notes-digest "$@"
