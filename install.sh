#!/usr/bin/env bash
# Install tmux-agents from this checkout: link the commands and skills, copy
# the Codex rules, and print the lines to add to your own config.
#
#   ./install.sh [--home DIR] [--dry-run] [--force]
#
# --home DIR  isolate all writes; ignore outside inherited targets and skip migration
#             (TMUX_AGENTS_MIGRATE=1 there converts only state inside DIR)
# --force     allow worktree/outside-HOME installs and back up conflicting files
# env: BIN_DIR  where to link the commands (default ~/.local/bin)
#      TMUX_AGENTS_CODEX_HOMES  extra Codex accounts (name=CODEX_HOME ...);
#               their skills and rules are installed too
#      TMUX_AGENTS_RELEASE  release tag whose tmux-agents-rs to fetch (default:
#               the tag a release clone is on; --home installs need it set)
#      TMUX_AGENTS_RELEASE_URL  base URL of the release downloads
#      CARGO  cargo for the source build fallback (default cargo)
#      TMUX_AGENTS_MIGRATE=1  also run tmux-agents migrate, converting the state
#               to the 4.0 formats after a backup (off by default)
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
dry=0 force=0 sandbox_home=''
while [ "$#" -gt 0 ]; do
  case "$1" in
    --dry-run) dry=1 ;;
    --force) force=1 ;;
    --home)
      [ "$#" -ge 2 ] && [ -n "$2" ] || { echo '--home requires a directory' >&2; exit 1; }
      sandbox_home="$2"; shift ;;
    -h|--help) sed -n '2,18p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown option: $1" >&2; exit 1 ;;
  esac
  shift
done

# Resolve existing symlink ancestors as well as missing paths, without writes.
# realpath -m is unavailable on macOS. Callers run it in $(...), a subshell.
resolved_path() {
  path="$1" tail='' hops=0
  case "$path" in /*) ;; *) path="$PWD/$path" ;; esac
  while :; do
    if [ -L "$path" ]; then
      hops=$((hops + 1))
      [ "$hops" -le 40 ] || { echo "Cannot resolve $1" >&2; return 1; }
      target="$(readlink "$path")" || return 1
      case "$target" in /*) path="$target" ;; *) path="${path%/*}/$target" ;; esac
    elif [ -d "$path" ]; then
      path="$(cd -P "$path" && pwd -P)" || return 1; break
    elif [ -e "$path" ]; then
      dir="${path%/*}"
      path="$(cd -P "${dir:-/}" && pwd -P)/${path##*/}" || return 1; break
    else
      # Keep the missing component; resolve what exists above it.
      tail="${path##*/}${tail:+/$tail}" path="${path%/*}"
      [ -n "$path" ] || path=/
    fi
  done
  set -f; IFS=/
  for part in $tail; do
    case "$part" in
      ''|.) ;;
      ..) path="${path%/*}"; [ -n "$path" ] || path=/ ;;
      *) path="${path%/}/$part" ;;
    esac
  done
  printf '%s' "$path"
}
inside_home() {
  local resolved
  resolved="$(resolved_path "$1")" || return 1
  case "$resolved" in "$home_root"|"${home_root%/}/"*) return 0 ;; *) return 1 ;; esac
}
refuse() { echo "refusing install: $*; use --home DIR for an isolated install (or --force to override normal-install guards and back up/replace real files)" >&2; exit 1; }

if [ -n "$sandbox_home" ]; then
  case "$sandbox_home" in /*) HOME="$sandbox_home" ;; *) HOME="$PWD/$sandbox_home" ;; esac
  while [ "$HOME" != / ] && [ "${HOME%/}" != "$HOME" ]; do HOME="${HOME%/}"; done
  export HOME
  echo "sandbox home: $HOME"
fi
home_root="$(resolved_path "$HOME")"
if [ "$home_root" = / ]; then
  echo 'refusing install: HOME must not resolve to /; use --home DIR below /' >&2
  exit 1
fi
# Installation discovers accounts only from its environment, never live tmux.
export TMUX_AGENTS_INSTALL_NO_TMUX=1
if [ -n "$sandbox_home" ]; then
  # Filter whitespace-separated account entries without expanding glob characters.
  filtered_map=''
  set -f
  for entry in ${TMUX_AGENTS_CODEX_HOMES:-}; do
    if inside_home "${entry#*=}"; then filtered_map="${filtered_map:+$filtered_map }$entry"; fi
  done
  set +f
  export TMUX_AGENTS_CODEX_HOMES="$filtered_map"
  if [ -n "${CODEX_HOME:-}" ] && ! inside_home "$CODEX_HOME"; then unset CODEX_HOME; fi
  if [ -n "${BIN_DIR:-}" ] && ! inside_home "$BIN_DIR"; then unset BIN_DIR; fi
  if [ -n "${XDG_DATA_HOME:-}" ] && ! inside_home "$XDG_DATA_HOME"; then unset XDG_DATA_HOME; fi
fi
bin_dir="${BIN_DIR:-$HOME/.local/bin}"
data_dir="${XDG_DATA_HOME:-$HOME/.local/share}"
rust_data="$data_dir/tmux-agents-rs"
completions="$rust_data/completions"
man_dir="$data_dir/man/man1"
die() { printf '%s: %s\n' "${0##*/}" "$*" >&2; exit 1; }

