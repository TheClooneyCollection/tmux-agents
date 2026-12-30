# Clear caller identity, launch forwarding and runtime overrides before test setup.
# Keep CI selectors/log paths and TMUX_LIST_BUDGET_* test controls intact.
# Enumerate names (not env output) so multiline values and new chain roles are safe.
while IFS= read -r _test_env_name; do
  case "$_test_env_name" in
    TMUX_AGENTS_IMPL|TMUX_AGENTS_RUST_LEG) continue ;;
    TMUX_AGENTS_RUST_TRACE) if [ "${TMUX_AGENTS_IMPL:-}" != rust ]; then unset TMUX_AGENTS_RUST_TRACE; fi ;;
    TMUX|TMUX_PANE|CODEX_THREAD_ID|CLAUDECODE|CODEX_HOME|CLAUDE_CONFIG_DIR|TMUX_AGENTS_*|TMUX_SPAWN_*|TMUX_ASK_*|TMUX_START_*|TMUX_CONNECT_*|TMUX_MAIN_SEQUENCE_*|TMUX_CHAIN_*)
      unset "$_test_env_name" ;;
  esac
done < <(compgen -v)
unset _test_env_name

if [ "${TMUX_AGENTS_IMPL:-}" = rust ]; then
  _test_root="$(cd "${BASH_SOURCE[0]%/*}/../.." && pwd)"
  # A leg can select fewer units, as ci/suites.sh does for the fused list units.
  export TMUX_AGENTS_RUST="${TMUX_AGENTS_RUST_LEG:-all}" TMUX_AGENTS_RUST_STRICT=1
  export TMUX_AGENTS_RS="$_test_root/rust/target/release/tmux-agents-rs"
  export TMUX_AGENTS_RUST_TRACE="${TMUX_AGENTS_RUST_TRACE:-${TMPDIR:-/tmp}/tmux-agents-rust-$$.trace}"
  unset _test_root
elif [ "${TMUX_AGENTS_IMPL:-}" = bash ]; then
  export TMUX_AGENTS_RUST=none
fi
