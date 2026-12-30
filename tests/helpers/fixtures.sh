# Test setup and observations shared by both command implementations.
# Keep shell-visible variables, functions and tmux stubs in the calling shell.
_fixture_root="$(cd "${BASH_SOURCE[0]%/*}/../.." && pwd)"
CHAIN_ROLES=(main designer interface worker reviewer runner researcher)
CHAIN_ENV_ROLES=(MAIN DESIGNER SECONDARY WORKER REVIEWER RUNNER RESEARCHER)

# Fixture operations always use the checkout build, even in the bash leg.
_fixture() {
  TMUX_AGENTS_RUST_DIR="$_fixture_root/bin" "$_fixture_root/rust/target/release/tmux-agents-rs" "$@"
}

pane_alive() {
  local panes
  panes="$(tmux list-panes -a -F '#{pane_id}')"
  printf '%s\n' "$panes" | grep -qx -- "$1"
}

agents_core() { _fixture core "$@"; }

registry() {
  local action="$1" sessions
  shift
  sessions="$(sessions_dir)"
  agents_core "$action" "${sessions%/sessions}/registry" "$@"
}

agent_list() { registry json; }

agent_set() { registry set "$@"; }

agent_unset() { registry unset "$@"; }

agent_get() {
  if [ "$#" = 2 ] && [ "$2" = @agent_id ]; then pane_agent_id "$1"; else registry get "$@"; fi
}

pane_name() {
  tmux display-message -p -t "$1" '#{@agent}' 2>/dev/null
}

pane_command() {
  tmux display-message -p -t "$1" '#{pane_current_command}' 2>/dev/null
}

pane_agent_command() { _fixture fixture command "$@"; }

full_agent_kind() {
  case "$1" in claude|codex) return 0 ;; esac
  codex_home_for "$1" >/dev/null
}

agent_executable() {
  case "$1" in ''|-*|*[!a-zA-Z0-9._+-]*) return 1 ;; esac
  local executable
  executable="$(PATH="${TMUX_SPAWN_BIN:+$TMUX_SPAWN_BIN:}$PATH" type -P "$1")" || return 1
  [ -f "$executable" ] && [ -x "$executable" ] || return 1
  printf '%s\n' "$executable"
}

name_kind_for() {
  case "$1" in
    claude|codex) printf '%s\n' "$1" ;;
    '') return 1 ;;
    *) if codex_home_for "$1" >/dev/null; then printf '%s\n' codex
       else agent_executable "$1" >/dev/null || return 1; printf '%s\n' "$1"; fi ;;
  esac
}

find_pane() { tmux list-panes -a -F '#{pane_id} #{@agent}' | awk -v n="$1" '$2 == n { print $1; exit }'; }

self_pane() { _fixture fixture pane self "${FROM_PANE:-}" "${1:-}"; }

auto_name() { _fixture fixture pane auto-name "$1" "${2:-}"; }

sanitize_name() {
  printf '%s' "$1" | LC_ALL=C tr -c 'A-Za-z0-9._~-' '-'
}

suggest_name() { _fixture fixture pane suggest "$@"; }

agents_session_for() {
  settings_get AGENTS_PREFIX TMUX_AGENTS_PREFIX @tmux_agents_session_prefix agents
  local dir="$1" root
  root="$(git -C "$dir" rev-parse --show-toplevel 2>/dev/null)" || root="$dir"
  if [ "$root" = "$HOME" ]; then
    printf '%s-home\n' "$AGENTS_PREFIX"
  else
    printf '%s-%s\n' "$AGENTS_PREFIX" "$(printf '%s' "$(basename "$root")" | LC_ALL=C tr -c 'A-Za-z0-9_-' '-')"
  fi
}

mission_root() {
  local project_root="${1:-$PWD}" common
  if common="$(git -C "$project_root" rev-parse --git-common-dir 2>/dev/null)"; then
    case "$common" in /*) ;; *) common="$project_root/$common" ;; esac
    project_root="$(cd "$common/.." && pwd -P)"
  fi
  printf '%s\n' "$project_root"
}

mission_directory() {
  local project_root project
  project_root="$(mission_root "${1:-$PWD}")" || return
  project="$(LC_ALL=C TMUX_AGENTS_PREFIX=agents agents_session_for "$project_root")"
  printf '%s/tmux-agents/missions/%s\n' "${XDG_STATE_HOME:-$HOME/.local/state}" "${project#agents-}"
}

new_message_id() { printf 'm%s\n' "$(od -An -N6 -tx1 /dev/urandom | tr -d ' \n')"; }

migrate_turn_state() { _fixture fixture migrate; }

request_receiver_kind() {
  local id="$1" kind="" homes codex_homes
  if valid_agent_id "$id"; then kind="$(record_get "$id" kind)"; fi
  case "$kind" in
    claude|codex) printf '%s\n' "$kind" ;;
    *)
      resolve_codex_homes homes
      codex_homes="$homes"
      if codex_home_for "$kind" >/dev/null 2>&1; then printf '%s\n' codex
      else printf '%s\n' unknown; fi
      ;;
  esac
}

messages_dir() {
  local dir
  dir="$(sessions_dir)"
  printf '%s/messages\n' "${dir%/sessions}"
}

_message_body() {
  local kind="$1" sender="$2" text="$3" receiver="$4" token="$5" flags="${6:-}" adapter="${7:-}"
  local key format envelope footer label="$1 from $2 to $4"
  [ -n "$token" ] || token="$(new_message_id)"
  if [ "$kind" = request ] && [ "$adapter" = claude ]; then kind=claude; fi
  while IFS='=' read -r key format; do
    if [ "$key" = body ]; then envelope="$format"; fi
    [ "$key" = "$kind" ] || continue
    # Formats are installed literals. Only their arguments contain user data.
    # shellcheck disable=SC2059
    case "$kind" in
      claude) printf -v footer "$format" "$receiver" "$receiver" "${flags:+ $flags}" "$sender" ;;
      request) printf -v footer "$format" "$receiver" "$receiver" "${flags:+ $flags}" "$sender" "$sender" ;;
      *) footer="$format" ;;
    esac
    # shellcheck disable=SC2059
    printf "$envelope" "$label" "$token" "$text" "$footer" "$label"
    return
  done < "$_fixture_root/bin/tmux_agents_messages.txt"
  return 1
}

request_body() {
  _message_body request "$1" "$2" "$3" "${6:-}" "${4:-}" "$(request_receiver_kind "${5:-}")"
}

reply_body() { _message_body reply "$1" "$2" "$3" "${4:-}"; }

notice_body() { _message_body notice "$1" "$2" "$3" "${4:-}"; }

set_name() { _fixture fixture pane set-name "$@"; }

set_peers() { _fixture fixture pane set-peers "$@"; }

add_peer() { _fixture fixture pane add-peer "$@"; }

closed_names() {
  tmux show-options -pqv -t "$1" @closed 2>/dev/null
}

note_closed() { _fixture fixture note-closed "$1" "${2:-}"; }

refresh_labels() { _fixture fixture pane refresh; }

sessions_dir() {
  local sock="${TMUX:-default}"
  sock="${sock%%,*}"; sock="${sock##*/}"
  printf '%s/tmux-agents/%s/sessions\n' "${XDG_STATE_HOME:-$HOME/.local/state}" "${sock:-default}"
}

