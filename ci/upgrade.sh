#!/usr/bin/env bash
# Offline v1.9.0 -> current checkout upgrade. Requires git tag v1.9.0, a
# release build in rust/target/release, tmux, bash 3.2+ and standard Unix
# tools. Never launches real agents.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
tmp="$(mktemp -d /tmp/tmux-ci-upgrade.XXXXXX)"
sock="tmux-ci-upgrade-$$"
# shellcheck source=tests/helpers/cleanup.sh
. "$here/tests/helpers/cleanup.sh"
cleanup() { cleanup_test_server || return; rm -rf "$tmp"; }
trap cleanup EXIT
unset TMUX TMUX_PANE TMUX_AGENTS_CODEX_HOMES TMUX_AGENTS_LIST_CLIENT
export HOME="$tmp/home" CODEX_HOME="$tmp/home/selected" BIN_DIR="$tmp/home/bin"
export XDG_STATE_HOME="$tmp/state" TMUX_AGENTS_CODEX_HOMES="extra=$tmp/home/extra"
checkout="$tmp/installation"
mkdir -p "$HOME/.codex" "$CODEX_HOME" "$tmp/home/extra" "$checkout" "$tmp/stubs"
fail() { echo "FAIL: $*" >&2; exit 1; }
# Archive the tag locally; do not checkout or mutate any developer worktree.
(cd "$here" && git archive v1.9.0) >"$tmp/old.tar"
tar -xf "$tmp/old.tar" -C "$checkout"
# Installation must not query the user's tmux server, even for settings.
printf '#!/bin/sh\nexit 1\n' >"$tmp/stubs/tmux"
chmod +x "$tmp/stubs/tmux"
env -i PATH="$tmp/stubs:$PATH" HOME="$HOME" CODEX_HOME="$CODEX_HOME" BIN_DIR="$BIN_DIR" TMUX_AGENTS_CODEX_HOMES="$TMUX_AGENTS_CODEX_HOMES" /bin/bash "$checkout/install.sh" >"$tmp/old.log" 2>&1 </dev/null
for dest in "$HOME/.claude/skills/tmux-agents" "$CODEX_HOME/skills/tmux-agents" "$tmp/home/extra/skills/tmux-agents"; do
  [ -L "$dest" ] && [ -f "$dest/SKILL.md" ] || fail "old install missing: $dest"
done
echo 'ok: v1.9.0 installed from local tag archive'
# Keep exactly the same installation path while replacing its contents.
(cd "$here" && tar -cf "$tmp/current.tar" bin skills integrations tmux install.sh)
rm -rf "$checkout"
mkdir "$checkout"
tar -xf "$tmp/current.tar" -C "$checkout"
# A source checkout builds its binary; copy this checkout's build instead.
binary="$checkout/rust/target/release/tmux-agents-rs"
mkdir -p "${binary%/*}"
cp "$here/rust/target/release/tmux-agents-rs" "$binary" || fail 'build rust/target/release first'
# Until reinstall the old command links reach the bin/ stubs, which exec the
# binary linked beside them. That link came after v1.9.0, with the first
# release that shipped the binary; link it as that install would have.
ln -s "$binary" "$BIN_DIR/tmux-agents-rs"
for dest in "$HOME/.claude/skills/tmux-agents" "$CODEX_HOME/skills/tmux-agents" "$tmp/home/extra/skills/tmux-agents"; do
  [ -L "$dest" ] && [ ! -e "$dest" ] || fail "expected old broken skill link: $dest"
done
echo 'ok: same-path upgrade reproduces broken legacy skill links'
tmux -L "$sock" -f /dev/null new-session -d -s work -c "$tmp" /bin/cat
tmux -L "$sock" set -g default-shell /bin/sh
tmux -L "$sock" has-session || fail 'test server unavailable'
S="$(tmux -L "$sock" display-message -p '#{socket_path}')"
case "$S" in ''|*/default) fail 'unsafe test socket' ;; esac
export TMUX="$S,1,0"
TMUX_PANE="$(tmux -L "$sock" list-panes -F '#{pane_id}')"
export TMUX_PANE
# Disable animation/background daemon. No agent sessions are created.
tmux -L "$sock" set -g @tmux_agents_chip_fps 1
"$BIN_DIR/tmux-agents" --chip-layout on >"$tmp/layout.out" 2>"$tmp/layout.err" </dev/null
for dest in "$HOME/.claude/skills/tmux-agents" "$CODEX_HOME/skills/tmux-agents" "$tmp/home/extra/skills/tmux-agents"; do
  grep -Fq "broken skill symlink: $dest;" "$tmp/layout.err" || fail "warning missing: $dest"
done
grep -Fq 'rerun install.sh from the installation checkout' "$tmp/layout.err" || fail 'repair instructions missing'
if grep -Fq 'broken skill symlink' "$tmp/layout.out"; then fail 'warning leaked to stdout'; fi
echo 'ok: isolated layout activation warns and explains repair'
# Until reinstall the bin dir has no impl.sh or notes-lib.sh link. tmux-notes
# came after v1.9.0; link it as a later pre-impl.sh install would have.
[ ! -e "$BIN_DIR/impl.sh" ] || fail 'old install already links impl.sh'
ln -s "$checkout/bin/tmux-notes" "$BIN_DIR/tmux-notes"
"$BIN_DIR/tmux-ask" --help >/dev/null </dev/null || fail 'tmux-ask before reinstall'
"$BIN_DIR/tmux-agent-report" --help >/dev/null </dev/null || fail 'tmux-agent-report before reinstall'
[ "$("$BIN_DIR/tmux-notes" --count </dev/null)" = 0 ] || fail 'tmux-notes --count before reinstall'
echo 'ok: entry points run through their own links before reinstall'
/bin/bash "$checkout/install.sh" --home "$HOME" >"$tmp/new.log" 2>&1 </dev/null
for dest in "$HOME/.claude/skills" "$HOME/.codex/skills" "$CODEX_HOME/skills" "$tmp/home/extra/skills"; do
  for skill in tmux-agents tmux-agents-setup tmux-agents-perf agent-chain; do
    [ -L "$dest/$skill" ] && [ -f "$dest/$skill/SKILL.md" ] || fail "skill not repaired: $dest/$skill"
    [ "$(readlink "$dest/$skill")" = "$checkout/skills/$skill" ] || fail "wrong repaired target: $dest/$skill"
  done
done
while IFS= read -r command; do
  dest="$BIN_DIR/$command"
  [ -L "$dest" ] && [ -e "$dest" ] && [ "$(readlink "$dest")" = "$binary" ] || fail "command not repaired: $dest"
done < <("$binary" --names)
for old in lib.sh tmux_agents_core.py tmux-agents-list.awk; do
  [ ! -L "$BIN_DIR/$old" ] || fail "retired link kept: $BIN_DIR/$old"
done
for home in "$HOME/.codex" "$CODEX_HOME" "$tmp/home/extra"; do
  [ -f "$home/rules/tmux-agents.rules" ] && [ ! -L "$home/rules/tmux-agents.rules" ] || fail "rules not real: $home"
  cmp -s "$checkout/integrations/codex/tmux-agents.rules" "$home/rules/tmux-agents.rules" || fail "rules differ: $home"
done
"$BIN_DIR/tmux-agents" --chip-layout on >"$tmp/repaired.out" 2>"$tmp/repaired.err" </dev/null
[ ! -s "$tmp/repaired.err" ] || fail 'layout still warns after reinstall'
echo 'ok: reinstall repairs all commands, four skills and rules; layout is quiet'
