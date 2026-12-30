# Sourced before lib.sh, including on the pre-fzf path. Builtins only.
_rust_file="${XDG_CONFIG_HOME:-$HOME/.config}/tmux-agents/rust"
_rust_saved=
if [ -r "$_rust_file" ] && [ -f "$_rust_file" ]; then
  IFS= read -r _rust_saved <"$_rust_file" || :
fi
_rust_saved=${_rust_saved:-all}
_rust_units=${TMUX_AGENTS_RUST-$_rust_saved}
_impl_dir=${BASH_SOURCE[0]%/*}
case $_impl_dir in /*) ;; *) _impl_dir="$PWD/$_impl_dir" ;; esac
_rust_bin=${TMUX_AGENTS_RS:-$_impl_dir/tmux-agents-rs}

_rust_selected() {
  if [ "${TMUX_AGENTS_RUST_SKIP:-}" = 1 ]; then
    unset TMUX_AGENTS_RUST_SKIP
    return 1
  fi
  case " $_rust_units " in
    " all "|*" $1 "*) ;;
    *) return 1 ;;
  esac
  if [ -f "$_rust_bin" ] && [ -x "$_rust_bin" ]; then return 0; fi
  if [ "${TMUX_AGENTS_RUST_STRICT:-}" = 1 ]; then
    printf 'tmux-agents: %s requires executable %s\n' "$1" "$_rust_bin" >&2
    exit 1
  fi
  return 1
}

rust_switch() {
  if _rust_selected "$1"; then
    # A copied or renamed launcher must fall back to that exact script.
    TMUX_AGENTS_RUST_SCRIPT="$0" exec "$_rust_bin" "$@"
  fi
}

# Also used to pass an argv to Perl's deferred sweep and tmux's board server.
_agents_argv() {
  if _rust_selected "$1"; then
    module_argv=("$_rust_bin" "$1")
    return
  fi
  case $1 in
    render) module_argv=(awk -f "$_impl_dir/tmux-agents-list.awk") ;;
    board-serve) module_argv=(python3 "$_impl_dir/tmux-agents-board-serve.py") ;;
    mcp|run|attach) module_argv=(python3 -S "$_impl_dir/tmux-agents-$1") ;;
    ask-parse) module_argv=(python3 -S "$_impl_dir/tmux_agents_ask.py") ;;
    *) module_argv=(python3 -S "$_impl_dir/tmux_agents_$1.py") ;;
  esac
}

agents_module() {
  local replace=0 module_argv
  if [ "$1" = --exec ]; then replace=1; shift; fi
  _agents_argv "$1"
  if [ "${module_argv[0]}" = "$_rust_bin" ]; then local -x TMUX_AGENTS_RUST_DIR="$_impl_dir"; fi
  shift
  if [ "$replace" = 1 ]; then exec "${module_argv[@]}" "$@"; fi
  "${module_argv[@]}" "$@"
}

agents_rust() {
  local action=${1:-status} unit saved=$_rust_saved
  local units='core mission config board list render ask-parse work mcp run attach board-serve read peek peers rename disconnect role connect dismiss open notes report ask spawn start status ci shell shell-run shell-history chain chain-config chain-profile main-sequence project-sync board-ui agents'
  if [ "$#" -gt 0 ]; then shift; fi
  case $action:$# in
    status:0) ;;
    all:0|none:0) saved=$action ;;
    enable:0|disable:0) return 2 ;;
    enable:*|disable:*)
      case $saved in
        all) saved=$units ;;
        none) saved='' ;;
      esac
      for unit in "$@"; do
        if [[ ! $unit =~ ^[a-z-]+$ || " $units " != *" $unit "* ]]; then
          printf 'Unknown Rust unit: %s\n' "$unit" >&2
          return 2
        fi
        if [ "$action" = enable ]; then
          if [[ " $saved " != *" $unit "* ]]; then saved="${saved:+$saved }$unit"; fi
        else
          saved=" $saved "
          saved=${saved// "$unit" / }
          saved=${saved# }
          saved=${saved% }
        fi
      done
      saved=${saved:-none} ;;
    *) echo 'usage: tmux-agents rust status|enable UNIT...|disable UNIT...|all|none' >&2; return 2 ;;
  esac
  if [ "$action" != status ]; then
    mkdir -p "${_rust_file%/*}"
    printf '%s\n' "$saved" >"$_rust_file"
  fi
  printf 'configured: %s\nselected: %s\n' "$saved" "${TMUX_AGENTS_RUST-$saved}"
  if [ -x "$_rust_bin" ] && [ -f "$_rust_bin" ]; then
    printf 'ported:\n'
    "$_rust_bin" --ported
  else
    printf 'binary unavailable: %s\n' "$_rust_bin"
  fi
}