valid_agent_id() {
  [ "${#1}" -eq 13 ] || return 1
  case "$1" in a*) ;; *) return 1 ;; esac
  case "${1#a}" in *[!0-9a-f]*) return 1 ;; esac
}

new_agent_id() { _fixture fixture new-id; }

pane_agent_id() {
  tmux display-message -p -t "$1" '#{@agent_id}' 2>/dev/null
}

find_pane_by_id() {
  valid_agent_id "$1" || return 1
  tmux list-panes -a -F '#{pane_id} #{@agent_id}' | awk -v id="$1" '$2 == id { print $1; exit }'
}

ensure_agent_id() { _fixture fixture ensure-id "$1" "${2:-}" "${3:-}"; }

agent_name_by_id() {
  local pane
  valid_agent_id "$1" || return 1
  pane="$(find_pane_by_id "$1")"
  if [ -n "$pane" ]; then pane_name "$pane"; else record_get "$1" name; fi
}

record_ids_by_name() { _fixture fixture ids-by-name "$1"; }

ensure_agent_ids() {
  # The marker fast path also runs under a shared identity lock.
  [ -f "$(sessions_dir)/.ids-v1" ] || _fixture fixture ensure-ids "${1:-}"
}

record_get() { _fixture fixture record-get "$@"; }