if [ "$force" -eq 0 ] && [ -z "$sandbox_home" ]; then
  git_dir="$(git -C "$here" rev-parse --git-dir 2>/dev/null || true)"
  git_common_dir="$(git -C "$here" rev-parse --git-common-dir 2>/dev/null || true)"
  if [ -n "$git_dir" ] && [ -n "$git_common_dir" ]; then
    # Git may return one absolute path and one relative to the checkout.
    git_dir="$(cd "$here" && cd -P "$git_dir" && pwd -P)"
    git_common_dir="$(cd "$here" && cd -P "$git_common_dir" && pwd -P)"
    [ "$git_dir" = "$git_common_dir" ] || refuse 'checkout is a linked git worktree'
  fi
fi
# tmux-agents-rs runs every command: a release clone fetches its own release
# asset, verified by SHA-256; without one, cargo builds it from source.
release_tag() {
  local top
  if [ -n "${TMUX_AGENTS_RELEASE:-}" ]; then printf '%s\n' "$TMUX_AGENTS_RELEASE"; return 0; fi
  [ -z "$sandbox_home" ] || return 0
  # A copy nested in another repository must not take that repository's tag.
  top="$(git -C "$here" rev-parse --show-toplevel 2>/dev/null)" || return 0
  [ "$(cd "$top" && pwd -P)" = "$(cd "$here" && pwd -P)" ] || return 0
  git -C "$here" describe --tags --exact-match --match 'v*' HEAD 2>/dev/null || :
}
rust_target() {
  case "$(uname -s)/$(uname -m)" in
    Darwin/arm64) echo aarch64-apple-darwin ;;
    Darwin/x86_64) echo x86_64-apple-darwin ;;
    Linux/x86_64) echo x86_64-unknown-linux-gnu ;;
    Linux/aarch64|Linux/arm64) echo aarch64-unknown-linux-gnu ;;
  esac
}
sha256_of() {
  local line
  if command -v sha256sum >/dev/null 2>&1; then line="$(sha256sum "$1")"; else line="$(shasum -a 256 "$1")"; fi
  printf '%s\n' "${line%% *}"
}
# The checksum SHA256SUMS lists for $2 (plain or binary-mode "*" name).
listed_sum() {
  local hash file
  while read -r hash file || [ -n "$hash" ]; do
    case "$file" in "$2"|"*$2") printf '%s\n' "$hash"; return 0 ;; esac
  done <"$1"
}
# Build from source with cargo, or stop: no command runs without the binary.
rust_fallback() {
  local cargo="${CARGO:-cargo}"
  if [ -f "$here/rust/Cargo.toml" ] && command -v "$cargo" >/dev/null 2>&1; then
    echo "$1; building tmux-agents-rs with $cargo build --release" >&2
    if (cd "$here/rust" && "$cargo" build --release --locked >&2) && [ -x "$here/rust/target/release/tmux-agents-rs" ]; then
      rust_link="$here/rust/target/release/tmux-agents-rs"
      return 0
    fi
    echo 'cargo build failed' >&2
  fi
  printf '%s\n' "refusing install: $1." 'tmux-agents-rs is required. Install Rust (https://rustup.rs) and rerun,' \
    "or run cargo build --release in $here/rust and rerun." >&2
  exit 1
}
# Fetch the archive and checksums into a temporary directory. A checksum
# mismatch stops the installation before anything is written.
fetch_rust() {
  local tag="$1" target name dest base tmpd sum
  target="$(rust_target)"
  [ -n "$target" ] || { rust_fallback "no prebuilt tmux-agents-rs for $(uname -s) $(uname -m)"; return 0; }
  name="tmux-agents-rs-$tag-$target.tar.gz"
  dest="$rust_data/$tag/$target/tmux-agents-rs"
  if [ -f "$dest" ] && [ -x "$dest" ]; then rust_link="$dest"; return 0; fi
  base="${TMUX_AGENTS_RELEASE_URL:-https://github.com/TheClooneyCollection/tmux-agents/releases/download}/$tag"
  if [ "$dry" -eq 1 ]; then
    printf '%s\n' "would: download $base/$name" "would: verify it against $base/SHA256SUMS" "would: install $dest"
    rust_link="$dest"
    return 0
  fi
  tmpd="$(mktemp -d "${TMPDIR:-/tmp}/tmux-agents-rs.XXXXXX")"
  if ! curl -fsSL -o "$tmpd/$name" "$base/$name" 2>/dev/null || ! curl -fsSL -o "$tmpd/SHA256SUMS" "$base/SHA256SUMS" 2>/dev/null; then
    rm -rf "$tmpd"
    rust_fallback "could not download $base/$name"
    return 0
  fi
  sum="$(listed_sum "$tmpd/SHA256SUMS" "$name")"
  if [ -z "$sum" ] || [ "$sum" != "$(sha256_of "$tmpd/$name")" ]; then
    rm -rf "$tmpd"
    echo "refusing install: $name does not match its SHA-256 in $base/SHA256SUMS" >&2
    exit 1
  fi
  if ! tar -xzf "$tmpd/$name" -C "$tmpd" tmux-agents-rs 2>/dev/null || [ ! -f "$tmpd/tmux-agents-rs" ]; then
    rm -rf "$tmpd"
    rust_fallback "$name has no tmux-agents-rs"
    return 0
  fi
  chmod 755 "$tmpd/tmux-agents-rs"
  mkdir -p "${dest%/*}"
  mv "$tmpd/tmux-agents-rs" "$dest.part"
  mv "$dest.part" "$dest"
  rm -rf "$tmpd"
  echo "installed $dest"
  rust_link="$dest"
}
rust_link='' rust_tag=''
if [ -f "$here/rust/target/release/tmux-agents-rs" ] && [ -x "$here/rust/target/release/tmux-agents-rs" ]; then
  rust_link="$here/rust/target/release/tmux-agents-rs"
