# Source before starting the private server so its interactive shells inherit
# the same empty profile catalog and role settings as the test driver.
: "${here:?missing repository root}" "${tmp:?missing test directory}"
. "$here/tests/helpers/environment.sh"
export HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/config" XDG_STATE_HOME="$tmp/state"
export XDG_DATA_HOME="$tmp/data" XDG_CACHE_HOME="$tmp/cache"
mkdir -p "$HOME" "$XDG_CONFIG_HOME" "$tmp/no-picker"
# Keep this separate from bin: socket tests remove the tmux wrapper from PATH.
cat > "$tmp/no-picker/fzf" <<'STUB'
#!/bin/sh
echo 'unexpected interactive picker in chain test' >&2
touch "${0%/*}/called"
exit 2
STUB
chmod +x "$tmp/no-picker/fzf"
export PATH="$tmp/no-picker:$PATH"
