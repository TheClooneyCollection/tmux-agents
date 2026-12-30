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

# The binary is the only implementation (M151 T97w2); suites still branch on
# TMUX_AGENTS_IMPL until their bash halves go (T97x). bin/ stubs exec it.
_test_root="$(cd "${BASH_SOURCE[0]%/*}/../.." && pwd)"
export TMUX_AGENTS_IMPL=rust
export TMUX_AGENTS_RS="$_test_root/rust/target/release/tmux-agents-rs"
unset _test_root
