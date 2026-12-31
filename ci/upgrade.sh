#!/usr/bin/env bash
# Offline v3.0.1 -> current checkout upgrade. Requires git tag v3.0.1, a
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
unset TMUX_AGENTS_RS TMUX TMUX_PANE TMUX_AGENTS_CODEX_HOMES TMUX_AGENTS_LIST_CLIENT
export HOME="$tmp/home" CODEX_HOME="$tmp/home/selected" BIN_DIR="$tmp/home/bin"
export XDG_DATA_HOME="$tmp/data" XDG_STATE_HOME="$tmp/state" TMUX_AGENTS_CODEX_HOMES="extra=$tmp/home/extra"
checkout="$tmp/installation"
mkdir -p "$HOME/.codex" "$CODEX_HOME" "$tmp/home/extra" "$checkout" "$tmp/stubs"
fail() { echo "FAIL: $*" >&2; exit 1; }
# Archive the tag locally; do not checkout or mutate any developer worktree.
(cd "$here" && git archive v3.0.1) >"$tmp/old.tar"
tar -xf "$tmp/old.tar" -C "$checkout"
# Installation must not query the user's tmux server, even for settings.
printf '#!/bin/sh\nexit 1\n' >"$tmp/stubs/tmux"
chmod +x "$tmp/stubs/tmux"
env -i PATH="$tmp/stubs:$PATH" HOME="$HOME" CODEX_HOME="$CODEX_HOME" BIN_DIR="$BIN_DIR" TMUX_AGENTS_CODEX_HOMES="$TMUX_AGENTS_CODEX_HOMES" /bin/bash "$checkout/install.sh" >"$tmp/old.log" 2>&1 </dev/null
for dest in "$HOME/.claude/skills/tmux-agents" "$CODEX_HOME/skills/tmux-agents" "$tmp/home/extra/skills/tmux-agents"; do
  [ -L "$dest" ] && [ -f "$dest/SKILL.md" ] || fail "old install missing: $dest"
done
echo 'ok: v3.0.1 installed from local tag archive'
# Keep exactly the same installation path while replacing its contents.
(cd "$here" && tar -cf "$tmp/current.tar" bin skills integrations tmux install.sh)
rm -rf "$checkout"
mkdir "$checkout"
tar -xf "$tmp/current.tar" -C "$checkout"
# A source checkout builds its binary; copy this checkout's build instead.
binary="$checkout/rust/target/release/tmux-agents-rs"
mkdir -p "${binary%/*}"
cp "$here/rust/target/release/tmux-agents-rs" "$binary" || fail 'build rust/target/release first'
# The last bash install has no binary link. Its absolute command symlinks
# must reach the new checkout's stubs without help from the installer.
[ ! -L "$BIN_DIR/tmux-agents-rs" ] || fail 'unexpected old binary link'
for command in tmux-agents tmux-ask tmux-agent-report tmux-notes; do
  [ "$(readlink "$BIN_DIR/$command")" = "$checkout/bin/$command" ] || fail "old link missing: $command"
done
# Before a checkout build exists, use the newest installed asset or give
# one actionable diagnostic. Exercise a relative link to the old link too.
mv "$binary" "$tmp/build"
ln -s home/bin/tmux-agents "$tmp/relative"
if "$tmp/relative" --help 2>"$tmp/missing"; then fail 'missing binary accepted'; else
  [ "$?" = 1 ] && [ "$(cat "$tmp/missing")" = 'tmux-agents: run install.sh' ] || fail 'missing install hint'
fi
assets="$XDG_DATA_HOME/tmux-agents-rs"
mkdir -p "$assets"/{v1,v2}/target
for tag in v1 v2; do
  file="$assets/$tag/target/tmux-agents-rs"
  printf '#!/bin/sh\necho %s "$@"\n' "$tag" >"$file"
  chmod +x "$file"