record_set() { _fixture fixture record-set "$@"; }

agent_set_state() { _agent_work "$1" state "$2" "${3:-}"; }

agent_save_work() { _agent_work "$1" save "" "${2:-}"; }

agent_restore_work() { _agent_work "$1" restore "$2" "${3:-}"; }

agent_set_wait() { _agent_work "$1" "$2" "$3" "${4:-}"; }

agent_turn_state() { _agent_work "$1" "$2" "${3:-}" "${4:-}"; }

agent_start_work() { _agent_work "$1" spawn "$2" "${3:-}"; }

_agent_work() { _fixture work "$@"; }

clear_agent() { _fixture fixture pane clear "$1"; }

verify_resume_shell() { _fixture fixture pane verify "$1"; }

print_top_level_resume_hint() { _fixture fixture pane hint "$1" "$2" "${3:-}" "${4:-}"; }

record_closed() { _fixture fixture record-closed "$1"; }

pane_is_descendant() { _fixture fixture pane descendant "$@"; }

agent_identity_lock() {
  local mode="$1"; shift
  local root
  root="/tmp/tmux-agents-$(id -u)/queue"
  mkdir -p "$root"
  (
    exec 9>>"$root/.identity.lock"
    identity_lock_fd "$root/.identity.lock" "$mode" 9 || exit $?
    exec "$@"
  )
}

identity_lock_fd() {
  perl -MFcntl=:flock -e '
    my ($path, $mode, $fd) = @ARGV;
    open(my $lock, "+<&=$fd") or die "$path: $!";
    $SIG{ALRM} = sub { die "lock timeout after 5 seconds: $path (holder PID unavailable)\n" };
    alarm 5;
    flock($lock, $mode eq "exclusive" ? LOCK_EX : LOCK_SH) or die "$path: $!";
    alarm 0;
  ' "$1" "$2" "$3"
}

_rename_agent_locked() { _fixture fixture pane rename "$@"; }

format_given_name() {
  local format
  settings_get format TMUX_AGENTS_NAME_FORMAT @tmux_agents_name_format prefixed
  _fixture fixture pane format "$@" "$format"
}

settings_load() {
  [ "${_TMUX_SETTINGS_LOADED:-0}" = 1 ] && return 0
  _TMUX_SETTINGS_LOADED=1
  _TMUX_SETTING_KEYS=() _TMUX_SETTING_VALUES=()
  local _settings_key _settings_value _settings_index=0
  while IFS= read -r -d '' _settings_key && IFS= read -r -d '' _settings_value; do
    _TMUX_SETTING_KEYS[_settings_index]="$_settings_key"
    _TMUX_SETTING_VALUES[_settings_index]="$_settings_value"
    _settings_index=$((_settings_index + 1))
  done < <(tmux show-options -g 2>/dev/null | perl -ne '
    next unless /^(@tmux_agents_\S+)\s+(.*)$/;
    my ($key, $value) = ($1, $2);
    $value = "" if $value eq "\047\047";
    $value = $1 if $value =~ /^"(.*)"$/s;
    # tmux also escapes control characters in unquoted values.
    $value =~ s/\\([0-7]{3}|.)/$1 =~ m{^[0-7]{3}$} ? chr(oct($1)) : $1 eq "n" ? "\n" : $1 eq "r" ? "\r" : $1 eq "t" ? "\t" : $1/ge;
    print $key, "\0", $value, "\0";
  ')
}

option_get() {
  settings_load
  local _option_i=0 _option_value="$3"
  while [ "$_option_i" -lt "${#_TMUX_SETTING_KEYS[@]}" ]; do
    if [ "${_TMUX_SETTING_KEYS[$_option_i]}" = "$2" ]; then
      _option_value="${_TMUX_SETTING_VALUES[$_option_i]}"
      [ -n "$_option_value" ] || _option_value="$3"
      break
    fi
    _option_i=$((_option_i + 1))
  done
  printf -v "$1" '%s' "$_option_value"
}

settings_get() {
  local _settings_env="$2"
  if [ -n "$_settings_env" ] && [ -n "${!_settings_env:-}" ]; then
    printf -v "$1" '%s' "${!_settings_env}"
  else
    option_get "$1" "$3" "$4"
  fi
}

chain_role_env() {
  local key
  case "$1" in interface|secondary) key=SECONDARY ;; *) key="$(printf '%s' "$1" | tr '[:lower:]' '[:upper:]')" ;; esac
  printf -v "$2" '%s' "TMUX_AGENTS_CHAIN_$key"
}