else
  rust_tag="$(release_tag)"
fi

# Discover and validate every destination before linking or removing anything.
codex_map="${TMUX_AGENTS_CODEX_HOMES:-}"
codex_homes=("${CODEX_HOME:-$HOME/.codex}" "$HOME/.codex")
set -f
for e in $codex_map; do codex_homes+=("${e#*=}"); done
set +f
# Sandbox installs must never escape through pre-existing directory symlinks,
# even with --force. Individual command/skill links are replaced, not followed.
if [ "$force" -eq 0 ] || [ -n "$sandbox_home" ]; then
  targets=("$bin_dir" "$HOME/.claude/skills")
  for h in "${codex_homes[@]}"; do targets+=("$h" "$h/skills" "$h/rules"); done
  targets+=("$rust_data" "$completions" "$man_dir")
  for target in "${targets[@]}"; do
    inside_home "$target" || refuse "write target outside HOME: $target"
  done
fi
if [ -n "$sandbox_home" ] && [ "$dry" -eq 0 ]; then mkdir -p "$HOME"; fi
if [ -n "$rust_tag" ]; then fetch_rust "$rust_tag"
elif [ -z "$rust_link" ]; then rust_fallback 'no release tag to fetch tmux-agents-rs for (set TMUX_AGENTS_RELEASE)'
fi

if ! command -v fzf >/dev/null 2>&1; then
  printf '%s\n' 'Note: fzf is required for the agent list (prefix + a).' \
    'Install it with: brew install fzf  (macOS)' \
    '             or: apt install fzf   (Debian/Ubuntu)' \
    'Installation continues; other tmux-agents commands work without fzf.' >&2
fi

run() { if [ "$dry" -eq 1 ]; then echo "would: $*"; else "$@"; fi; }

