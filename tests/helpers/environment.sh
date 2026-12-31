# shellcheck shell=bash
# Clear caller identity, launch forwarding and runtime overrides before test setup.
# Keep CI selectors/log paths and TMUX_LIST_BUDGET_* test controls intact.
# Enumerate names (not env output) so multiline values and new chain roles are safe.
while IFS= read -r _test_env_name; do
  case "$_test_env_name" in
    TMUX|TMUX_PANE|CODEX_THREAD_ID|CLAUDECODE|CODEX_HOME|CLAUDE_CONFIG_DIR|TMUX_AGENTS_*|TMUX_SPAWN_*|TMUX_ASK_*|TMUX_START_*|TMUX_CONNECT_*|TMUX_MAIN_SEQUENCE_*|TMUX_CHAIN_*)
      unset "$_test_env_name" ;;
  esac
done < <(compgen -v)
unset _test_env_name

# The binary is the only implementation (M151 T97w2); bin/ stubs exec it.
_test_root="$(cd "${BASH_SOURCE[0]%/*}/../.." && pwd)"
export TMUX_AGENTS_RS="$_test_root/rust/target/release/tmux-agents-rs"

# Use a short physical path (macOS resolves /tmp to /private/tmp). A nested
# suite gets its own directory, never the caller's default or named sockets.
_test_tmux="$(type -P tmux)" || exit 1
_test_parent=/tmp
case "$_test_tmux" in
  */ts.??????/tmux)
    _test_parent="${_test_tmux%/*}"
    _test_tmux="$_test_parent/real-tmux" ;;
esac
_test_dir="$(mktemp -d "$_test_parent/ts.XXXXXX")" || exit 1
_test_dir="$(cd "$_test_dir" && pwd -P)" || exit 1
export TMUX_TMPDIR="$_test_dir"
ln -s "$_test_tmux" "$_test_dir/real-tmux"
# Guard subprocesses too. Check global options only: capture-pane and
# wait-for both take a command-local -S with an unrelated meaning.
# Keep the physical root even when an allowlist symlinks this wrapper.
printf '#!/bin/sh\ndir="%s"\n' "$_test_dir" >"$_test_dir/tmux"
cat >>"$_test_dir/tmux" <<'GUARD'
abort() { echo "ABORT: non-private tmux socket ($dir)" >&2; exit 125; }
# Some fixtures intentionally clear the entire TMUX environment.
[ "${TMUX_TMPDIR-$dir}" = "$dir" ] || [ "$TMUX_TMPDIR" -ef "$dir" ] || abort
export TMUX_TMPDIR="$dir"
private_socket() {
  case "$1" in
    /*/tmux-*/*) ;;
    *) abort ;;
  esac
  parent=${1%/*}
  case "${parent##*/}" in tmux-*) ;; *) abort ;; esac
  [ "${parent%/*}" = "$dir" ] || [ "${parent%/*}" -ef "$dir" ] || abort
  case "$1" in */..|*/.|*/) abort ;; esac
  [ ! -L "$1" ] && [ ! -L "${1%/*}" ] || abort
}
check_socket() {
  socket=${TMUX-}
  while [ "$#" -gt 0 ]; do
    case "$1" in
      -L) case "${2-}" in ''|*/*|.|..) abort ;; esac; socket=; shift ;;
      -S) private_socket "${2-}"; socket=; shift ;;
      -f|-c|-T) shift ;;
      -C|-CC|-u|-2|-N|-D|-v|-V) ;;
      -*) abort ;;
      *) break ;;
    esac
    shift
  done
  [ -z "$socket" ] || private_socket "${socket%%,*}"
}
check_socket "$@"
exec "$dir/real-tmux" "$@"
GUARD
chmod +x "$_test_dir/tmux"
export PATH="$_test_dir:$_test_root/bin:$PATH"
unset _test_tmux _test_root _test_parent

# The runners own the whole tree, including nested suites. Keep any EXIT
# handler already installed by a standalone fixture.
if [ -z "$(trap -p EXIT)" ]; then trap 'rm -rf "$_test_dir"' EXIT; fi