# projects_start_main reads both locals from its caller's dynamic scope.
chain_roles_resolve() {
  [ "$1" = main ] || return 1
  resolve_codex_homes codex_homes
  settings_get chain_main TMUX_AGENTS_CHAIN_MAIN @tmux_agents_chain_main claude
}

chain_options_parse() {
  local role
  for role in "${CHAIN_ROLES[@]}"; do printf -v "chain_${role}_override" %s ""; done
}

resolve_codex_homes() {
  local _codex_homes_value _codex_homes_global
  if [ "${TMUX_AGENTS_INSTALL_NO_TMUX:-}" = 1 ]; then
    printf -v "$1" '%s' "${TMUX_AGENTS_CODEX_HOMES:-}"
    return 0
  fi
  settings_get _codex_homes_value TMUX_AGENTS_CODEX_HOMES @tmux_agents_codex_homes ""
  if [ -z "$_codex_homes_value" ] && [ -n "${TMUX:-}" ]; then
    _codex_homes_global="$(tmux show-environment -g TMUX_AGENTS_CODEX_HOMES 2>/dev/null || true)"
    case "$_codex_homes_global" in
      TMUX_AGENTS_CODEX_HOMES=?*) _codex_homes_value="${_codex_homes_global#*=}" ;;
    esac
  fi
  printf -v "$1" '%s' "$_codex_homes_value"
}

agent_sweep_closed() { _fixture fixture sweep; }

codex_home_for() {
  local e
  for e in ${codex_homes:-}; do
    [ "${e%%=*}" != "$1" ] || { printf '%s\n' "${e#*=}"; return 0; }
  done
  return 1
}

launch_env_snapshot() {
  launch_env_names=(PATH CODEX_HOME CLAUDECODE TMUX_SPAWN_BIN TMUX_AGENTS_SUB_AUTO TMUX_AGENTS_KIND
    TMUX_AGENTS_ID TMUX_AGENTS_PINNED TMUX_AGENTS_DEPTH TMUX_AGENTS_CODEX_HOMES)
  local role
  for role in "${CHAIN_ENV_ROLES[@]}"; do
    launch_env_names+=("TMUX_AGENTS_CHAIN_$role" "TMUX_AGENTS_CHAIN_${role}_ARGS")
  done
  launch_env_values=() launch_env_present=()
  local key
  for key in "${launch_env_names[@]}"; do
    # Indirect set detection also works on Bash 3.2.
    if [ "${!key+x}" = x ]; then
      launch_env_present+=(1)
      launch_env_values+=("${!key}")
    else
      launch_env_present+=(0)
      launch_env_values+=("")
    fi
  done
}

launch_env_restore() {
  local i key
  for i in "${!launch_env_names[@]}"; do
    key="${launch_env_names[$i]}"
    if [ "${launch_env_present[$i]}" = 1 ]; then
      export "$key=${launch_env_values[$i]}"
    else
      unset "$key"
    fi
  done
}

claude_trust_dialog() {
  [[ "$1" = *'Accessing workspace:'* && "$1" = *'Yes, I trust this folder'* ]]
}

