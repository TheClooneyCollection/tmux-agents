#!/usr/bin/env bash
# Isolated installation, safe force migration, and Codex home resolution.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
sock="tmux-install-$$"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-install.XXXXXX")"
. "$here/tests/helpers/cleanup.sh"
cleanup() { cleanup_test_server || return; rm -rf "$tmp"; }
trap cleanup EXIT
. "$here/tests/helpers/environment.sh"
export HOME="$tmp/home" CODEX_HOME="$tmp/home/selected home" BIN_DIR="$tmp/home/bin"
export XDG_STATE_HOME="$tmp/state" XDG_CONFIG_HOME="$tmp/home/.config"
mkdir -p "$HOME/.codex" "$CODEX_HOME" "$tmp/stubs"
real_tmux="$(command -v tmux)"
base_path="$PATH"
printf '#!/bin/sh\nexit 1\n' >"$tmp/stubs/tmux"
chmod +x "$tmp/stubs/tmux"
export PATH="$tmp/stubs:$PATH"
count=0 failures=0
check() { local label="$1"; shift; count=$((count+1)); if "$@"; then echo "ok    $label"; else echo "FAIL  $label"; failures=$((failures+1)); fi; }
contains() { grep -Fq -- "$2" "$1"; }
install() { /bin/bash "$here/install.sh" --home "$HOME" "$@" >"$tmp/output" 2>&1; }
all_skills() {
  local skill
  for skill in "$here"/skills/*; do
    [ -f "$skill/SKILL.md" ] || continue
    [ -L "$1/$(basename "$skill")" ] || return 1
    [ "$(readlink "$1/$(basename "$skill")")" = "$skill" ] || return 1
  done
}
mkdir -p "$BIN_DIR"
ln -s "$here/bin/tmux-agents-helper-usage.pl" "$BIN_DIR/tmux-agents-helper-usage.pl"
ln -s "$here/bin/tmux-agents-records.awk" "$BIN_DIR/tmux-agents-records.awk"
ln -s "$here/bin/tmux-agents-board.pl" "$BIN_DIR/tmux-agents-board.pl"
ln -s "$here/bin/tmux-agents-board-git.pl" "$BIN_DIR/tmux-agents-board-git.pl"
ln -s "$here/bin/tmux-agents-codex-startup.sh" "$BIN_DIR/tmux-agents-codex-startup.sh"
# The bash, Python and awk files that older installs linked (M151 T97w2).
removed_bin="impl.sh lib.sh notes-lib.sh turn-state.sh tmux_agents_messages.txt tmux_terminal.py tmux_agents_ask.py tmux_agents_board.py tmux_agents_board_git.py tmux_agents_config.py tmux_agents_core.py tmux_agents_list.py tmux_agents_mission.py tmux-agents-board-serve.py tmux-agents-chain-profile.sh tmux-agents-chain-resume.sh tmux-agents-list.awk tmux-agents-projects.sh"
for f in $removed_bin; do ln -s "$here/bin/$f" "$BIN_DIR/$f"; done
binary="$here/rust/target/release/tmux-agents-rs"
legacy="$HOME/.local/share/tmux-agents/bin"
mkdir -p "$legacy"
touch "$legacy/tmux-live"
ln -s "$legacy/tmux-live" "$BIN_DIR/tmux-live"
ln -s "$here/bin/tmux-obsolete" "$BIN_DIR/tmux-obsolete"
ln -s ../.local/share/tmux-agents/bin/tmux-old "$BIN_DIR/tmux-old"
ln -s "$legacy/tmux-old" "$BIN_DIR/tmux-alias"
ln -s "$tmp/foreign/bin/tmux-other" "$BIN_DIR/tmux-other"
install --dry-run
check 'dry run preserves stale link' test -L "$BIN_DIR/tmux-old"
install
check 'drops stale checkout command' test ! -L "$BIN_DIR/tmux-obsolete"
check 'drops stale relative install command' test ! -L "$BIN_DIR/tmux-old"
for name in tmux-live tmux-alias tmux-other; do
  check "preserves $name" test -L "$BIN_DIR/$name"
done
check 'install hint uses current chain role flags' contains "$tmp/output" 'tmux-agents start chain [DIR] [--new-window] [--main AGENT] [--interface AGENT] [--worker AGENT]'
check 'retired mission helper link removed' test ! -L "$BIN_DIR/tmux-agents-helper-usage.pl"
check 'retired records link removed' test ! -L "$BIN_DIR/tmux-agents-records.awk"
check 'retired board link removed' test ! -L "$BIN_DIR/tmux-agents-board.pl"
check 'retired board-git link removed' test ! -L "$BIN_DIR/tmux-agents-board-git.pl"
for f in $removed_bin; do check "removed $f link retired" test ! -L "$BIN_DIR/$f"; done
all_names() {
  local name
  while IFS= read -r name; do
    [ "$BIN_DIR/$name" -ef "$binary" ] || return 1
  done < <("$binary" --names)
}
check 'every command name links the binary' all_names
check 'binary linked by its own name' test "$BIN_DIR/tmux-agents-rs" -ef "$binary"
check 'installed mission command runs' test "$("$BIN_DIR/tmux-agents" mission add Example --from test)" = M1
check 'retired observer link removed' test ! -L "$BIN_DIR/tmux-agents-codex-startup.sh"
check 'install hint shows how to inspect all role arguments' contains "$tmp/output" 'tmux-agents chain-config --args --sources'
check 'fresh Claude links every skill' all_skills "$HOME/.claude/skills"
check 'fresh default Codex links every skill' all_skills "$HOME/.codex/skills"
check 'selected home with spaces links every skill' all_skills "$CODEX_HOME/skills"
check 'Shared startup observer linked' test -x "$BIN_DIR/tmux-agents-startup.sh"
check 'tmux-read command linked' test -x "$BIN_DIR/tmux-read"
check 'tmux-notes command linked' test -x "$BIN_DIR/tmux-notes"
check 'tmux-read rules installed' contains "$CODEX_HOME/rules/tmux-agents.rules" '["tmux-read"]'
check 'Claude permits tmux-read' contains "$here/integrations/claude/settings.json" 'Bash(tmux-read:*)'
check 'rules are real files' test ! -L "$CODEX_HOME/rules/tmux-agents.rules"
check 'installed rules allow exact chain query' contains "$CODEX_HOME/rules/tmux-agents.rules" '["tmux-agents", "chain-config"]'
for rules_home in "$HOME/.codex" "$CODEX_HOME"; do
  check 'installed rules allow owned shell creation' contains "$rules_home/rules/tmux-agents.rules" 'prefix_rule(pattern=["tmux-shell", "--from"], decision="allow")'
done
check 'rules content copied' cmp -s "$here/integrations/codex/tmux-agents.rules" "$CODEX_HOME/rules/tmux-agents.rules"
rm "$HOME/.codex/skills/tmux-agents"
ln -s "$HOME/missing" "$HOME/.codex/skills/tmux-agents"
install
check 'broken link repaired' all_skills "$HOME/.codex/skills"
# Links that already resolve to the install, e.g. relative ones kept in
# dotfiles, stay untouched; links to anything else are replaced.
mkdir -p "$tmp/elsewhere/agent-chain"
ln -sfn "$(cd "$here/skills/tmux-agents" && pwd -P)" "$tmp/via"
ln -sfn "../../../via" "$HOME/.claude/skills/tmux-agents"
rel_bin="$(readlink "$BIN_DIR/tmux-ask")"
ln -sfn "$tmp/via/../../rust/target/release/tmux-agents-rs" "$BIN_DIR/tmux-ask"
ln -sfn "$tmp/elsewhere/agent-chain" "$HOME/.claude/skills/agent-chain"
install
check 'resolving skill link kept' test "$(readlink "$HOME/.claude/skills/tmux-agents")" = ../../../via
check 'resolving command link kept' test "$(readlink "$BIN_DIR/tmux-ask")" = "$tmp/via/../../rust/target/release/tmux-agents-rs"
check 'kept link reported' contains "$tmp/output" "kept $HOME/.claude/skills/tmux-agents"
check 'link to another target replaced' test "$(readlink "$HOME/.claude/skills/agent-chain")" = "$here/skills/agent-chain"
ln -sfn "$rel_bin" "$BIN_DIR/tmux-ask"
ln -sfn "$here/skills/tmux-agents" "$HOME/.claude/skills/tmux-agents"
rm "$CODEX_HOME/rules/tmux-agents.rules"
printf 'preserve target\n' >"$tmp/old-rules"
ln -s "$tmp/old-rules" "$CODEX_HOME/rules/tmux-agents.rules"
install
check 'old rules symlink becomes real file' test ! -L "$CODEX_HOME/rules/tmux-agents.rules"
check 'old rules target preserved' contains "$tmp/old-rules" 'preserve target'
dest="$HOME/.claude/skills/tmux-agents"
rm "$dest"
mkdir "$dest"
printf 'original directory\n' >"$dest/SKILL.md"
file="$BIN_DIR/tmux-ask"
rm "$file"
printf 'original file\n' >"$file"
install
check 'without force real directory preserved' test ! -L "$dest"
check 'without force real file preserved' contains "$file" 'original file'
install --force --dry-run
check 'dry run shows backup move' contains "$tmp/output" "would: mv $dest $dest.bak."
check 'dry run shows subsequent link' contains "$tmp/output" "would: ln -sfn $here/skills/tmux-agents $dest"
check 'dry run directory unchanged' contains "$dest/SKILL.md" 'original directory'
check 'dry run file unchanged' contains "$file" 'original file'
check 'dry run no backups' test "$(find "$HOME" "$BIN_DIR" -name '*.bak.*' | wc -l | tr -d ' ')" = 0
install --force
check 'force directory now link' test -L "$dest"
check 'force file now link' test -L "$file"
check 'directory backup retained' contains "$dest".bak.*/SKILL.md 'original directory'
check 'file backup retained' contains "$file".bak.* 'original file'
# Freeze time to exercise exact backup-name collisions without sleeps.
printf '#!/bin/sh\nprintf "20261004010203\\n"\n' >"$tmp/stubs/date"
chmod +x "$tmp/stubs/date"
rm "$file"
printf 'new original\n' >"$file"
printf 'old backup\n' >"$file.bak.20261004010203"
if install --force; then check 'backup collision fails' false; else check 'backup collision fails' true; fi
check 'collision keeps original' contains "$file" 'new original'
check 'collision keeps existing backup' contains "$file.bak.20261004010203" 'old backup'
rm "$file"
# A checkout under HOME should produce portable links without changing correct
# existing links. Exercise the installer, not its internal link helper.
internal_home="$tmp/portable home"
checkout="$internal_home/.local/share/tmux-agents"
mkdir -p "$checkout" "$internal_home/.codex" "$internal_home/selected home"
internal_home="$(cd "$internal_home" && pwd)"
checkout="$(cd "$checkout" && pwd)"
cp -R "$here/bin" "$here/skills" "$here/integrations" "$checkout/"
cp "$here/install.sh" "$checkout/"
# The copied checkout has no build: the install stops before writing links.
rust_bin="$checkout/rust/target/release/tmux-agents-rs"
if HOME="$internal_home" CODEX_HOME="$internal_home/selected home" BIN_DIR="$internal_home" \
  /bin/bash "$checkout/install.sh" --home "$internal_home" >"$tmp/internal-output" 2>&1; then
  check 'absent Rust build refused' false
else
  check 'absent Rust build refused' true
fi
check 'refusal says the binary is required' contains "$tmp/internal-output" 'tmux-agents-rs is required. Install Rust (https://rustup.rs) and rerun,'
check 'refusal writes no links' test ! -e "$internal_home/tmux-ask" -a ! -e "$internal_home/.claude"
mkdir -p "${rust_bin%/*}"
cp "$binary" "$rust_bin"
# A command link from before the Rust release still runs after a pull: the
# bin/ stub execs the binary linked beside it (D3, removed next release).
mkdir "$internal_home/legacy"
ln -s ../.local/share/tmux-agents/bin/tmux-agents "$internal_home/legacy/tmux-agents"
ln -s ../.local/share/tmux-agents/rust/target/release/tmux-agents-rs "$internal_home/legacy/tmux-agents-rs"
env -u TMUX_AGENTS_RS "$internal_home/legacy/tmux-agents" rust status >"$tmp/legacy-output"
check 'legacy link runs the binary through its stub' contains "$tmp/legacy-output" 'the bash implementation was removed'
# A newly bundled skill is discovered without changing the installer; ordinary
# supporting directories under skills are not installed as skills.
mkdir "$checkout/skills/new-bundled-skill" "$checkout/skills/support-files"
printf '%s\n' '---' 'name: new-bundled-skill' 'description: Installation fixture.' '---' > "$checkout/skills/new-bundled-skill/SKILL.md"
internal_install() {
  HOME="${1:-$internal_home}" CODEX_HOME="$internal_home/selected home" BIN_DIR="$internal_home" \
    /bin/bash "$checkout/install.sh" --home "${1:-$internal_home}" >"$tmp/internal-output" 2>&1
}
internal_install "$internal_home/"
check 'new bundled skill gets a Claude link' test -L "$internal_home/.claude/skills/new-bundled-skill"
check 'new Claude skill resolves to bundled source' test "$internal_home/.claude/skills/new-bundled-skill" -ef "$checkout/skills/new-bundled-skill"
check 'directory without SKILL.md is not linked for Claude' test ! -e "$internal_home/.claude/skills/support-files"
for skill_home in .claude .codex 'selected home'; do
  skill_link="$internal_home/$skill_home/skills/tmux-agents"
  check "fresh $skill_home skill uses relative target" test "$(readlink "$skill_link")" = ../../.local/share/tmux-agents/skills/tmux-agents
  check "fresh $skill_home skill resolves to checkout" test "$skill_link" -ef "$checkout/skills/tmux-agents"
done
check 'link directly under HOME uses relative target' test "$(readlink "$internal_home/tmux-ask")" = .local/share/tmux-agents/rust/target/release/tmux-agents-rs
check 'link directly under HOME resolves' test "$internal_home/tmux-ask" -ef "$rust_bin"
# Retired links produced by earlier HOME-local installs are relative and now
# dangling, so -ef cannot recognize them after the source has been removed.
ln -s .local/share/tmux-agents/bin/tmux-clear-context "$internal_home/tmux-clear-context"
for skill_home in .claude .codex 'selected home'; do
  ln -s ../../.local/share/tmux-agents/skills/chain-reset "$internal_home/$skill_home/skills/chain-reset"
done
internal_install
check 'retired relative command removed' test ! -L "$internal_home/tmux-clear-context"
for skill_home in .claude .codex 'selected home'; do
  check "retired relative $skill_home skill removed" test ! -L "$internal_home/$skill_home/skills/chain-reset"
done
# Replace one correct relative link with a correct absolute one, and one with
# a broken link. A second install preserves the former and repairs the latter.
ln -sfn "$checkout/skills/agent-chain" "$internal_home/.codex/skills/agent-chain"
ln -sfn "$HOME/missing" "$internal_home/.codex/skills/tmux-agents-setup"
internal_install
check 'existing relative skill target kept' test "$(readlink "$internal_home/.codex/skills/tmux-agents")" = ../../.local/share/tmux-agents/skills/tmux-agents
check 'existing relative skill reported kept' contains "$tmp/internal-output" "kept $internal_home/.codex/skills/tmux-agents"
check 'existing absolute skill target kept' test "$(readlink "$internal_home/.codex/skills/agent-chain")" = "$checkout/skills/agent-chain"
check 'existing absolute skill reported kept' contains "$tmp/internal-output" "kept $internal_home/.codex/skills/agent-chain"
check 'wrong HOME-internal link replaced with relative target' test "$(readlink "$internal_home/.codex/skills/tmux-agents-setup")" = ../../.local/share/tmux-agents/skills/tmux-agents-setup
check 'repaired relative skill resolves' test "$internal_home/.codex/skills/tmux-agents-setup" -ef "$checkout/skills/tmux-agents-setup"
check 'target outside HOME stays absolute' test "$(readlink "$HOME/.codex/skills/tmux-agents")" = "$here/skills/tmux-agents"
check 'checkout build linked' test "$internal_home/tmux-agents-rs" -ef "$rust_bin"
preview="$tmp/preview"
BIN_DIR="$tmp/external-bin" /bin/bash "$checkout/install.sh" --home "$preview" --dry-run >"$tmp/preview-output" 2>&1
check 'dry run lists Rust link' contains "$tmp/preview-output" "$preview/.local/bin/tmux-agents-rs"
check 'dry run leaves preview home absent' test ! -e "$preview"
# An inherited bin outside HOME is ignored by sandbox installation.
HOME="$internal_home" CODEX_HOME="$internal_home/.codex" BIN_DIR="$tmp/external-bin" \
  /bin/bash "$checkout/install.sh" --home "$internal_home" >"$tmp/internal-output" 2>&1
check 'sandbox links Rust executable' test -L "$internal_home/.local/bin/tmux-agents-rs"
check 'Rust link resolves to local build' test "$internal_home/.local/bin/tmux-agents-rs" -ef "$rust_bin"
check 'outside bin ignored' test ! -e "$tmp/external-bin"
# A release install fetches its archive, served here from a file URL; the
# copied checkout has no build, and cargo is a stub that records its call.
rm -rf "$checkout/rust"
mkdir -p "$checkout/rust" "$tmp/release/v9.9.9" "$tmp/pkg"
: >"$checkout/rust/Cargo.toml"
fetch_install() {
  local home="$1" url="$2" cargo="$3"; shift 3
  TMUX_AGENTS_RELEASE=v9.9.9 TMUX_AGENTS_RELEASE_URL="$url" CARGO="$cargo" XDG_DATA_HOME="$home/data" \
    /bin/bash "$checkout/install.sh" --home "$home" "$@" >"$tmp/fetch-output" 2>&1
}
fetch_install "$tmp/fetch-dry" "file://$tmp/release" "$tmp/no-cargo" --dry-run
archive="$(sed -n "s|^would: download file://$tmp/release/v9.9.9/||p" "$tmp/fetch-output")"
check 'dry run names the archive for this platform' test -n "$archive"
check 'dry run names the installed binary' contains "$tmp/fetch-output" "would: install $tmp/fetch-dry/data/tmux-agents-rs/v9.9.9/"
check 'fetch dry run writes nothing' test ! -e "$tmp/fetch-dry"
# shellcheck disable=SC2016
printf '#!/bin/sh\n[ "${1:-}" != --names ] || exec echo tmux-ask\necho prebuilt\n' >"$tmp/pkg/tmux-agents-rs"
chmod +x "$tmp/pkg/tmux-agents-rs"
tar -czf "$tmp/release/v9.9.9/$archive" -C "$tmp/pkg" tmux-agents-rs
sha256() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$@"; else shasum -a 256 "$@"; fi; }
(cd "$tmp/release/v9.9.9" && sha256 "$archive") >"$tmp/release/v9.9.9/SHA256SUMS"
fetch_install "$tmp/fetch-ok" "file://$tmp/release" "$tmp/no-cargo"
fetched="$tmp/fetch-ok/data/tmux-agents-rs/v9.9.9/${archive#tmux-agents-rs-v9.9.9-}"
fetched="${fetched%.tar.gz}/tmux-agents-rs"
check 'matching archive installed' contains "$tmp/fetch-output" "installed $fetched"
check 'command links the fetched binary' test "$tmp/fetch-ok/.local/bin/tmux-agents-rs" -ef "$fetched"
check 'fetched binary runs' test "$("$tmp/fetch-ok/.local/bin/tmux-agents-rs")" = prebuilt
fetch_install "$tmp/fetch-ok" "file://$tmp/offline" "$tmp/no-cargo"
check 'rerun keeps the fetched binary offline' contains "$tmp/fetch-output" "kept $tmp/fetch-ok/.local/bin/tmux-agents-rs"
check 'rerun downloads nothing' test -z "$(grep -F -e 'could not download' -e installed "$tmp/fetch-output")"
cp "$tmp/release/v9.9.9/SHA256SUMS" "$tmp/good-sums"
printf '%064d  %s\n' 0 "$archive" >"$tmp/release/v9.9.9/SHA256SUMS"
if fetch_install "$tmp/fetch-bad" "file://$tmp/release" "$tmp/no-cargo"; then check 'checksum mismatch refused' false; else check 'checksum mismatch refused' true; fi
check 'mismatch names the archive' contains "$tmp/fetch-output" "refusing install: $archive does not match its SHA-256"
check 'mismatch writes no binary' test ! -e "$tmp/fetch-bad/data"
check 'mismatch writes no links' test ! -e "$tmp/fetch-bad/.local" -a ! -e "$tmp/fetch-bad/.claude"
mv "$tmp/good-sums" "$tmp/release/v9.9.9/SHA256SUMS"
cat >"$tmp/cargo" <<EOF
#!/bin/sh
printf "%s\\n" "\$PWD \$*" >>"$tmp/cargo-calls"
mkdir -p target/release
printf '#!/bin/sh\n[ "\${1:-}" != --names ] || exec echo tmux-ask\necho built\n' >target/release/tmux-agents-rs
chmod +x target/release/tmux-agents-rs
EOF
chmod +x "$tmp/cargo"
fetch_install "$tmp/fetch-cargo" "file://$tmp/offline" "$tmp/cargo"
check 'no network falls back to cargo' test "$(cat "$tmp/cargo-calls")" = "$checkout/rust build --release --locked"
check 'fallback says why it builds' contains "$tmp/fetch-output" "could not download file://$tmp/offline/v9.9.9/$archive; building tmux-agents-rs"
check 'command links the source build' test "$tmp/fetch-cargo/.local/bin/tmux-agents-rs" -ef "$checkout/rust/target/release/tmux-agents-rs"
rm -rf "$checkout/rust/target"
if fetch_install "$tmp/fetch-none" "file://$tmp/offline" "$tmp/no-cargo"; then check 'no network and no cargo refused' false; else check 'no network and no cargo refused' true; fi
check 'no cargo gives a clear message' contains "$tmp/fetch-output" 'tmux-agents-rs is required. Install Rust (https://rustup.rs) and rerun,'
check 'no cargo writes no links' test ! -e "$tmp/fetch-none/.local/bin"
# Direct calls must not print, must keep settings cache, and work without tmux.
. "$here/tests/helpers/fixtures.sh"
result=''
resolve_codex_homes result >"$tmp/helper-output"
check 'unavailable tmux yields empty mapping' test -z "$result"
check 'helper has no stdout' test ! -s "$tmp/helper-output"
export TMUX_AGENTS_CODEX_HOMES="extra=$HOME/extra duplicate=$HOME/extra/ missing=$HOME/missing"
mkdir "$HOME/extra"
install
check 'environment mapping works without tmux' all_skills "$HOME/extra/skills"
check 'non-codex-prefix profile installs real rules' test ! -L "$HOME/extra/rules/tmux-agents.rules"
check 'non-codex-prefix profile gets query permission' contains "$HOME/extra/rules/tmux-agents.rules" '["tmux-agents", "chain-config"]'
check 'extra profile gets owned shell permission' contains "$HOME/extra/rules/tmux-agents.rules" 'prefix_rule(pattern=["tmux-shell", "--from"], decision="allow")'
check 'duplicate home reported once' test "$(grep -Fc "Codex home: $HOME/extra" "$tmp/output")" = 1
check 'missing home explicitly skipped' contains "$tmp/output" "skipped $HOME/missing: no such Codex home"
# Upgrade removes only this install's retired links in every discovered home.
retired_homes=("$HOME/.claude" "$HOME/.codex" "$CODEX_HOME" "$HOME/extra")
ln -s "$here/bin/tmux-clear-context" "$BIN_DIR/tmux-clear-context"
for retired_home in "${retired_homes[@]}"; do
  ln -s "$here/skills/chain-reset" "$retired_home/skills/chain-reset"
done
install --dry-run
check 'retirement dry run reports command removal' contains "$tmp/output" "would: rm $BIN_DIR/tmux-clear-context"
check 'retirement dry run preserves command link' test -L "$BIN_DIR/tmux-clear-context"
for retired_home in "${retired_homes[@]}"; do
  check "retirement dry run preserves $retired_home skill" test -L "$retired_home/skills/chain-reset"
done
install
check 'retired command link removed' test ! -L "$BIN_DIR/tmux-clear-context"
for retired_home in "${retired_homes[@]}"; do
  check "retired $retired_home skill removed" test ! -L "$retired_home/skills/chain-reset"
done
# Even --force must preserve user files and another checkout's retired links.
printf 'user executable\n' > "$BIN_DIR/tmux-clear-context"
mkdir "$HOME/.claude/skills/chain-reset"
printf 'user skill\n' > "$HOME/.claude/skills/chain-reset/SKILL.md"
mkdir -p "$tmp/other-install/bin" "$tmp/other-install/skills"
for retired_home in "$HOME/.codex" "$CODEX_HOME" "$HOME/extra"; do
  ln -s "$tmp/other-install/skills/chain-reset" "$retired_home/skills/chain-reset"
done
install --force
check 'retirement preserves user command' contains "$BIN_DIR/tmux-clear-context" 'user executable'
check 'retirement preserves user skill directory' contains "$HOME/.claude/skills/chain-reset/SKILL.md" 'user skill'
for retired_home in "$HOME/.codex" "$CODEX_HOME" "$HOME/extra"; do
  check "retirement preserves foreign $retired_home link" test "$(readlink "$retired_home/skills/chain-reset")" = "$tmp/other-install/skills/chain-reset"
done
rm "$BIN_DIR/tmux-clear-context"
ln -s "$tmp/other-install/bin/tmux-clear-context" "$BIN_DIR/tmux-clear-context"
install --force
check 'retirement preserves foreign command link' test "$(readlink "$BIN_DIR/tmux-clear-context")" = "$tmp/other-install/bin/tmux-clear-context"
unset TMUX_AGENTS_CODEX_HOMES
export PATH="$base_path"
"$real_tmux" -L "$sock" -f /dev/null new-session -d -s work -c "$tmp" /bin/cat
"$real_tmux" -L "$sock" set -g default-shell /bin/sh
"$real_tmux" -L "$sock" has-session || { echo 'ABORT: test server unavailable'; exit 1; }
S="$("$real_tmux" -L "$sock" display-message -p '#{socket_path}')"
case "$S" in ''|*/default) echo 'ABORT: unsafe test socket'; exit 1 ;; esac
export TMUX="$S,1,0" TMUX_PANE=%0
mkdir "$tmp/option" "$tmp/global" "$tmp/env"
tmux -L "$sock" set-environment -g TMUX_AGENTS_CODEX_HOMES "legacy=$tmp/global"
tmux -L "$sock" set -g @tmux_agents_codex_homes "option=$tmp/option"
_TMUX_SETTINGS_LOADED=0
result=''
resolve_codex_homes result
check 'option wins over global fallback' test "$result" = "option=$tmp/option"
TMUX_AGENTS_CODEX_HOMES="override=$tmp/env" resolve_codex_homes result
check 'environment wins over option' test "$result" = "override=$tmp/env"
TMUX_AGENTS_CODEX_HOMES='' resolve_codex_homes result
check 'empty environment falls through to option' test "$result" = "option=$tmp/option"
install
check 'sandbox ignores tmux option account' test ! -d "$tmp/option/skills"
check 'sandbox ignores tmux global account' test ! -d "$tmp/global/skills"
# Two helper calls keep the original option snapshot in the same shell.
_TMUX_SETTINGS_LOADED=0
first='' second=''
resolve_codex_homes first
tmux -L "$sock" set -g @tmux_agents_codex_homes 'changed=/unused'
resolve_codex_homes second
check 'helper keeps settings snapshot' test "$first" = "$second"
tmux -L "$sock" set -gu @tmux_agents_codex_homes
_TMUX_SETTINGS_LOADED=0
resolve_codex_homes result
check 'unset environment permits legacy global fallback' test "$result" = "legacy=$tmp/global"
tmux -L "$sock" set-environment -gu TMUX_AGENTS_CODEX_HOMES
install
check 'default home reported without map' contains "$tmp/output" "Codex home: $HOME/.codex"
printf '\n%s checks, %s failures\n' "$count" "$failures"
[ "$failures" -eq 0 ]