# Link $1 at $2, replacing an older link but never a real file unless --force.
# A link that already resolves to $1 is kept as is, so relative links survive.
link() {
  if [ -L "$2" ] && [ "$2" -ef "$1" ]; then
    echo "kept $2"
  elif [ -L "$2" ] || [ ! -e "$2" ] || [ "$force" -eq 1 ]; then
    run mkdir -p "$(dirname "$2")"
    if [ ! -L "$2" ] && [ -e "$2" ]; then
      local backup
      backup="$2.bak.$(date +%Y%m%d%H%M%S)"
      if [ -e "$backup" ] || [ -L "$backup" ]; then
        echo "refusing to overwrite backup: $backup" >&2
        return 1
      fi
      run mv "$2" "$backup"
    fi
    local target home_root link_dir part up
    target="$1"
    home_root="$HOME"
    while [ "${home_root%/}" != "$home_root" ]; do home_root="${home_root%/}"; done
    # Count directories below HOME, preserving spaces and supporting Bash 3.2.
    # Keep the existing -ef check above: correct links are never rewritten.
    case "$1" in "$home_root/"*)
      case "$2" in "$home_root/"*)
        link_dir="${2%/*}"
        link_dir="${link_dir#"$home_root"}"
        up=''
        while [ -n "$link_dir" ]; do
          part="${link_dir%%/*}"
          case "$link_dir" in */*) link_dir="${link_dir#*/}" ;; *) link_dir='' ;; esac
          [ -z "$part" ] || up="../$up"
        done
        target="$up${1#"$home_root/"}"
        ;;
      esac
      ;;
    esac
    run ln -sfn "$target" "$2"
    echo "linked $2"
  else
    echo "skipped $2: exists and isn't a link (use --force)" >&2
  fi
}

# Copy $1 to $2 (Codex skips symlinked .rules files).
copy() {
  run mkdir -p "$(dirname "$2")"
  # Never follow an old rules symlink: Codex requires a real file.
  if [ -L "$2" ]; then run rm "$2"; fi
  run cp "$1" "$2"
  echo "copied $2"
}

# A retired entry may be a dangling relative link from a HOME-local install.
# Resolve its existing parent, never follow or remove a user-owned entry.
remove_retired_link() {
  local source="$1" destination="$2" target target_dir source_dir
  [ -L "$destination" ] || return 0
  target="$(readlink "$destination")"
  case "$target" in /*) ;; *) target="${destination%/*}/$target" ;; esac
  while [ "$target" != / ] && [ "${target%/}" != "$target" ]; do target="${target%/}"; done
  target_dir="$(cd -P "${target%/*}" 2>/dev/null && pwd)" || return 0
  source_dir="$(cd -P "${source%/*}" && pwd)" || return 0
  if [ "$target_dir/${target##*/}" = "$source_dir/${source##*/}" ]; then
    run rm "$destination"
  fi
}

# Older checkouts linked each command by its own name. Leave aliases, live
# commands and links into other checkouts alone, even with --force.
for entry in "$bin_dir"/tmux-*; do
  [ -L "$entry" ] && [ ! -e "$entry" ] || continue
  name="${entry##*/}"
  remove_retired_link "$here/bin/$name" "$entry"
  legacy_bin="$HOME/.local/share/tmux-agents/bin"
  if [ -d "$legacy_bin" ] && [ ! "$legacy_bin" -ef "$here/bin" ]; then
    remove_retired_link "$legacy_bin/$name" "$entry"
  fi
done
remove_retired_link "$here/skills/chain-reset" "$HOME/.claude/skills/chain-reset"

# Other removed bash and Python files an older install linked.
for f in impl.sh lib.sh notes-lib.sh turn-state.sh tmux_agents_messages.txt tmux_terminal.py \
  tmux_agents_ask.py tmux_agents_board.py tmux_agents_board_git.py tmux_agents_config.py \
  tmux_agents_core.py tmux_agents_list.py tmux_agents_mission.py; do
  remove_retired_link "$here/bin/$f" "$bin_dir/$f"
done

# Every command is a link to the binary, which runs by the name it is called.
# A dry run whose binary is not fetched yet names the bin/ stubs instead.
link "$rust_link" "$bin_dir/tmux-agents-rs"
if [ -x "$rust_link" ]; then
  names="$("$rust_link" --names)" || die "$rust_link --names failed"
else
  names="$(cd "$here/bin" && printf '%s\n' tmux-*)"
fi
while IFS= read -r name; do
  [ -z "$name" ] || link "$rust_link" "$bin_dir/$name"
done <<<"$names"