build_agent_command() {
  local arg
  agent_command=()
  while IFS= read -r -d '' arg; do
    agent_command+=("$arg")
  done < <(TMUX_AGENTS_CODEX_HOMES="${codex_homes:-}" _fixture fixture build "$1" "$2" "${3:-}" "${4:-}")
  [ "${#agent_command[@]}" -gt 0 ]
}

shell_commands_dir() {
  local dir
  dir="$(sessions_dir)"
  printf '%s/commands\n' "${dir%/sessions}"
}

with_lock() {
  local path="$1" blocking=0; shift
  if [ "${1:-}" = --blocking ]; then blocking=1; shift; fi
  mkdir -p "$(dirname "$path")"
  perl -MFcntl=:flock -MIO::Handle -e '
    $^F = 255;
    my $path = shift @ARGV;
    my $blocking = shift @ARGV;
    open(my $lock, ">>", $path) or die "$path: $!";
    $SIG{ALRM} = sub { die "lock timeout after 5 seconds: $path (holder PID unavailable)\n" };
    alarm 5 if $blocking;
    flock($lock, LOCK_EX | ($blocking ? 0 : LOCK_NB)) or exit 75;
    alarm 0;
    truncate($lock, 0) or die "truncate: $!";
    seek($lock, 0, 0); print $lock "$$\n";
    $lock->flush();
    exec @ARGV; die "exec: $!";
  ' "$path" "$blocking" "$@"
}

message_queue_dir() {
  local message_socket="${TMUX:-default}"
  message_socket="${message_socket%%,*}"
  printf '%s\n' "/tmp/tmux-agents-$EUID/queue/${message_socket##*/}"
}

chain_prompt_input() {
  local pane="$1" identity="$2" glyph="$3" expected="${4:-}" position row column screen
  [ -n "$identity" ] && [ "$(pane_agent_id "$pane")" = "$identity" ] || return 1
  position="$(tmux display -p -t "$pane" '#{pane_in_mode}:#{cursor_y}:#{cursor_x}')" || return 1
  case "$position" in 0:*:*) ;; *) return 1 ;; esac
  position="${position#*:}"
  row="${position%%:*}"; column="${position#*:}"
  screen="$(tmux capture-pane -p -e -t "$pane")" || return 1
  _fixture fixture prompt "$row" "$column" "$glyph" "$expected" "$screen"
}

chain_claude_prompt() {
  local screen
  chain_prompt_input "$1" "$2" ❯ || return 1
  # Never deliver /rc to the trust selector, even before the observer polls.
  screen="$(tmux capture-pane -p -t "$1")" || return 1
  ! claude_trust_dialog "$screen"
}

mailbox_root() {
  local sessions
  sessions="$(sessions_dir)"
  printf '%s/mailbox\n' "${sessions%/sessions}"
}

turn_message_delivered() { _fixture fixture delivered "$@"; }

turn_begin() { _fixture fixture turn-begin "$@"; }

chain_profile_validate_rows() { _fixture fixture profile validate; }

_chain_profile_encode() {
  local role agent args source
  {
    printf '%s\n%s\n%s\n' "$chain_profile_name" "$chain_profile_revision" "$chain_profile_codex_homes"
    for role in "${CHAIN_ROLES[@]}"; do
      agent="chain_$role"; args="chain_${role}_args"; source="chain_${role}_source"
      printf '%s\t%s\t%s\t%s\n' "$role" "${!agent}" "${!args}" "${!source}"
    done
  } | perl -MJSON::PP -MMIME::Base64 -e '
    use strict; use warnings; chomp(my @s=<STDIN>);
    my ($name,$revision,$homes)=splice @s,0,3;
    print encode_base64(encode_json({version=>1,name=>$name,revision=>$revision,codex_homes=>$homes,rows=>[map {[split /\t/,$_,-1]} @s]}),"");
  '
}