done
touch -t 200001010000 "$assets/v2/target/tmux-agents-rs"
[ "$("$tmp/relative" --help)" = 'v1 __unit agents --help' ] || fail 'newest installed asset'
[ "$(TMUX_AGENTS_RS="$file" "$tmp/relative" --help)" = 'v2 __unit agents --help' ] || fail 'explicit override'
mv "$tmp/build" "$binary"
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
"$BIN_DIR/tmux-agents" --chip-layout on >"$tmp/layout.out" 2>"$tmp/layout.err" </dev/null || { cat "$tmp/layout.err" >&2; fail "layout before reinstall"; }
[ ! -s "$tmp/layout.err" ] || fail 'v3.0.1 skill links should still work'
# v3.0.1 uses the current skill paths. Simulate a missing skill separately
# to retain the warning and repair coverage from the v1 upgrade test.
mv "$checkout/skills/tmux-agents" "$tmp/saved-skill"
"$BIN_DIR/tmux-agents" --chip-layout on >"$tmp/layout.out" 2>"$tmp/layout.err" </dev/null
for dest in "$HOME/.claude/skills/tmux-agents" "$CODEX_HOME/skills/tmux-agents" "$tmp/home/extra/skills/tmux-agents"; do
  grep -Fq "broken skill symlink: $dest;" "$tmp/layout.err" || fail "warning missing: $dest"
done
grep -Fq 'rerun install.sh from the installation checkout' "$tmp/layout.err" || fail 'repair instructions missing'
if grep -Fq 'broken skill symlink' "$tmp/layout.out"; then fail 'warning leaked to stdout'; fi
echo 'ok: isolated layout activation warns and explains repair'
mv "$tmp/saved-skill" "$checkout/skills/tmux-agents"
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
# The state stays format 1 unless the user opts in; then install.sh runs
# tmux-agents migrate, which backs up first and marks the state format 2.
# A --home install converts only state inside its home.
export XDG_STATE_HOME="$HOME/.local/state"
sessions="$XDG_STATE_HOME/tmux-agents/${S##*/}/sessions"
mkdir -p "$sessions" && touch "$sessions/.ids-v1"
printf 'agent_id=a000000000001\nname=old\n' >"$sessions/a000000000001"
[ ! -e "$XDG_STATE_HOME/tmux-agents/state-version" ] || fail 'state marked without opt-in'
TMUX_AGENTS_MIGRATE=1 /bin/bash "$checkout/install.sh" --home "$HOME" --dry-run >"$tmp/migrate-dry.log" 2>&1 </dev/null
grep -Fqx 'would convert 1 session records' "$tmp/migrate-dry.log" || { tail -5 "$tmp/migrate-dry.log" >&2; fail 'migrate dry run plan'; }
[ "$(head -c1 "$sessions/a000000000001")" = a ] || fail 'dry run rewrote a record'
TMUX_AGENTS_MIGRATE=1 /bin/bash "$checkout/install.sh" --home "$HOME" >"$tmp/migrate.log" 2>&1 </dev/null || { cat "$tmp/migrate.log" >&2; fail 'opt-in migrate'; }
[ "$(cat "$sessions/a000000000001")" = '{"agent_id":"a000000000001","name":"old"}' ] || fail 'record not converted'
[ "$(cat "$XDG_STATE_HOME/tmux-agents/state-version")" = '{"version":2}' ] || fail 'state marker'
backup="$(sed -n 's/^backup: //p' "$tmp/migrate.log")"
[ -f "$backup/complete" ] || fail 'verified backup'
grep -Fqx 'name=old' "$backup/state/${S##*/}/sessions/a000000000001" || fail 'backup record'
[ "$("$BIN_DIR/tmux-notes" --count </dev/null)" = 0 ] || fail 'tmux-notes after migrate'
[ "$("$BIN_DIR/tmux-agents" migrate)" = 'state is format 2; nothing to migrate' ] || fail 'migrate rerun'
printf '{"version":3}\n' >"$XDG_STATE_HOME/tmux-agents/state-version"
if "$BIN_DIR/tmux-notes" --count 2>"$tmp/newer.err" </dev/null; then fail 'newer state accepted'; fi
[ "$(cat "$tmp/newer.err")" = 'tmux-agents: state is format 3; install a newer tmux-agents' ] || fail 'newer state refusal'
echo 'ok: opt-in migrate backs up, converts and marks; newer state is refused'