# Stage beside the destination so a failed generator leaves the old file intact.
generate_reference() {
  local dest="$1" tmp
  shift
  if [ "$dry" -eq 1 ]; then echo "would: generate $dest"; return; fi
  tmp="$(mktemp "$dest.XXXXXX")"
  if ! "$rust_link" __unit agents generate "$@" >"$tmp" || [ ! -s "$tmp" ]; then
    rm -f "$tmp"
    die "failed to generate $dest"
  fi
  chmod 644 "$tmp"
  if [ -L "$dest" ]; then rm "$dest"; fi
  mv -f "$tmp" "$dest"
}
run mkdir -p "$completions"
for shell in bash zsh fish powershell elvish; do
  generate_reference "$completions/tmux-agents.$shell" completion "$shell"
done
generate_reference "$rust_data/tmux-agents.1" man
link "$rust_data/tmux-agents.1" "$man_dir/tmux-agents.1"

for skill in "$here"/skills/*; do
  [ -f "$skill/SKILL.md" ] || continue
  link "$skill" "$HOME/.claude/skills/$(basename "$skill")"
done

# Always cover the standard home as well as an explicitly selected account.
seen_homes=()
for h in "${codex_homes[@]}"; do
  # Ignore trailing slashes when deduplicating account paths.
  while [ "$h" != / ] && [ "${h%/}" != "$h" ]; do h="${h%/}"; done
  duplicate=0
  for seen in "${seen_homes[@]+"${seen_homes[@]}"}"; do
    [ "$h" != "$seen" ] || duplicate=1
  done
  [ "$duplicate" -eq 0 ] || continue
  seen_homes+=("$h")
  [ -d "$h" ] || { echo "skipped $h: no such Codex home" >&2; continue; }
  echo "Codex home: $h"
  remove_retired_link "$here/skills/chain-reset" "$h/skills/chain-reset"
  for skill in "$here"/skills/*; do
    [ -f "$skill/SKILL.md" ] || continue
    link "$skill" "$h/skills/$(basename "$skill")"
  done
  copy "$here/integrations/codex/tmux-agents.rules" "$h/rules/tmux-agents.rules"
done

cat <<EOF

Almost done. Add these to your own config:

1. $HOME/.tmux.conf, then reload tmux:
     %hidden TMUX_AGENTS_BIN="$bin_dir"
     source-file "$here/tmux/tmux-agents.conf"

2. Make sure $bin_dir is on PATH.

3. Claude: merge the "allow" rules from
     $here/integrations/claude/settings.json
   into $HOME/.claude/settings.json.

4. In tmux, start agents with tracking and identity pins:
     tmux-agents start claude
     tmux-agents start codex   (or a configured Codex profile)
   Start a chain in a new window:
     tmux-agents start chain [DIR] [--new-window] [--main AGENT] [--interface AGENT] [--worker AGENT]
   Inspect all roles and model arguments: tmux-agents chain-config --args --sources
   New Codex profiles need this installer rerun after their home exists.
   Launch hooks are passed per process; global agent hook config is not edited.

   Optional, for typing codex directly: a wrapper pins identity only, without tracking:
     fish:      cp $here/integrations/fish/functions/*.fish $HOME/.config/fish/functions/
     bash/zsh:  source $here/integrations/sh/codex.sh   (in $HOME/.bashrc or $HOME/.zshrc)

5. Optional: tell your agents to use tmux-spawn instead of built-in sub agents
   (CLAUDE.md / AGENTS.md); the skill describes it.
EOF

# Opt in only: convert the state files (tmux-agents migrate, backup first).
# A sandbox install converts only state inside its home.
if [ "${TMUX_AGENTS_MIGRATE:-}" = 1 ]; then
  state="${XDG_STATE_HOME:-$HOME/.local/state}" config="${XDG_CONFIG_HOME:-$HOME/.config}"
  if [ -n "$sandbox_home" ]; then
    inside_home "$state" || state="$HOME/.local/state"
    inside_home "$config" || config="$HOME/.config"
  fi
  if [ "$dry" -eq 0 ]; then
    XDG_STATE_HOME="$state" XDG_CONFIG_HOME="$config" "$rust_link" __unit migrate
  elif [ -x "$rust_link" ]; then
    XDG_STATE_HOME="$state" XDG_CONFIG_HOME="$config" "$rust_link" __unit migrate --dry-run
  else
    echo 'would: tmux-agents migrate'
  fi
fi

# Upgrade this server only. Outside tmux, the normal tmux command targets its
# default server; a missing server is expected and does not start one.
if [ -z "$sandbox_home" ] && [ "$dry" -eq 0 ] && command -v tmux >/dev/null 2>&1 && tmux list-sessions >/dev/null 2>&1; then
  "$rust_link" __unit migrate-turns
fi