chain_profile_decode() {
  local decoded line role rest agent args source n=0
  chain_profile_blob='' chain_profile_name='' chain_profile_revision='' chain_profile_codex_homes=''
  decoded="$(_fixture fixture profile decode "$1")" || return 1
  while IFS= read -r line; do
    n=$((n+1))
    case "$n" in 1) chain_profile_name="$line"; continue ;; 2) chain_profile_revision="$line"; continue ;; 3) chain_profile_codex_homes="$line"; continue ;; esac
    role="${line%%$'\t'*}"; rest="${line#*$'\t'}"
    agent="${rest%%$'\t'*}"; rest="${rest#*$'\t'}"
    args="${rest%%$'\t'*}"; source="${rest#*$'\t'}"
    printf -v "chain_$role" %s "$agent"
    printf -v "chain_${role}_args" %s "$args"
    printf -v "chain_${role}_source" %s "$source"
  done <<< "$decoded"
  chain_profile_blob="$1"
}

chain_profile_select() {
  local homes
  chain_profile_blob=''
  if [ -n "${TMUX:-}" ]; then resolve_codex_homes homes
  else
    local _TMUX_SETTINGS_LOADED=1
    local _TMUX_SETTING_KEYS=() _TMUX_SETTING_VALUES=()
    resolve_codex_homes homes
  fi
  chain_profile_blob="$(TMUX_AGENTS_CODEX_HOMES="$homes" _fixture fixture profile select "${1:-}")" || return 1
  [ -z "$chain_profile_blob" ] || chain_profile_decode "$chain_profile_blob"
}

chain_profile_pick() {
  chain_pick_name=''
  local script="$_fixture_root/bin/tmux-agents-chain-profile" names default rows name summary index=0 start=1 choice rc
  [ -t 0 ] && [ -t 1 ] || return 0
  command -v fzf >/dev/null 2>&1 || return 0
  names="$("$script" list 2>/dev/null)" || return 0
  [ "$(printf '%s\n' "$names" | grep -c .)" -gt 1 ] || return 0
  default="$("$script" default 2>/dev/null || true)"
  [ "${1:-}" = force ] || [ -z "$default" ] || return 0
  rows=''
  while IFS= read -r name; do
    [ -n "$name" ] || continue
    index=$((index+1))
    summary="$("$script" show "$name" 2>/dev/null | perl -F'\t' -lane '
      my ($r,$a,$g)=@F; my $m=($g//"")=~/--model\s+(\S+)/ ? " $1" : "";
      push @o,"$r $a$m"; END { print join " · ",@o }')" || summary=''
    [ "$name" != "$default" ] || { start="$index"; summary="(default) $summary"; }
    rows="$rows$name"$'\t'"$summary"$'\n'
  done <<< "$names"
  rc=0
  choice="$(printf '%s' "$rows" | fzf --delimiter=$'\t' --with-nth=1,2 --no-multi \
    --prompt='chain profile> ' --header='Enter: start chain with this profile, Esc: cancel' \
    --bind "load:pos($start)" \
    --preview "\"$script\" show {1} | column -t -s \"\$(printf '\\t')\"" --preview-window=right,60%,wrap)" || rc=$?
  case "$rc" in
    0) ;;
    1|130) printf 'start chain: cancelled, nothing created\n' >&2; return 1 ;;
    *) printf 'start chain: fzf failed (exit %s), nothing created\n' "$rc" >&2; return 1 ;;
  esac
  chain_pick_name="${choice%%$'\t'*}"
  [ -n "$chain_pick_name" ] || { printf 'start chain: no profile chosen\n' >&2; return 1; }
}

chain_profile_find_root() {
  # The caller reads the selected root.
  # shellcheck disable=SC2034
  chain_profile_root="$(_fixture fixture profile root "$1")"
}

chain_profile_publish() { _fixture fixture chain-profile-seed "$1" "$2" "${3:-}"; }

notes_dir() {
  local dir
  dir="$(sessions_dir)"
  printf '%s/notes\n' "${dir%/sessions}"
}

notes_write() { _fixture fixture notes write "$1" "$2" "$3" "$4" "$5" "${6:-}"; }

notes_mark_read() { _fixture fixture notes read "$@"; }

notes_snapshot() { _fixture fixture notes snapshot "$1" "${2:-0}"; }

notes_summary() { _fixture fixture notes summary "$1" "$2" "${3:-0}"; }
