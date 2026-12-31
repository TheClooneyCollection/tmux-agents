#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../rust"
# Tests never reach the user's tmux server; see ci/rust-test-runner.sh.
unset TMUX TMUX_PANE
# The rest of the script (build scripts included) gets a fresh short
# TMUX_TMPDIR too: the macOS socket path limit is 104 bytes.
TMUX_TMPDIR=$(mktemp -d /tmp/ta.XXXXXX)
export TMUX_TMPDIR
trap 'rm -rf "$TMUX_TMPDIR"' EXIT
# Registry packages (those with a source) stay within the approved set:
# docs/decisions/2026-12-29-rust-port.md, plus what those crates pull in.
approved='libc|clap|clap_builder|clap_lex|clap_complete|clap_mangen|anstyle|roff|strsim'
approved+='|sha2|digest|block-buffer|crypto-common|hybrid-array|typenum|cpufeatures|cfg-if'
approved+='|tempfile|fastrand|getrandom|once_cell|rustix|bitflags|errno|linux-raw-sys'
approved+='|r-efi|windows-sys|windows-link'
approved+='|pulldown-cmark|pulldown-cmark-escape|memchr|unicase|unicode-width'
approved+='|serde|serde_core|serde_derive|serde_json|itoa|memchr|zmij|proc-macro2|quote|syn|unicode-ident'
approved+='|tiny_http|ascii|chunked_transfer|httpdate'
extra=$(awk '/^name = /{n=$3} /^source = /{gsub(/"/,"",n); print n}' Cargo.lock | grep -vxE "$approved" || :)
if [ -n "$extra" ]; then
  echo "ci/rust.sh: unapproved dependencies in Cargo.lock: $extra" >&2
  exit 1
fi
python3 ../ci/test_rust_sizes.py
cargo fmt --check
# Long functions are held by the size baseline below, not by -D warnings.
# Once as released, once with the test units the suites drive.
cargo clippy --locked --all-targets -- -D warnings -A clippy::too_many_lines
cargo clippy --locked --all-targets --features test-units -- -D warnings -A clippy::too_many_lines
cargo clippy --locked --workspace --lib --bins --features test-units --message-format=json -- -W clippy::too_many_lines \
  | python3 ../ci/rust_sizes.py check
cargo test --locked --features test-units
cargo build --locked --release --features test-units
