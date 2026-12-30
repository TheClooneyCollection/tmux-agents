# Shared helpers for the tmux-* agent pairing scripts. Sourced, not executed.
#
# Registry records mirror these tmux user options for formats and legacy readers:
#   @agent  this pane's name (unique across the tmux server)
#   @peers  space-separated pane ids this pane is connected to
# Pane ids (%12) survive pane moves, and the options vanish with the pane.

if ! declare -F agents_module >/dev/null; then
  _shim="${BASH_SOURCE[0]%/*}/impl.sh"
  if [ ! -f "$_shim" ] && [ -L "${BASH_SOURCE[0]}" ]; then
    _lib_target="$(readlink "${BASH_SOURCE[0]}")"
    case $_lib_target in /*) ;; *) _lib_target="${BASH_SOURCE[0]%/*}/$_lib_target" ;; esac
    _shim="${_lib_target%/*}/impl.sh"
    unset _lib_target
  fi
  # shellcheck source=bin/impl.sh
  if [ -f "$_shim" ]; then . "$_shim"; fi
  unset _shim
fi

die() {
  printf '%s: %s\n' "$(basename "$0")" "$*" >&2
  exit 1
}

require_tmux() {
  local error
  command -v tmux >/dev/null 2>&1 || die "tmux not found"
  if error="$(tmux list-sessions 2>&1)"; then return 0; fi
  if [ -n "${TMUX:-}" ]; then
    case "$error" in
      *"Operation not permitted"*|*"Permission denied"*)
        die "permission denied connecting to the tmux server; retry with stdin or one quoted argument, or use narrow escalation if the sandbox requires it" ;;
      *"No such file or directory"*|*"Connection refused"*|*"no server running"*)
        die "the tmux server socket is missing or inactive; check TMUX and start or reconnect to the intended server" ;;
      *) die "could not reach the tmux server: ${error:-tmux list-sessions failed}; check TMUX and socket access" ;;
    esac
  fi
  case "$error" in
    *"Operation not permitted"*|*"Permission denied"*)
      die "permission denied connecting to the tmux server; retry with stdin or one quoted argument, or use narrow escalation if the sandbox requires it" ;;
  esac
  die "no tmux server running"
}

# Positional bodies never wait for an inherited pipe to close.
stdin_has_data() {
  [ ! -t 0 ] || return 1
  perl -e '
    my $ready = "";
    vec($ready, fileno(STDIN), 1) = 1;
    exit 1 unless select($ready, undef, undef, 0) > 0;
    exit((sysread(STDIN, my $byte, 1) || 0) > 0 ? 0 : 1);
  '
}

# Bound the complete read, including a producer that writes but never closes.
# Preserve trailing newlines and propagate timeout instead of sending a prefix.
read_message_stdin() {
  local destination="$1" contents timeout_hint
  timeout_hint="${2:-supply positional text or --message-file, or close stdin}"
  contents="$(perl -e '
    my $hint = shift @ARGV;
    $SIG{ALRM} = sub { die "stdin timed out after 2 seconds; $hint\n" };
    alarm 2;
    local $/;
    my $body = <STDIN>;
    alarm 0;
    print defined($body) ? $body : "", "\1";
  ' "$timeout_hint")" || return $?
  printf -v "$destination" '%s' "${contents%$'\001'}"
}

# Read one bounded UTF-8/text message without interpreting it as shell input.
# Set destination by name because this library supports Bash 3.2.
read_message_file() {
  local destination="$1" path="$2"
  case "$path" in '') die "--message-file needs a path" ;; esac
  [ ! -L "$path" ] || die "--message-file must not be a symlink"
  [ -f "$path" ] || die "--message-file must name an existing regular file"
  [ -r "$path" ] || die "--message-file is not readable"
  # Read and validate one opened inode, so a concurrent path replacement
  # cannot bypass the size or symlink checks. The suffix preserves trailing
  # newlines through command substitution; Bash variables cannot hold NUL.
  local contents marker='__TMUX_MESSAGE_FILE_END_7d2f4b1a__' status
  if contents="$(perl -MFcntl=:DEFAULT -e '
    use Fcntl qw(:mode);
    my ($path, $maximum) = @ARGV;
    sysopen(my $fh, $path, O_RDONLY | O_NOFOLLOW | O_NONBLOCK)
      or die "--message-file is not readable\n";
    my @stat = stat($fh);
    S_ISREG($stat[2]) or die "--message-file must name a regular file\n";
    $stat[7] <= $maximum or die "--message-file exceeds the ${maximum}-byte limit\n";
    my $data = "";
    while (length($data) <= $maximum) {
      my $read = sysread($fh, my $part, 65536);
      defined($read) or die "--message-file could not be read\n";
      last if $read == 0;
      $data .= $part;
    }
    length($data) <= $maximum or die "--message-file exceeds the ${maximum}-byte limit\n";
    index($data, "\0") < 0 or die "--message-file must contain text without NUL bytes\n";
    print $data, "__TMUX_MESSAGE_FILE_END_7d2f4b1a__";
  ' "$path" 1048576)"; then
    :
  else
    status=$?
    [ "$status" -ne 0 ] || die "could not read --message-file"
    return "$status"
  fi
  case "$contents" in
    *"$marker") contents="${contents%"$marker"}" ;;
    *) die "could not read --message-file" ;;
  esac
  printf -v "$destination" '%s' "$contents"
}

# display-message -t exits 0 with empty output for a closed pane id, so check the list.
pane_alive() {
  local panes
  panes="$(tmux list-panes -a -F '#{pane_id}')"
  printf '%s\n' "$panes" | grep -qx -- "$1"
}

# Only tmux-ask populates this, under the identity lock. Never inherit a
# caller's lookup cache in a fresh delivery worker.
unset ask_snapshot
require_python3() {
  command -v python3 >/dev/null 2>&1 || die "Python 3.9+ is required (python3 not found on PATH)"
}

agents_core() {
  require_python3
  agents_module core "$@"
}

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
  local p id name mission requester peers
  case "$2:$#" in
    pane_in_mode:2|@shell:2)
      tmux display-message -p -t "$1" "#{$2}" 2>/dev/null
      return ;;
  esac
  if [ -n "${ask_snapshot:-}" ] && [ "$#" = 2 ]; then
    while IFS='|' read -r p id name mission requester peers; do
      [ "$p" = "$1" ] || continue
      case "$2" in
        @agent_id) printf '%s' "$id"; return ;;
        @agent) printf '%s' "$name"; return ;;
        @mission) printf '%s' "$mission"; return ;;
        @last_requester) printf '%s' "$requester"; return ;;
        @peers) printf '%s' "$peers"; return ;;
      esac
    done <<<"$ask_snapshot"
  fi
  if [ "$2:$#" = @agent_id:2 ]; then pane_agent_id "$1"; return; fi
  registry get "$@"
}

pane_name() {
  tmux display-message -p -t "$1" '#{@agent}' 2>/dev/null
}

# Plain shell panes may be inspected, but must never receive agent prompts.
require_agent_pane() {
  local name
  if [ "$(tmux show-options -pqv -t "$1" @shell 2>/dev/null)" = 1 ]; then
    name="$(pane_name "$1")"
    die "${name:-$1} is a shell, not an agent"
  fi
}

pane_command() {
  tmux display-message -p -t "$1" '#{pane_current_command}' 2>/dev/null
}

# A launcher can remain the foreground shell while its agent runs below it.
# This is for peers/connect, not the budgeted tmux-agents list build.
pane_agent_command() {
  local snapshot id pid dead tracked shell raw kind executable processes codex_homes
  snapshot="$(tmux display-message -p -t "$1" '#{@agent_id}|#{pane_pid}|#{pane_dead}|#{@tracked}|#{@shell}|#{pane_current_command}')" || return 2
  IFS='|' read -r id pid dead tracked shell raw <<< "$snapshot"
  # --detect is only for explicit role claims with no recorded kind. It returns
  # kind|pid, so the caller may inspect that process's resume arguments.
  local detect="${2:-}" candidates='' match
  if [ "$detect" = --detect ]; then
    [ "$shell" != 1 ] && [ "$dead" != 1 ] || return 1
    resolve_codex_homes codex_homes
    candidates='|claude|codex|'
    local profile
    for profile in ${codex_homes:-}; do
      profile="${profile%%=*}"
      codex_home_for "$profile" >/dev/null && candidates="$candidates$profile|"
    done
    executable=''
  else
    if [ "$tracked" != 1 ] || [ "$shell" = 1 ]; then printf '%s\n' "$raw"; return; fi
    kind="$(record_get "$id" kind)"
    case "$kind" in
      claude|codex) executable="$kind" ;;
      '') printf '%s\n' "$raw"; return ;;
      *) resolve_codex_homes codex_homes
         if codex_home_for "$kind" >/dev/null; then executable=codex
         else printf '%s\n' "$raw"; return; fi ;;
    esac
  fi
  if [ "$dead" != 1 ]; then
    # In detect mode, 1 means no match and 2 means inspection failed.
    processes="$(ps -axo pid=,ppid=,comm=)" || return 2
    match="$(printf '%s\n' "$processes" | awk -v root="$pid" -v executable="$executable" -v candidates="$candidates" '
      { parent[$1]=$2; command[$1]=$0
        sub(/^[[:space:]]*[0-9]+[[:space:]]+[0-9]+[[:space:]]+/, "", command[$1])
        sub(/^.*\//, "", command[$1]) }
      END {
        best_depth=-1
        for (pid in parent) {
          if (length(candidates)) {
            if (!index(candidates, "|" command[pid] "|")) continue
          } else if (command[pid] != executable) continue
          cursor=pid; visited="|"; depth=0
          while ((cursor in parent) && !index(visited, "|" cursor "|")) {
            if (cursor == root) {
              # Prefer the nearest agent wrapper, retaining named profiles.
              if (best_depth < 0 || depth < best_depth || (depth == best_depth && pid+0 < best_pid+0)) {
                best_depth=depth; best_pid=pid
              }
              break
            }
            visited=visited cursor "|"; cursor=parent[cursor]; depth++
          }
        }
        if (best_depth >= 0) print command[best_pid] "|" best_pid
      }')" || return 2
    if [ -n "$match" ]; then
      if [ "$detect" = --detect ]; then
        if [ "${match%%|*}" = codex ]; then
          local process_home detected_profile
          process_home="$(process_codex_home "${match#*|}" || true)"
          detected_profile="$(codex_profile_for_home "$process_home" || true)"
          [ -z "$process_home" ] || [ -z "$detected_profile" ] || match="$detected_profile|${match#*|}"
        fi
        printf '%s\n' "$match"
      else printf '%s\n' "$kind"; fi
      return
    fi
  fi
  [ "$detect" != --detect ] || return 1
  printf '%s (exited)\n' "$kind"
}

# Inspect only the matched process, never the caller's CODEX_HOME. Unreadable
# environments leave the kind as codex. Do not print other environment values.
process_codex_home() {
  case "$(uname -s)" in
    Linux)
      cat "/proc/$1/environ" 2>/dev/null | perl -0ne '
        if (/^CODEX_HOME=(.*)\0?$/s) { my $home=$1; $home =~ s/\0$//; print $home; exit }
      ' ;;
    Darwin)
      ps -E -p "$1" -o command= 2>/dev/null | perl -ne '
        if (/(?:^|\s)CODEX_HOME=(\S+)/) { print $1; exit }
      ' ;;
    *) return 1 ;;
  esac
}

# Full adapters retain priority over same-named PATH executables.
full_agent_kind() {
  case "$1" in claude|codex) return 0 ;; esac
  codex_home_for "$1" >/dev/null
}

# Accept a command basename, not shell syntax or an arbitrary path. Search
# external executables only; querying a kind must never execute that command.
agent_executable() {
  case "$1" in ''|-*|*[!a-zA-Z0-9._+-]*) return 1 ;; esac
  local executable
  executable="$(PATH="${TMUX_SPAWN_BIN:+$TMUX_SPAWN_BIN:}$PATH" type -P "$1")" || return 1
  [ -f "$executable" ] && [ -x "$executable" ] || return 1
  printf '%s\n' "$executable"
}

# Return the naming prefix while preserving configured profile priority.
name_kind_for() {
  case "$1" in
    claude|codex) printf '%s\n' "$1" ;;
    '') return 1 ;;
    *) if codex_home_for "$1" >/dev/null; then printf '%s\n' codex
       else agent_executable "$1" >/dev/null || return 1; printf '%s\n' "$1"; fi ;;
  esac
}

# Naming must describe the target agent, not a foreground launch wrapper.
# start/spawn validate kinds when writing records. An unrecognised kind is
# stale (e.g. a removed profile): use the existing unrecorded-pane fallback,
# not a prefix invented from unvalidated data.
pane_name_kind() {
  local aid kind="" codex_homes
  aid="$(pane_agent_id "$1")"
  if valid_agent_id "$aid"; then kind="$(record_get "$aid" kind)"; fi
  case "$kind" in
    ''|claude|codex) ;;
    *) resolve_codex_homes codex_homes ;;
  esac
  name_kind_for "$kind" || pane_command "$1"
}

pane_location() {
  tmux display-message -p -t "$1" '#{session_name}:#{window_index}.#{pane_index}' 2>/dev/null
}

# Print the id of the pane named $1, if any.
find_pane() {
  local p _id name _rest
  if [ -n "${ask_snapshot:-}" ]; then
    while IFS='|' read -r p _id name _rest; do
      if [ "$name" = "$1" ]; then printf '%s\n' "$p"; return; fi
    done <<<"$ask_snapshot"
    return 0
  fi
  tmux list-panes -a -F '#{pane_id} #{@agent}' | awk -v n="$1" '$2 == n { print $1; exit }'
}

# The pane this script acts for: --from (a name or pane id), else $TMUX_PANE.
# Codex runs commands in a shared app-server daemon whose TMUX_PANE is the
# pane it started in, so agents pass --from with their own name.
self_pane() {
  # Ordinary terminal commands can still target their local pane. Agent
  # commands need a verified binding or an explicit sender.
  if [ -z "${FROM_PANE:-}" ] && [ "${1:-}" != locator ] &&
     [ -n "${TMUX_AGENTS_ID-}${TMUX_AGENTS_PINNED-}${CLAUDECODE-}${CODEX_THREAD_ID-}" ]; then
    require_trusted_pane
  fi
  local pane="${FROM_PANE:-${TMUX_PANE:-}}" mine
  [ -n "$pane" ] || die "not inside a tmux pane (pass --from <your name>)"
  case "$pane" in
    %*) ;;
    *)
      pane="$(find_pane "$FROM_PANE")"
      if [ -z "$pane" ]; then
        # An unknown --from from a freshly opened, unnamed agent: name its
        # own pane, as long as $TMUX_PANE can be trusted to be that pane.
        mine="${TMUX_PANE:-}"
        if trusted_pane && [ -n "$mine" ] && pane_alive "$mine" && [ -z "$(pane_name "$mine")" ]; then
          auto_name "$mine" >/dev/null || die "couldn't give pane $mine a name"
          pane="$mine"
        elif trusted_pane && [ -n "$mine" ] && [ -n "$(pane_name "$mine")" ]; then
          die "no agent named '$FROM_PANE'; you are $(pane_name "$mine") (pass --from $(pane_name "$mine"))"
        else
          die "no agent named '$FROM_PANE'"
        fi
      fi
      ;;
  esac
  pane_alive "$pane" || die "pane $pane no longer exists"
  printf '%s\n' "$pane"
}

# Reject stale pane numbers and inherited markers before inferring a sender.
trusted_pane() {
  [ -n "${TMUX:-}" ] && [ -n "${TMUX%%,*}" ] && [[ ${TMUX_PANE:-} =~ ^%[0-9]+$ ]] || return 1
  valid_agent_id "${TMUX_AGENTS_ID:-}" || return 1
  [ "$(pane_agent_id "$TMUX_PANE")" = "$TMUX_AGENTS_ID" ]
}

require_trusted_pane() {
  trusted_pane || die "untrusted pane: pass --from ${1:-ME} or restart via tmux-agents start claude or tmux-agents start codex. Pre-upgrade clients need a restart for implicit identity."
}

# Give unnamed pane $1 a generated name (<command>-<dir>-<N>) and print it.
# Unless $2 is "quiet", tell the caller on stderr that this is now its name.
auto_name() {
  local n try
  # Runs inside $(...), where set -e doesn't apply: check every step. Two
  # agents naming themselves at once can pick the same name, so confirm it
  # is ours alone after writing, and move on to the next number if not.
  for try in 1 2 3; do
    n="$(suggest_name "$1")" || return 1
    set_name "$1" "$n" || return 1
    [ "$(tmux list-panes -a -F '#{pane_id} #{@agent}' | awk -v n="$n" '$2 == n && !seen[$1]++' | wc -l | tr -d ' ')" -gt 1 ] || break
    tmux set-option -pu -t "$1" @agent 2>/dev/null || true
    [ "$try" -lt 3 ] || return 1
    sleep "0.$((RANDOM % 5))$((RANDOM % 10))"
  done
  refresh_labels
  [ "${2:-}" = quiet ] || printf '%s: this pane had no name, so it is now "%s"; pass --from %s from now on\n' "$(basename "$0")" "$n" "$n" >&2
  printf '%s\n' "$n"
}

valid_name() {
  case "$1" in
    ''|*[!A-Za-z0-9._~-]*) return 1 ;;
    *) return 0 ;;
  esac
}

# Replace each disallowed byte with '-' regardless of the caller's locale.
sanitize_name() {
  printf '%s' "$1" | LC_ALL=C tr -c 'A-Za-z0-9._~-' '-'
}

# Suggest "<command>-<dir>-<N>" for pane $1: dir is the cwd basename (~ for
# home), N is one past the highest number already used with that prefix.
# Shells are left out of the prefix, since the agent hasn't started yet.
# Extra args count as taken names (suggestions not yet applied).
suggest_name() {
  local pane="$1"; shift
  name_for "$(pane_name_kind "$pane")" "$(tmux display-message -p -t "$pane" '#{pane_current_path}')" "$@"
}

# Name for command $1 running in directory $2; extra args count as taken.
name_for() {
  local cmd="$1" dir="$2" base max
  shift 2
  if [ "$dir" = "$HOME" ]; then
    dir="~"
  else
    dir="$(sanitize_name "$(basename "$dir")")"
  fi
  case "$cmd" in
    bash|zsh|fish|sh|dash|ksh|tcsh|nu|'') base="$dir" ;;
    *) base="$(sanitize_name "$cmd")-$dir" ;;
  esac
  max="$( { tmux list-panes -a -F '#{@agent}'; [ $# -eq 0 ] || printf '%s\n' "$@"; } | awk -v b="$base-" '
    index($0, b) == 1 { n = substr($0, length(b) + 1); if (n ~ /^[0-9]+$/ && n + 0 > m) m = n + 0 }
    END { print m + 0 }')"
  printf '%s-%d\n' "$base" "$((max + 1))"
}

# $1, or $1-2, $1-3... whichever no pane holds yet.
unique_name() {
  local base="$1" name="$1" n=1
  while [ -n "$(find_pane "$name")" ]; do
    n=$((n + 1))
    name="$base-$n"
  done
  printf '%s\n' "$name"
}

# Hidden sub agents live in one session per project: agents-<project>.
# The project is the git root's basename, else the directory's; tmux
# session names can't hold '.' or ':'.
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

# Mission records share the main checkout's name across linked worktrees.
# Filesystem-only: never consult tmux configuration.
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

# The project pane $1 belongs to, as in agents-<project>: a hidden sub
# agent's from its session, any other pane's from its directory.
pane_project() {
  settings_get AGENTS_PREFIX TMUX_AGENTS_PREFIX @tmux_agents_session_prefix agents
  local session p
  session="$(tmux display-message -p -t "$1" '#{session_name}')"
  if is_agents_session "$session"; then p="$session"
  else p="$(agents_session_for "$(tmux display-message -p -t "$1" '#{pane_current_path}')")"
  fi
  printf '%s\n' "${p#"$AGENTS_PREFIX"-}"
}

is_agents_session() {
  settings_get AGENTS_PREFIX TMUX_AGENTS_PREFIX @tmux_agents_session_prefix agents
  case "$1" in "$AGENTS_PREFIX"-*) return 0 ;; *) return 1 ;; esac
}

# Succeeds if the user seems busy in pane $1: it is in copy mode (they're
# scrolling it, and Enter would go to copy mode), or a client is showing it
# and had a keypress in the last TMUX_ASK_IDLE_SECS (default 8).
user_busy() {
  [ "$(tmux display-message -p -t "$1" '#{pane_in_mode}')" != 1 ] || return 0
  user_typing "$1"
}

# Succeeds if a client showing pane $1 had a keypress (or scroll) in the
# last TMUX_ASK_IDLE_SECS (default 8).
user_typing() {
  local idle_secs
  settings_get idle_secs TMUX_ASK_IDLE_SECS @tmux_agents_ask_idle_secs 8
  tmux list-clients -F '#{pane_id} #{client_activity}' | awk -v p="$1" -v now="$(date +%s)" \
    -v w="$idle_secs" '$1 == p && now - $2 < w { f = 1 } END { exit !f }'
}

# Paste tokens are independent of retained message files and agent identity.
new_message_id() { printf 'm%s\n' "$(od -An -N6 -tx1 /dev/urandom | tr -d ' \n')"; }

# State migration is only called by writers, never display paths or tool hooks.
# A filesystem lock serializes first writers; the server option is authoritative.
migrate_turn_state() {
  [ "$(tmux show-options -sqv @tmux_agents_state_version)" != 1 ] || return 0
  local dir
  dir="$(sessions_dir)"; dir="${dir%/sessions}"
  mkdir -p "$dir"
  perl -MFcntl=:flock -e '
    my ($dir, $lib) = @ARGV;
    open(my $lock, ">>", "$dir/.state-migration.lock") or die "$!";
    $SIG{ALRM} = sub { die "lock timeout after 5 seconds: $dir/.state-migration.lock\n" };
    alarm 5;
    flock($lock, LOCK_EX) or die "$!";
    alarm 0;
    system("/bin/bash", "-c", q{. "$1"; _migrate_turn_state_locked}, "migration", $lib);
    exit($? == -1 ? 1 : $? >> 8);
  ' "$dir" "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
}

_migrate_turn_state_locked() {
  [ "$(tmux show-options -sqv @tmux_agents_state_version)" != 1 ] || return 0
  local pane tracked state parent perm asking explicit activity terminal key dir
  while IFS='|' read -r pane tracked state parent perm asking explicit; do
    [ -n "$pane" ] || continue
    if [ "$tracked" = 1 ]; then
      terminal=idle; [ -z "$parent" ] || terminal="done"
      case "$state" in
        working)
          activity="$(tmux show-options -pqv -t "$pane" @activity)"
          case "$activity" in 'waiting for '*)
            agent_set_state "$pane" "$terminal"
            tmux set-option -pu -t "$pane" @activity
            ;; esac
          ;;
        needs_you)
          if [ -z "$perm$asking$explicit" ]; then agent_set_state "$pane" "$terminal"; fi
          ;;
      esac
    fi
    for key in awaiting waiting_on request_local_work request_local_done request_notify_digest; do
      tmux set-option -pu -t "$pane" "@$key"
    done
  done < <(tmux list-panes -a -F '#{pane_id}|#{@tracked}|#{@state}|#{@parent}|#{@perm_since}|#{@asking}|#{@explicit_needs_you}')
  dir="$(sessions_dir)"; dir="${dir%/sessions}/requests"
  # Only this server's fixed ledger child; never the queue or retained messages.
  rm -rf -- "$dir"
  tmux set-option -s @tmux_agents_state_version 1
}

# Return claude, codex (including a configured profile), or unknown for a
# tracked receiver. Never infer an agent adapter from its pane command.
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

# Durable originals are independent of the delivery queue and need no socket I/O.
messages_dir() {
  local dir
  dir="$(sessions_dir)"
  printf '%s/messages\n' "${dir%/sessions}"
}

prune_messages() {
  local dir="$1"
  [ -d "$dir" ] || return 0
  find "$dir" -type f -name '*.txt' -mmin +10079 -delete
}

# Save explicitly attached text once; ordinary message formatting has no storage side effects.
store_message() {
  local text="$1" id="$2" dir
  dir="$(messages_dir)"
  (umask 077; mkdir -p "$dir") || return 1
  prune_messages "$dir" || return 1
  printf '%s' "$text" | agents_core retain "$dir" "$id"
}

# Spawn prompts and digests bypass publication. Read the same printf templates
# as tmux_agents_ask without starting an interpreter or evaluating message data.
_message_body() {
  local kind="$1" sender="$2" text="$3" receiver="$4" token="$5" flags="${6:-}" adapter="${7:-}"
  local lib="${BASH_SOURCE[0]}" key format envelope footer label="$1 from $2 to $4"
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
  done < "${lib%/*}/tmux_agents_messages.txt"
  return 1
}

request_body() {
  _message_body request "$1" "$2" "$3" "${6:-}" "${4:-}" "$(request_receiver_kind "${5:-}")"
}

reply_body() { _message_body reply "$1" "$2" "$3" "${4:-}"; }
notice_body() { _message_body notice "$1" "$2" "$3" "${4:-}"; }

# Give pane $1 the name $2, refusing names another pane already holds.
set_name() {
  valid_name "$2" || die "invalid name '$2' (use letters, digits, . _ ~ and -)"
  local owner
  owner="$(find_pane "$2")"
  if [ -n "$owner" ] && [ "$owner" != "$1" ]; then
    die "name '$2' is already used by pane $owner"
  fi
  ensure_agent_ids || return 1
  ensure_agent_id "$1" >/dev/null || return 1
  agent_set "$1" @agent "$2"
}

# Print live peer ids of pane $1, one per line, pruning dead ones.
get_peers() {
  local raw id live=""
  if [ -n "${ask_snapshot:-}" ]; then raw="$(agent_get "$1" @peers)"
  else raw="$(tmux display-message -p -t "$1" '#{@peers}' 2>/dev/null)"; fi
  for id in $raw; do
    if pane_alive "$id" && [ "$(tmux show-options -pqv -t "$id" @shell)" != 1 ] &&
        [ "$(tmux show-options -pqv -t "$1" @shell)" != 1 ]; then
      live="$live $id"
      printf '%s\n' "$id"
    fi
  done
  live="${live# }"
  if [ "$live" != "$raw" ]; then
    set_peers "$1" "$live"
  fi
}

set_peers() {
  if [ -n "$2" ]; then
    agent_set "$1" @peers "$2"
  else
    agent_unset "$1" @peers 2>/dev/null || true
  fi
}

is_peer() {
  # Capture first: piping into grep -q can SIGPIPE get_peers under pipefail.
  local peers
  peers="$(get_peers "$1")"
  printf '%s\n' "$peers" | grep -qx -- "$2"
}

add_peer() {
  # The same identity is back; reusing its label must not clear history.
  local name cur
  name="$(pane_agent_id "$2")"
  cur="$(closed_names "$1")"
  case " $cur " in
    *" $name "*) cur="$(printf '%s\n' "$cur" | awk -v n="$name" '{ for (i = 1; i <= NF; i++) if ($i != n) o = o (o ? " " : "") $i } END { print o }')"
      if [ -n "$cur" ]; then tmux set-option -p -t "$1" @closed "$cur"; else tmux set-option -pu -t "$1" @closed; fi ;;
  esac
  is_peer "$1" "$2" && return 0
  set_peers "$1" "$(get_peers "$1" | tr '\n' ' ')$2"
}

remove_peer() {
  set_peers "$1" "$(get_peers "$1" | grep -vx -- "$2" | tr '\n' ' ' | sed 's/ $//')"
}

# Resolve a name, pane id, or tmux target to a pane id.
resolve_pane() {
  local id
  id="$(find_pane "$1")"
  if [ -z "$id" ]; then
    # Only something that looks like a tmux target goes to tmux: %12, 2,
    # 2.1, work:2, work:2.1. tmux matches anything else loosely, by window
    # name too, so a closed agent's name like "blog.example.io-1" resolved
    # to a pane in a window called "blog.example.io": the message went to
    # whoever was there instead of failing.
    is_target "$1" || die "no agent named '$1' (it may have been closed or renamed; see tmux-peers)"
    id="$(tmux display-message -p -t "$1" '#{pane_id}' 2>/dev/null)" || id=""
  fi
  if [ -z "$id" ] || ! pane_alive "$id"; then die "no pane named or targeted by '$1'"; fi
  printf '%s\n' "$id"
}

# Succeeds if $1 is a pane id or a numeric tmux target: %12, 2, 2.1,
# work:2, work:2.1 (session names may hold anything but ':').
is_target() {
  local re='^(%[0-9]+|([^:]+:)?[0-9]+(\.[0-9]+)?)$'
  [[ $1 =~ $re ]]
}

# Space-separated word lists in pane option $2 of pane $1.
add_word() {
  local cur
  cur="$(tmux show-options -pqv -t "$1" "$2" 2>/dev/null)"
  case " $cur " in *" $3 "*) return 0 ;; esac
  tmux set-option -p -t "$1" "$2" "${cur:+$cur }$3"
}

remove_word() {
  local cur
  cur="$(tmux show-options -pqv -t "$1" "$2" 2>/dev/null)"
  cur="$(printf '%s\n' "$cur" | awk -v n="$3" '{ for (i = 1; i <= NF; i++) if ($i != n) o = o (o ? " " : "") $i } END { print o }')"
  if [ -n "$cur" ]; then tmux set-option -p -t "$1" "$2" "$cur"; else tmux set-option -pu -t "$1" "$2" 2>/dev/null || true; fi
}

# IDs of agents the user closed that pane $1 was connected to (@closed).
closed_names() {
  tmux show-options -pqv -t "$1" @closed 2>/dev/null
}

# Before killing pane $1: tell each of its peers, passively, that the user
# closed it, so a later tmux-ask gets a clear answer instead of "no pane".
# $2, if given, is the pane doing the closing; it already knows.
note_closed() {
  local name peer cur
  name="$(pane_agent_id "$1")"
  [ -n "$name" ] || return 0
  for peer in $(get_peers "$1"); do
    [ "$peer" != "${2:-}" ] || continue
    cur="$(closed_names "$peer")"
    case " $cur " in *" $name "*) continue ;; esac
    tmux set-option -p -t "$peer" @closed "${cur:+$cur }$name"
  done
}

# Resolve a name to a connected peer of pane $1.
resolve_peer() {
  local id closed_id
  if [ -z "$(find_pane "$2")" ]; then
    for closed_id in $(closed_names "$1"); do
      [ "$(agent_name_by_id "$closed_id")" != "$2" ] || die "'$2' was closed by the user. Don't reopen it on your own; if the user asks for it back, tmux-spawn --resume $2 brings it back with its conversation. Otherwise, if you still need it, spawn a new sub agent and pass along any report paths it gave you."
    done
  fi
  id="$(resolve_pane "$2")"
  is_peer "$1" "$id" || die "'$2' is not connected to $(label "$1"). If that isn't you, pass --from <your name> (see tmux-peers)"
  printf '%s\n' "$id"
}

# Pane border label: "name ⇄ peer1, peer2" on named panes, blank on others.
BORDER_FORMAT='#{?#{@agent}, #[bold]#{@agent}#[nobold]#{?#{==:#{@shell},1},,#{?#{@peer_names}, ⇄ #{@peer_names}, (not connected)}} ,}'

# Store each named pane's peer names in @peer_names for the border label,
# and show a border line only in windows that hold named panes.
refresh_labels() {
  local panes id peer n names win agents
  panes="$(tmux list-panes -a -F '#{pane_id} #{@agent}' | awk 'NF == 2 && !seen[$1]++ { print $1 }')"
  for id in $panes; do
    names=""
    for peer in $(get_peers "$id"); do
      n="$(pane_name "$peer")"
      names="${names:+$names, }${n:-$peer}"
    done
    tmux set-option -p -t "$id" @peer_names "$names"
  done

  for win in $(tmux list-windows -a -F '#{window_id}' | sort -u); do
    agents="$(tmux list-panes -t "$win" -F '#{@agent}')"
    if [ -n "$(printf '%s' "$agents" | tr -d '\n')" ]; then
      tmux set-option -w -t "$win" pane-border-status top
      tmux set-option -w -t "$win" pane-border-format "$BORDER_FORMAT"
      tmux set-option -w -t "$win" @agents_border 1
    elif [ "$(tmux show-options -wqv -t "$win" @agents_border)" = 1 ]; then
      tmux set-option -wu -t "$win" pane-border-status
      tmux set-option -wu -t "$win" pane-border-format
      tmux set-option -wu -t "$win" @agents_border
    fi
  done
}

label() {
  local name
  name="$(pane_name "$1")"
  printf '%s (%s)' "${name:-unnamed}" "$1"
}

# Session records use hidden agent IDs as filenames. name is a label;
# id remains the Claude/Codex conversation ID. parent is an agent ID,
# parent_name is a display snapshot. agent_id explicitly marks the format.
sessions_dir() {
  local sock="${TMUX:-default}"
  sock="${sock%%,*}"; sock="${sock##*/}"
  printf '%s/tmux-agents/%s/sessions\n' "${XDG_STATE_HOME:-$HOME/.local/state}" "${sock:-default}"
}

# Identity helpers never run merely from sourcing this file.
valid_agent_id() {
  [ "${#1}" -eq 13 ] || return 1
  case "$1" in a*) ;; *) return 1 ;; esac
  case "${1#a}" in *[!0-9a-f]*) return 1 ;; esac
}

new_agent_id() {
  local aid dir
  dir="$(sessions_dir)"
  while :; do
    aid="a$(od -An -N6 -tx1 /dev/urandom | tr -d ' \n')" || return 1
    valid_agent_id "$aid" || return 1
    [ ! -e "$dir/$aid" ] && [ -z "$(find_pane_by_id "$aid")" ] || continue
    printf '%s\n' "$aid"
    return 0
  done
}

pane_agent_id() {
  tmux display-message -p -t "$1" '#{@agent_id}' 2>/dev/null
}

find_pane_by_id() {
  valid_agent_id "$1" || return 1
  tmux list-panes -a -F '#{pane_id} #{@agent_id}' | awk -v id="$1" '$2 == id { print $1; exit }'
}

_ensure_agent_id_locked() {
  local pane="$1" requested="${2:-}" aid owner
  pane_alive "$pane" || return 1
  [ "$(tmux show-option -pqv -t "$pane" @shell)" != 1 ] || return 1
  aid="$(pane_agent_id "$pane")"
  if [ -n "$requested" ]; then
    valid_agent_id "$requested" || return 1
    [ -z "$aid" ] || [ "$aid" = "$requested" ] || return 1
    owner="$(find_pane_by_id "$requested")"
    [ -z "$owner" ] || [ "$owner" = "$pane" ] || return 1
    aid="$requested"
  elif ! valid_agent_id "$aid"; then
    aid="$(new_agent_id)" || return 1
    # Only mark IDs allocated here, never ones a wrapper found in use.
    if [ "${3:-}" = wrapper ]; then
      tmux set-option -p -t "$pane" @codex_wrapper_id "$aid" || return 1
    fi
  fi
  tmux set-option -p -t "$pane" @agent_id "$aid" || return 1
  printf '%s\n' "$aid"
}

# Print the pane's stable ID. An explicit ID restores a closed identity;
# refuse to overwrite another identity or adopt an ID already live elsewhere.
ensure_agent_id() {
  [ "$(tmux show-option -pqv -t "$1" @shell)" != 1 ] || return 1
  local aid
  aid="$(pane_agent_id "$1")" || return 1
  if valid_agent_id "$aid"; then
    [ -z "${2:-}" ] || [ "$aid" = "$2" ] || return 1
    printf '%s\n' "$aid"
    return 0
  fi
  # Expanded by the child shell, Perl, or generated script, not this shell.
  # shellcheck disable=SC2016
  agent_identity_lock exclusive /bin/bash -c '. "$1"; _ensure_agent_id_locked "$2" "$3" "$4"' \
    identity "${BASH_SOURCE[0]}" "$1" "${2:-}" "${3:-}"
}

agent_name_by_id() {
  local pane
  valid_agent_id "$1" || return 1
  pane="$(find_pane_by_id "$1")"
  if [ -n "$pane" ]; then pane_name "$pane"; else record_get "$1" name; fi
}

record_ids_by_name() {
  local dir f
  dir="$(sessions_dir)"
  for f in "$dir"/*; do
    [ -f "$f" ] || continue
    valid_agent_id "${f##*/}" || continue
    [ "$(record_get "${f##*/}" name)" != "$1" ] || printf '%s\n' "${f##*/}"
  done
}

# Call BEFORE a queue shared lock, never upgrade shared -> exclusive.
# The optional queue root exists for isolated migration tests, not settings.
# A completed check uses only builtins (including sessions_dir).
ensure_agent_ids() {
  local dir
  dir="$(sessions_dir)"
  [ ! -f "$dir/.ids-v1" ] || return 0
  # Expanded by the child shell, Perl, or generated script, not this shell.
  # shellcheck disable=SC2016
  agent_identity_lock exclusive /bin/bash -c '. "$1"; _migrate_agent_ids_locked "$2"' \
    migrate "${BASH_SOURCE[0]}" "${1:-}"
}

# Caller holds identity EX lock. Journal the original names/options before
# replacing anything; replay it until the final marker is written. The journal
# also disambiguates legacy names that happen to look exactly like agent IDs.
_migrate_agent_ids_locked() {
  local dir root sock
  dir="$(sessions_dir)"
  [ ! -f "$dir/.ids-v1" ] || return 0
  root="${1:-/tmp/tmux-agents-$(id -u)/queue}"
  sock="${TMUX:-default}"; sock="${sock%%,*}"; sock="${sock##*/}"
  mkdir -p "$dir" || return 1
  perl -MFile::Temp=tempfile,tempdir -MFile::Copy=copy -MJSON::PP -e '
    use strict; use warnings;
    my ($dir, $root, $sock) = @ARGV;
    sub read_file {
      my ($f) = @_; open(my $h, "<", $f) or die "$f: $!";
      local $/; my $text = <$h>; close $h; return defined($text) ? $text : "";
    }
    sub atomic {
      my ($f, $text) = @_;
      my ($h, $tmp) = tempfile(".ids-write.XXXXXX", DIR => ($f =~ m{^(.*)/} ? $1 : "."), UNLINK => 0);
      print {$h} $text or die "$tmp: $!"; close($h) or die "$tmp: $!";
      rename($tmp, $f) or die "$tmp -> $f: $!";
    }
    sub fields {
      my ($text) = @_; my %v;
      for (split /\n/, $text) { $v{$1} = $2 if /^([^=]+)=(.*)$/; }
      return \%v;
    }
    sub replace_fields {
      my ($text, $values) = @_;
      my @lines = grep { !/^([^=]+)=/ || !exists $values->{$1} } split /\n/, $text;
      push @lines, map { $_ . "=" . $values->{$_} } grep { length $values->{$_} } sort keys %$values;
      return join("\n", @lines) . "\n";
    }
    sub tmux_set {
      my ($pane, $key, $value) = @_;
      system("tmux", "set-option", "-p", "-t", $pane, $key, $value) == 0 or die "tmux set $pane $key failed";
    }
    open(my $ph, "-|", "tmux", "list-panes", "-a", "-F", "#{pane_id}\t\#{\@agent}\t\#{\@agent_id}\t\#{\@closed}\t\#{\@shell}") or die "tmux: $!";
    my (%panes, %used, %live);
    while (<$ph>) {
      chomp; my ($p, $name, $id, $closed, $shell) = split /\t/, $_, -1;
      next if $shell eq "1";
      $panes{$p} = {name=>$name, id=>$id, closed=>$closed};
      $used{$id} = 1 if length $id;
      $live{$name} = $p if length $name;
    }
    close($ph) or die "tmux snapshot failed";
    opendir(my $dh, $dir) or die "$dir: $!";
    my @files = sort grep { !/^\./ && -f "$dir/$_" } readdir($dh); closedir($dh);
    # Publish a complete, permanent snapshot before any migration writes.
    # A killed copy leaves only a staging directory; retry copies the still
    # untouched records afresh. Never replace an already published backup.
    my $backup = "$dir/.pre-ids-v1";
    if (!-d $backup) {
      die "migration journal exists without original backup: $dir" if -e "$dir/.ids-journal";
      my $stage = tempdir(".pre-ids-v1.XXXXXX", DIR => $dir, CLEANUP => 0);
      for my $file (@files) {
        copy("$dir/$file", "$stage/$file") or die "backup $file: $!";
      }
      rename($stage, $backup) or die "publish backup $backup: $!";
    }
    $used{$_} = 1 for @files;
    sub fresh_id {
      while (1) {
        open(my $random, "<", "/dev/urandom") or die "urandom: $!";
        read($random, my $bytes, 6) == 6 or die "short random read"; close($random);
        my $id = "a" . unpack("H*", $bytes);
        next if $used{$id}; $used{$id} = 1; return $id;
      }
    }
    my $journal = "$dir/.ids-journal";
    my $plan;
    if (-f $journal) { $plan = decode_json(read_file($journal)); }
    else {
      $plan = {names=>{}, records=>[], panes=>{}};
      # Existing new-format records recover mappings even if an old record
      # was already deleted by an interrupted conversion.
      for my $file (@files) {
        my $v = fields(read_file("$dir/$file"));
        if ($file =~ /^a[0-9a-f]{12}$/ && ($v->{agent_id}//"") eq $file) {
          $plan->{names}{$v->{name}} = $file if length($v->{name}//"");
        }
      }
      for my $p (sort keys %panes) {
        my $v = $panes{$p}; next unless length $v->{name};
        my $id = $v->{id} =~ /^a[0-9a-f]{12}$/ ? $v->{id} : ($plan->{names}{$v->{name}} // fresh_id());
        $plan->{names}{$v->{name}} = $id;
        $plan->{panes}{$p} = {%$v, id=>$id};
      }
      for my $file (@files) {
        my $text = read_file("$dir/$file"); my $v = fields($text);
        next if $file =~ /^a[0-9a-f]{12}$/ && ($v->{agent_id}//"") eq $file;
        my $id = $plan->{names}{$file} // fresh_id();
        $plan->{names}{$file} = $id;
        push @{$plan->{records}}, {old=>$file, id=>$id, text=>$text};
      }
      # Also capture unnamed panes options, which may reference named agents.
      for my $p (keys %panes) { $plan->{panes}{$p} //= $panes{$p}; }
      atomic($journal, encode_json($plan));
    }
    my $names = $plan->{names};
    for my $r (@{$plan->{records}}) {
      my $v = fields($r->{text}); my %updates = (agent_id=>$r->{id}, name=>$r->{old});
      if (length($v->{parent}//"")) {
        $updates{parent_name} = $v->{parent};
        $updates{parent} = $names->{$v->{parent}} // "";
      }
      atomic("$dir/$r->{id}", replace_fields($r->{text}, \%updates));
      # Do not delete before replacement is complete, including same-name
      # id-shaped legacy records (fresh IDs never reuse any source filename).
      unlink("$dir/$r->{old}") or die "unlink $r->{old}: $!" if -f "$dir/$r->{old}" && $r->{old} ne $r->{id};
    }
    for my $p (sort keys %{$plan->{panes}}) {
      next unless exists $panes{$p};
      my $v = $plan->{panes}{$p};
      tmux_set($p, "\@agent_id", $v->{id}) if length $v->{name};
      for my $opt (qw(closed)) {
        my %seen; my @ids;
        for my $name (split /\s+/, $v->{$opt}) {
          my $id = $names->{$name} // ($name =~ /^a[0-9a-f]{12}$/ && $used{$name} ? $name : "");
          push @ids, $id if length($id) && !$seen{$id}++;
        }
        tmux_set($p, "\@$opt", join(" ", @ids));
      }
    }
    # Flat legacy metadata has no reliable server owner. Never inspect it.
    # Only metadata queued or undelivered on this server may be migrated.
    my @meta;
    my $q = "$root/$sock";
    if (-d $q) {
      opendir(my $qh, $q) or die "$q: $!";
      @meta = map { "$q/$_" } grep { /\.meta$/ && -f "$q/$_" } readdir($qh);
      closedir($qh);
    }
    for my $f (@meta) {
      my $text = read_file($f); my $v = fields($text); my %updates;
      for my $side (qw(from to)) {
        next if length($v->{"${side}_id"}//"");
        my $id = $names->{$v->{"${side}_name"}//""};
        $updates{"${side}_id"} = $id if defined $id;
      }
      atomic($f, replace_fields($text, \%updates)) if keys %updates;
    }
    atomic("$dir/.ids-v1", "1\n");
    unlink($journal) or die "unlink journal: $!";
  ' "$dir" "$root" "${sock:-default}"
}

# record_get AGENT_ID KEY: print the value, empty if unset.
record_get() {
  valid_agent_id "$1" || return 1
  local f
  f="$(sessions_dir)/$1"
  [ -f "$f" ] || return 0
  awk -F= -v k="$2" '$1 == k { sub(/^[^=]*=/, ""); v = $0 } END { printf "%s", v }' "$f"
}

# record_set AGENT_ID KEY VALUE: set one key (empty VALUE removes it).
record_set() {
  valid_agent_id "$1" || return 1
  local d
  d="$(sessions_dir)"
  mkdir -p "$d"
  perl -MFcntl=:flock -e '
    my ($dir, $id, $key, $value) = @ARGV;
    open(my $lock, ">>", "$dir/.record-$id.lock") or die "$!";
    $SIG{ALRM} = sub { die "lock timeout after 5 seconds: $dir/.record-$id.lock\n" };
    alarm 5;
    flock($lock, LOCK_EX) or die "$!";
    alarm 0;
    my %v;
    if (open(my $in, "<", "$dir/$id")) {
      while (<$in>) { chomp; my ($k, $v) = split /=/, $_, 2; $v{$k} = $v if defined $v }
    }
    $v{agent_id} = $id;
    if (length $value) { $v{$key} = $value } else { delete $v{$key} }
    my $tmp = "$dir/.rec-$$";
    open(my $out, ">", $tmp) or die "$!";
    print $out "$_=$v{$_}\n" for sort keys %v;
    close($out) or die "$!";
    rename($tmp, "$dir/$id") or die "$!";
  ' "$d" "$1" "$2" "$3"
}

# Accounting is event driven, never part of the list build. A legacy pane
# starts at its first event: missing timestamps never imply historical work.
# @turn_start is the active interval only. @turn_work accumulates its logical
# turn across pauses; @turn_active survives permission, message and needs-you
# waits. Only done, idle or close completes that turn and updates last_turn.
agent_set_state() { _agent_work "$1" state "$2" "${3:-}"; }
agent_save_work() { _agent_work "$1" save "" "${2:-}"; }
agent_restore_work() { _agent_work "$1" restore "$2" "${3:-}"; }
# VALUE is an epoch marker, or empty to clear. Both overlays share the lock.
agent_set_wait() { _agent_work "$1" "$2" "$3" "${4:-}"; }
# Internal guarded transitions keep done/idle precedence inside the same lock.
agent_report_state() { _agent_work "$1" report "" "${2:-}"; }
agent_turn_state() { _agent_work "$1" "$2" "${3:-}" "${4:-}"; }
agent_start_work() { _agent_work "$1" spawn "$2" "${3:-}"; }

_agent_work() {
  if _rust_selected work; then agents_module work "$@"; return; fi
  [ "$(tmux show-option -pqv -t "$1" @shell)" != 1 ] || return 0
  local d changed
  d="$(sessions_dir)"
  mkdir -p "$d"
  changed="$(perl -MFcntl=:flock -e '
    use strict; use warnings;
    my ($dir, $pane, $op, $value, $now, $identity, $kind) = @ARGV;
    die "invalid pane" unless $pane =~ /^%[0-9]+$/;
    die "invalid clock" if length($now) && $now !~ /^[0-9]+$/;
    open(my $lock, ">>", "$dir/.work-$pane.lock") or die "$!";
    $SIG{ALRM} = sub { die "lock timeout after 5 seconds: $dir/.work-$pane.lock\n" };
    alarm 5;
    flock($lock, LOCK_EX) or die "$!";
    alarm 0;
    $now = time unless length $now;
    my @keys = qw(state state_since worked last_turn turns turn_start turn_work turn_active started perm_since msg_waiting_since work_closed work_restored agent_id agent attention_since codex_startup_wait activity);
    my $format = "#{pane_id}\t" . join("\t", map { "\#{\@$_}" } @keys);
    open(my $in, "-|", "tmux", "display-message", "-p", "-t", $pane, $format) or die "$!";
    my $row = do { local $/; <$in> } // ""; close($in); chomp $row;
    my ($found, @vals) = split /\t/, $row, scalar(@keys)+1;
    exit 0 unless $found eq $pane;
    my %v; @v{@keys} = @vals;
    exit 0 if length($identity) && ($v{agent_id} // "") ne $identity;
    my %before = %v;
    sub number { defined($_[0]) && $_[0] =~ /^[0-9]+$/ }
    sub effective {
      return "closed" if $v{work_closed};
      return "permission" if $v{perm_since};
      return "message" if $v{msg_waiting_since};
      return $v{state} || "working";
    }
    my $old = effective();
    $op = "checkpoint" if $op eq "spawn" && number($v{started});
    # Never infer an interval from a legacy working state without turn_start.
    if ($op eq "restore") {
      die "invalid agent id" unless $value =~ /^a[0-9a-f]{12}$/;
      exit 0 if ($v{work_restored} // "") eq $value;
      $v{work_restored} = $value;
      if (open(my $rec, "<", "$dir/$value")) {
        my %r;
        while (<$rec>) { chomp; my ($k, $val) = split /=/, $_, 2; $r{$k} = $val if defined $val }
        for (qw(started worked last_turn turns)) { $v{$_} = number($r{$_}) ? $r{$_} : "" }
      }
      $v{state} = "done"; $v{state_since} = $now;
      $v{turn_start} = $v{turn_work} = $v{turn_active} = "";
      $v{work_closed} = $v{perm_since} = $v{msg_waiting_since} = "";
    } else {
      if ($op eq "state") { $v{state} = $value }
      elsif ($op eq "spawn") {
        $v{started} = $now; $v{worked} = $v{turns} = 0;
        $v{state} = $value;
      }
      elsif ($op eq "report") {
        $v{state} = "working";
        $v{perm_since} = "";
      }
      elsif ($op eq "start") {
        $v{state} = "working" if $v{state} =~ /^(needs_you|idle|done)$/;
        $v{perm_since} = "";
      }
      elsif ($op eq "end" || $op eq "end-attention") {
        $v{state} = $value if length($value);
        $v{perm_since} = "" if $op eq "end";
      }
      elsif ($op eq "startup-perm") {
        my $reason = $kind eq "claude" ? "trust this folder?" : "waiting for folder trust confirmation";
        if (length($value)) {
          unless ($v{perm_since}) {
            $v{perm_since} = $v{codex_startup_wait} = $now;
            $v{activity} = $reason unless length($v{activity} // "");
          }
        } else {
          $v{perm_since} = "" if $v{codex_startup_wait} &&
            ($v{perm_since} // "") eq $v{codex_startup_wait};
          $v{codex_startup_wait} = "";
          $v{activity} = "" if ($v{activity} // "") eq $reason;
        }
      }
      elsif ($op eq "perm" || $op eq "message") {
        my $key = $op eq "perm" ? "perm_since" : "msg_waiting_since";
        die "invalid wait timestamp" if length($value) && !number($value);
        # An explicit permission hook takes ownership from startup detection.
        $v{codex_startup_wait} = "" if $op eq "perm";
        # Permission on repeats must not reset its attention timestamp.
        $v{$key} = $op eq "perm" && length($value) && $v{$key} ? $v{$key} : $value;
      }
      elsif ($op eq "save") { $v{work_closed} = 1 }
      elsif ($op eq "checkpoint") { }
      else { die "unknown accounting operation" }
      if ($v{state} eq "needs_you") {
        $v{attention_since} = $now unless $v{attention_since};
      } else { $v{attention_since} = "" }
      my $new = effective();
      if (number($v{turn_start}) && $new ne "working") {
        my $elapsed = $now - $v{turn_start}; $elapsed = 0 if $elapsed < 0;
        $v{worked} = (number($v{worked}) ? $v{worked} : 0) + $elapsed;
        $v{turn_work} = (number($v{turn_work}) ? $v{turn_work} : 0) + $elapsed;
        $v{turn_active} = 1;
        $v{turn_start} = "";
      }
      # A terminal semantic state completes the turn even under an overlay.
      if ($v{turn_active} && ($op =~ /^end(?:-attention)?$/ || $v{work_closed} || $v{state} =~ /^(done|idle)$/)) {
        $v{last_turn} = number($v{turn_work}) ? $v{turn_work} : 0;
        $v{turns} = (number($v{turns}) ? $v{turns} : 0) + 1;
        $v{turn_work} = $v{turn_active} = "";
      }
      if ($new eq "working" && !number($v{turn_start})) {
        unless ($v{turn_active}) {
          $v{turn_active} = 1; $v{turn_work} = 0;
        }
        $v{worked} = 0 unless number($v{worked});
        $v{turns} = 0 unless number($v{turns});
        $v{turn_start} = $now;
      }
      $v{state_since} = $now if $old ne $new || !number($v{state_since});
    }
    my @cmd;
    for my $key (@keys) {
      next if ($v{$key} // "") eq ($before{$key} // "");
      push @cmd, ";" if @cmd;
      push @cmd, "set-option", (length($v{$key} // "") ? "-p" : "-pu"), "-t", $pane, "\@$key";
      push @cmd, $v{$key} if length($v{$key} // "");
    }
    system("tmux", @cmd) == 0 or die "accounting update failed" if @cmd;
    print "changed" if @cmd;
    # Persist timing transitions in this same process. Repeated reports do not
    # rewrite unchanged counters; initial/restore checkpoints also bind pane ID.
    my $persist = $op =~ /^(save|spawn|checkpoint|restore)$/;
    for (qw(state_since worked last_turn turns turn_start)) {
      $persist = 1 if ($v{$_} // "") ne ($before{$_} // "");
    }
    if ($persist) {
      my $id = $v{agent_id} || ($op eq "restore" ? $value : "");
      exit 0 unless defined($id) && $id =~ /^a[0-9a-f]{12}$/;
      open(my $rl, ">>", "$dir/.record-$id.lock") or die "$!";
      $SIG{ALRM} = sub { die "lock timeout after 5 seconds: $dir/.record-$id.lock\n" };
      alarm 5;
      flock($rl, LOCK_EX) or die "$!";
      alarm 0;
      my %r;
      if (open(my $rec, "<", "$dir/$id")) {
        while (<$rec>) { chomp; my ($k, $val) = split /=/, $_, 2; $r{$k} = $val if defined $val }
        close $rec;
      }
      $r{agent_id} = $id;
      $r{name} = $v{agent} if length($v{agent} // "");
      # Records split only at the first =; flatten line breaks to prevent keys
      # in activity text from becoming record entries. Preserve literal equals.
      my $activity = $v{activity} // ""; $activity =~ s/[\r\n\t]/ /g;
      if (length $activity) { $r{activity} = $activity } else { delete $r{activity} }
      for (qw(state_since worked last_turn turns turn_start started)) {
        if (number($v{$_})) { $r{$_} = $v{$_} } else { delete $r{$_} }
      }
      $r{pane} = $pane;
      if ($op eq "save") { $r{closed} = $now unless $r{closed} }
      else { delete $r{closed} }
      my $tmp = "$dir/.rec-$$";
      open(my $out, ">", $tmp) or die "$!";
      print $out "$_=$r{$_}\n" for sort keys %r;
      close($out) or die "$!"; rename($tmp, "$dir/$id") or die "$!";
    }
  ' "$d" "$1" "$2" "$3" "$4" "${5:-}" "${6:-}")" || return 1
  # Spawn/restore owners publish once after all launch options are ready.
  case "$2" in spawn|restore) return 0 ;; save) changed=1 ;; esac
  [ -z "$changed" ] || registry sync
}

# Takeover and exit share state cleanup; only takeover retains connections.
clear_agent() {
  local pane="$1" keep_connections="${2:-0}" other key name
  name="$(pane_name "$pane")"
  record_closed "$pane"
  note_closed "$pane"
  for other in $(tmux list-panes -a -F '#{pane_id}'); do
    [ "$keep_connections" = 1 ] || remove_word "$other" @peers "$pane"
    if [ "$(tmux show-options -pqv -t "$other" @parent)" = "$pane" ]; then
      [ -z "$name" ] || tmux set-option -p -t "$other" @orphan_of "$name"
      tmux set-option -pu -t "$other" @parent
    fi
  done
  for key in agent agent_id codex_wrapper_id tracked launch_hooks parent orphan_of member role mission peers peer_names closed state state_since worked last_turn turns turn_start turn_work turn_active started perm_since codex_startup_wait msg_waiting_since work_closed work_restored activity attention_since explicit_needs_you asking codex_thread resume_shell notes_idle_since notes_digest_at notes_digest_sent_at turn_began last_delivered last_requester; do
    case "$key" in agent|peers|peer_names) [ "$keep_connections" != 1 ] || continue ;; esac
    tmux set-option -pu -t "$pane" "@$key" 2>/dev/null || true
  done
  registry sync
  refresh_labels
}

# Only a live interactive shell with no agent identity can be reused for an
# in-place resume. Marked shell panes may have a display name in @agent.
verify_resume_shell() {
  local pane="$1" shell marker current expected agent agent_id tracked state
  pane_alive "$pane" || die "pane '$pane' is not live"
  agent_id="$(pane_agent_id "$pane")"
  tracked="$(tmux show-options -pqv -t "$pane" @tracked)"
  state="$(tmux show-options -pqv -t "$pane" @state)"
  marker="$(tmux show-options -pqv -t "$pane" @resume_shell)"
  shell_name="$(tmux show-options -pqv -t "$pane" @shell)"
  agent="$(pane_name "$pane")"
  [ -z "$agent_id" ] && [ "$tracked" != 1 ] && [ -z "$state" ] \
    || die "pane '$pane' still has agent state; --here requires a plain shell"
  if [ "$shell_name" != 1 ] && [ "$marker" != 1 ] && [ -n "$agent" ]; then
    die "pane '$pane' is not a plain shell; --here requires an interactive shell"
  fi
  shell="$(tmux display-message -p -t "$pane" '#{default-shell}')"
  expected="${shell##*/}"; expected="${expected#-}"
  current="$(pane_command "$pane")"; current="${current##*/}"; current="${current#-}"
  if [ -z "$expected" ] || [ "$current" != "$expected" ]; then
    case "$expected:$current" in
      sh:bash|bash:sh|sh:dash|dash:sh|bash:dash|dash:bash) ;;
      *) die "pane '$pane' is running '$current', not its interactive shell; --here requires a plain shell" ;;
    esac
  fi
}

print_top_level_resume_hint() {
  local kind="$1" name="$2" sid="${3:-}" role="${4:-}" role_arg=""
  full_agent_kind "$kind" || return 0
  # Names and conversation IDs are opaque data, but the launcher and agent
  # CLIs accept these values as single shell tokens. Avoid emitting a command
  # if a corrupted record could inject shell syntax.
  valid_name "$name" || return 0
  case "$sid" in *[!A-Za-z0-9._:-]*) sid="" ;; esac
  case "$role" in
    main|designer|interface|worker|reviewer|runner|researcher) role_arg=" --role $role" ;;
  esac
  if [ "$kind" = claude ]; then
    printf 'Resume this session with: tmux-agents start %s --name %s --exact%s -- --resume' \
      "$kind" "$name" "$role_arg"
  else
    printf 'Resume this session with: tmux-agents start %s --name %s --exact%s -- resume' \
      "$kind" "$name" "$role_arg"
  fi
  [ -z "$sid" ] || printf ' %s' "$sid"
  printf '\n'
}

print_sub_agent_resume_hint() {
  local id="$1"
  [ -n "$id" ] || return 0
  valid_agent_id "$id" || return 0
  printf 'Resume this sub agent with: tmux-spawn --resume-id %s --here\n' "$id"
}

# Mark the sub agent in pane $1 closed, if it has a record.
record_closed() {
  local name
  name="$(pane_agent_id "$1")"
  [ -n "$name" ] && [ -f "$(sessions_dir)/$name" ] || return 0
  agent_save_work "$1"
}

# Follow exact pane IDs to a live owner. A missing higher ancestor does not
# revoke ownership already established, but reachable cycles still reject it.
# Dismiss alone supplies $3 to accept a detached root's original owner name.
pane_is_descendant() {
  local child="$1" ancestor="$2" orphan_owner="${3:-}" cursor="$1" parent seen=" " found=1
  [ "$child" != "$ancestor" ] || return 1
  pane_alive "$ancestor" && pane_alive "$child" || return 1
  while [ -n "$cursor" ]; do
    case "$cursor" in %*) ;; *) return 1 ;; esac
    case "${cursor#%}" in ''|*[!0-9]*) return 1 ;; esac
    case "$seen" in *" $cursor "*) return 1 ;; esac
    pane_alive "$cursor" || return "$found"
    seen="$seen$cursor "
    [ "$cursor" != "$ancestor" ] || found=0
    parent="$(tmux show-options -pqv -t "$cursor" @parent)" || return 1
    if [ -z "$parent" ] && [ -n "$orphan_owner" ] &&
      [ "$(tmux show-options -pqv -t "$cursor" @orphan_of)" = "$orphan_owner" ]; then
      # A same-named instance nested below this root cannot close its ancestor.
      pane_is_descendant "$ancestor" "$child" && return 1
      found=0
    fi
    cursor="$parent"
  done
  return "$found"
}

# Snapshot the live ownership graph and print the root's subtree deepest
# first. Missing parents and cycles outside that subtree cannot loop.
pane_subtree() {
  pane_alive "$1" || return 1
  tmux list-panes -a -F '#{pane_id} #{@parent}' | awk -v root="$1" '
    { parent[$1] = $2 }
    END {
      for (pane in parent) {
        cursor = pane; depth = 0
        for (key in seen) delete seen[key]
        while (cursor in parent && !seen[cursor]++) {
          if (cursor == root) { print depth, pane; break }
          cursor = parent[cursor]; depth++
        }
      }
    }' | sort -k1,1nr -k2,2 | awk '{ print $2 }'
}

pane_finished() {
  pane_alive "$1" || return 1
  case "$(tmux display-message -p -t "$1" '#{?pane_dead,exited,#{@state}}')" in
    done|exited) return 0 ;;
    *) return 1 ;;
  esac
}

# Queue identity changes serialize against publication, retry and delivery.
# Kernel locks survive exec and are released even if a process is killed.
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

# Inherit the shell's open file description so its lock remains held after
# this helper exits. A shared lock can have multiple holders; do not report a
# stale PID as its owner.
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

# Called under the identity lock. Authorization belongs to the caller.
_rename_agent_locked() {
  local pane="$1" new="$2" old owner dir aid
  valid_name "$new" || die "invalid name '$new' (use letters, digits, . _ ~ and -)"
  pane_alive "$pane" || die "pane $pane no longer exists"
  old="$(pane_name "$pane")"
  [ "$old" != "$new" ] || { printf '%s\n' "$old"; return 0; }
  owner="$(find_pane "$new")"
  [ -z "$owner" ] || die "name '$new' is already used by pane $owner"
  # Refusals must not migrate legacy records or allocate an identity.
  _migrate_agent_ids_locked || return 1
  aid="$(_ensure_agent_id_locked "$pane")" || return 1
  dir="$(sessions_dir)"
  if [ -f "$dir/$aid" ]; then record_set "$aid" name "$new" || return 1; fi
  agent_set "$pane" @agent "$new" || return 1
  refresh_labels || return 1
  printf '%s\n' "$old"
}

# FINAL_NAME is already expanded, including for tmux-connect --as.
rename_agent() {
  local pane="$1" new="$2" old peer lib ask
  lib="${BASH_SOURCE[0]}"
  ask="$(dirname "$lib")/tmux-ask"
  # Expanded by the child shell, Perl, or generated script, not this shell.
  # shellcheck disable=SC2016
  old="$(agent_identity_lock exclusive /bin/bash -c '. "$1"; _rename_agent_locked "$2" "$3"' rename "$lib" "$pane" "$new")" || return 1
  [ "$old" != "$new" ] || return 0
  "$ask" --system-notice "$pane" "you are now $new; pass --from $new from now on" || return 1
  for peer in $(get_peers "$pane"); do
    "$ask" --system-notice "$peer" "${old:-$pane} is now $new" || return 1
  done
}

# Format a supplied name without choosing a collision suffix. --exact wins
# over the local environment, the tmux option, and the prefixed default.
format_given_name() {
  local kind="$1" dir="$2" given="$3" exact="$4" format prefix
  if [ "$exact" = 1 ]; then format=exact
  else settings_get format TMUX_AGENTS_NAME_FORMAT @tmux_agents_name_format prefixed; fi
  case "${format:-prefixed}" in
    exact)
      valid_name "$given" || die "invalid name '$given' (use letters, digits, . _ ~ and -)"
      printf '%s\n' "$given" ;;
    prefixed)
      given="$(sanitize_name "$given")" || return 1
      prefix="$(name_for "$kind" "$dir")" || return 1
      prefix="${prefix%-*}-"
      case "$given" in "$prefix"*) printf '%s\n' "$given" ;; *) printf '%s%s\n' "$prefix" "$given" ;; esac ;;
    *) die "invalid name format '$format' (use exact or prefixed)" ;;
  esac
}

settings_invalidate() {
  _TMUX_SETTINGS_LOADED=0
}

# Cache one option snapshot per shell. Decode tmux's quoted output as data,
# never eval it; NUL-delimited fields retain spaces, quotes and newlines.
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

# Assign to the caller's variable; direct calls retain the snapshot cache.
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

# Shared CLI parsing and resolution for chain-config and start chain.
# These globals are per invocation, never exported as preferences.
CHAIN_ROLES=(main designer interface worker reviewer runner researcher)
CHAIN_ENV_ROLES=(MAIN DESIGNER SECONDARY WORKER REVIEWER RUNNER RESEARCHER)

chain_role_env() {
  local key
  case "$1" in interface|secondary) key=SECONDARY ;; *) key="$(printf '%s' "$1" | tr '[:lower:]' '[:upper:]')" ;; esac
  printf -v "$2" '%s' "TMUX_AGENTS_CHAIN_$key"
}

chain_role_canon() {
  local _chain_role="$1"
  case "$_chain_role" in
    secondary) _chain_role=interface ;;
    main|designer|interface|worker|reviewer|runner|researcher) ;;
    *) die "unknown chain role '$_chain_role'" ;;
  esac
  printf -v "$2" '%s' "$_chain_role"
}

chain_options_parse() {
  local flag role var
  for role in "${CHAIN_ROLES[@]}"; do printf -v "chain_${role}_override" %s ""; done
  while [ "$#" -gt 0 ]; do
    flag="$1"
    case "$flag" in
      --main|--designer|--interface|--secondary|--worker|--reviewer|--runner|--researcher)
        chain_role_canon "${flag#--}" role
        var="chain_${role}_override"
        [ -z "${!var}" ] || die "duplicate $flag"
        [ "$#" -ge 2 ] && [ -n "$2" ] || die "$flag needs an agent"
        printf -v "$var" '%s' "$2"
        shift 2 ;;
      *) die "unknown chain argument '$flag'" ;;
    esac
  done
}

# Resolve all roles, or the supplied roles, before printing any results.
chain_roles_resolve() {
  load_codex_preferences
  local role value source env_key args_key override default args default_args
  resolve_codex_homes codex_homes
  if [ "$#" = 0 ] || { [ "$#" = 1 ] && [ -z "$1" ]; }; then set -- "${CHAIN_ROLES[@]}"; fi
  for role in "$@"; do
    chain_role_canon "$role" role
    default=claude; default_args=""
    case "$role" in
      interface) default_args='--model sonnet' ;;
      worker) default=codex ;;
      runner) default_args='--model haiku' ;;
      researcher) default_args='--model sonnet' ;;
    esac
    chain_role_env "$role" env_key
    args_key="${env_key}_ARGS"
    override="chain_${role}_override"
    if [ -n "${!override:-}" ]; then
      value="${!override}"; source=explicit
    elif [ -n "$env_key" ] && [ -n "${!env_key:-}" ]; then
      value="${!env_key}"; source="env"
    else
      option_get value "@tmux_agents_chain_$role" ""
      if [ "$role" = interface ] && [ -z "$value" ]; then
        option_get value @tmux_agents_chain_secondary ""
      fi
      source=option
      [ -n "$value" ] || { value="$default"; source=default; }
    fi
    # Keep profile labels intact for account selection.
    name_kind_for "$value" >/dev/null || die "unknown $role '$value' (source: $source)"
    case "$value" in *$'\t'*|*$'\n'*|*$'\r'*) die "invalid $role '$value' (source: $source)" ;; esac
    if [ -n "${!env_key:-}" ] && [ "${!args_key+x}" = x ] && [ -z "${!override:-}" ]; then
      args="${!args_key}"
    else
      option_get args "@tmux_agents_chain_${role}_args" ""
      if [ "$role" = interface ] && [ -z "$args" ]; then
        option_get args @tmux_agents_chain_secondary_args ""
      fi
      if [ -z "$args" ] && [ "$value" = "$default" ]; then args="$default_args"; fi
    fi
    [ "$args" != none ] || args=""
    case "$args" in *$'\t'*|*$'\n'*|*$'\r'*) die "invalid $role args" ;; esac
    printf -v "chain_$role" '%s' "$value"
    printf -v "chain_${role}_source" '%s' "$source"
    printf -v "chain_${role}_args" '%s' "$args"
  done
}

chain_roles_print() {
  local role value source args selected="${1:-}" sources="${2:-0}" show_args="${3:-0}"
  if [ -n "$selected" ]; then set -- "$selected"; else set -- "${CHAIN_ROLES[@]}"; fi
  for role in "$@"; do
    chain_role_canon "$role" role
    value="chain_$role"; source="chain_${role}_source"; args="chain_${role}_args"
    if [ -n "$selected" ] && [ "$sources" = 0 ] && [ "$show_args" = 0 ]; then
      printf '%s\n' "${!value}"
    else
      printf '%s\t%s' "$role" "${!value}"
      if [ "$show_args" = 1 ]; then printf '\t%s' "${!args:--}"; fi
      if [ "$sources" = 1 ]; then printf '\t%s' "${!source}"; fi
      printf '\n'
    fi
  done
}

# Read once, before role resolution can override individual rows. Only
# Codex commands need this isolation. Claude runs with its own role environment.
load_codex_preferences() {
  trusted_pane || return 0
  [ "${_codex_preferences_loaded:-}" != 1 ] || return 0
  _codex_preferences_loaded=1
  local aid snapshot role key value i=0 keys=() values=()
  aid="$TMUX_AGENTS_ID"
  snapshot="$(record_get "$aid" codex_preferences)"
  if [ -z "$snapshot" ]; then
    [ "$(record_get "$aid" kind)" != claude ] || return 0
    # A pinned legacy Codex must not borrow a shared daemon's role rows.
    for role in "${CHAIN_ENV_ROLES[@]}"; do
      unset "TMUX_AGENTS_CHAIN_$role" "TMUX_AGENTS_CHAIN_${role}_ARGS"
    done
    return 0
  fi
  for role in "${CHAIN_ENV_ROLES[@]}"; do
    keys+=("TMUX_AGENTS_CHAIN_$role" "TMUX_AGENTS_CHAIN_${role}_ARGS")
  done
  # Only export fixed keys. Distinguish absent arguments from explicit empty.
  while IFS= read -r -d '' value; do values+=("$value"); done < <(
    python3 -S -c '
import json, sys
prefs = json.loads(sys.argv[1])
for key in sys.argv[2:]:
    sys.stdout.write(("=" + prefs[key] if key in prefs else "") + "\0")
' "$snapshot" "${keys[@]}"
  )
  [ "${#values[@]}" = "${#keys[@]}" ] || die "invalid Codex launch preferences"
  for key in "${keys[@]}"; do
    value="${values[$i]}"
    if [ -n "$value" ]; then export "$key=${value#=}"; else unset "$key"; fi
    i=$((i + 1))
  done
}

# Resolve profile=CODEX_HOME mappings exactly as tmux-spawn does. A direct
# call preserves settings_get's option snapshot; no running tmux is required.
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

# Hooks after removal cannot read the removed panes. Close their records using
# one snapshot, retaining checkpointed work without guessing the lost interval.
agent_sweep_closed() {
  local d module_argv
  d="$(sessions_dir)"
  [ -d "$d" ] || return 0
  _agents_argv core
  perl -MFcntl=:flock -e '
    use strict; use warnings;
    my ($dir, $registry, @core) = @ARGV;
    sub read_record {
      my ($file) = @_; my %r;
      if (open(my $in, "<", $file)) {
        while (<$in>) { chomp; my ($k,$v) = split /=/, $_, 2; $r{$k}=$v if defined $v }
        close $in;
      }
      return %r;
    }
    # Read candidates before snapshotting panes. After locking, verify the
    # binding is unchanged, so a concurrent resume is never closed by an old
    # snapshot that preceded creation of its new pane.
    opendir(my $dh, $dir) or die "$!";
    my %candidate;
    for my $id (readdir $dh) {
      next unless $id =~ /^a[0-9a-f]{12}$/;
      my %r=read_record("$dir/$id");
      next if $r{closed} || ($r{pane} // "") !~ /^%[0-9]+$/;
      $candidate{$id}=$r{pane};
    }
    closedir $dh;
    exit 0 unless %candidate;
    open(my $panes, "-|", @core, "sweep", $registry) or die "$!";
    my %live; while (<$panes>) { chomp; $live{$_}=1 }
    close($panes) or exit 0; # A failed query is not evidence of disappearance.
    my $now=time;
    for my $id (sort keys %candidate) {
      next if $live{$candidate{$id}};
      open(my $lock, ">>", "$dir/.record-$id.lock") or die "$!";
      $SIG{ALRM} = sub { die "lock timeout after 5 seconds: $dir/.record-$id.lock\n" };
      alarm 5;
      flock($lock, LOCK_EX) or die "$!";
      alarm 0;
      my %r=read_record("$dir/$id");
      next if $r{closed} || ($r{pane} // "") ne $candidate{$id};
      $r{closed}=$now;
      delete $r{turn_start};
      my $tmp="$dir/.rec-$$";
      open(my $out, ">", $tmp) or die "$!";
      print $out "$_=$r{$_}\n" for sort keys %r;
      close($out) or die "$!";
      rename($tmp,"$dir/$id") or die "$!";
    }
  ' "$d" "${d%/sessions}/registry" "${module_argv[@]}"
}

codex_home_for() {
  local e
  for e in ${codex_homes:-}; do
    [ "${e%%=*}" != "$1" ] || { printf '%s\n' "${e#*=}"; return 0; }
  done
  return 1
}

codex_profile_for_home() {
  local e
  for e in ${codex_homes:-}; do
    [ "${e#*=}" != "$1" ] || { printf '%s\n' "${e%%=*}"; return 0; }
  done
  return 1
}


# Environment changed by launchers or build_agent_command. Keep the registry
# beside the builder so returned shells restore values (including empty ones),
# absence, and the exact PATH instead of maintaining a separate unset list.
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

# Launch provenance, not process inspection or proof that every hook succeeded.
# Callers supply their snapshot fields; only status and explicit needs-you warn.
warn_launch_hooks() {
  [ "$1" = 1 ] && [ "$2" != 1 ] || return 0
  case "${4:-}" in
    main|designer|interface|worker|reviewer|runner|researcher)
      printf 'WARNING: launch hooks not verified; needs-you may stay set after an answer. Relaunch with: tmux-agents start %s --name %q -- <resume arguments>\n' "$4" "$3" ;;
    *) printf 'WARNING: launch hooks not verified; needs-you may stay set after an answer. Relaunch with: tmux-agents start <agent> --name %q --exact -- <resume arguments>\n' "$3" ;;
  esac
}

# Explicit role metadata is authoritative; names do not establish a chain role.
warn_missing_role() {
  [ "$1" = 1 ] && [ -z "$2" ] || return 0
  printf 'WARNING: no role assigned; set it with: tmux-agents role ROLE --from %q\n' "$3"
}

# Folder trust precedes hooks. Observe outside the list build and leave the
# choice to the user on both new and resumed launches.
launch_startup_observer() {
  local kind="$1" pane="$2"
  full_agent_kind "$kind" || return 0
  nohup /bin/bash "${here:?caller must set bin directory}/tmux-agents-startup.sh" "$pane" "$(pane_agent_id "$pane")" "$$" "$kind" \
    </dev/null >/dev/null 2>&1 &
}

claude_trust_dialog() {
  [[ "$1" = *'Accessing workspace:'* && "$1" = *'Yes, I trust this folder'* ]]
}

# A partial mcp_servers override would create an invalid server for users
# without the guide's table. Pin the whole binding only for that stdio server.
codex_mcp_pins() {
  local config="${CODEX_HOME:-$HOME/.codex}/config.toml"
  [ -f "$config" ] && grep -Eq '^[[:space:]]*\[mcp_servers\.tmux-agents\][[:space:]]*(#.*)?$' "$config" || return 0
  python3 -S -c '
import json, sys
for key, raw in zip(("TMUX", "TMUX_PANE", "TMUX_AGENTS_ID"), sys.argv[1:]):
    value = json.dumps(raw, ensure_ascii=False).replace(chr(127), r"\u007f")
    print("-c")
    print(f"mcp_servers.tmux-agents.env.{key}={value}")
' "$TMUX" "$TMUX_PANE" "$1"
}

# build_agent_command KIND spawn|start [SESSION_ID] [new|resume].
# Publishes agent_command and the child PATH/CODEX_HOME environment.
build_agent_command() {
  local agent="$1" launch_mode="$2" sid="${3:-}" mode="${4:-new}"
  local report claude_hooks home notify_id sub_auto=off
  local codex_env=() codex_notify=()
  # printf assignment avoids ShellCheck treating a sourced function as an
  # immediately executed PATH assignment in its callers.
  printf -v PATH '%s:%s' "${here:?caller must set bin directory}" "$PATH"
  export PATH
  # Test hook: put stand-in agent binaries first.
  [ -z "${TMUX_SPAWN_BIN:-}" ] || printf -v PATH '%s:%s' "$TMUX_SPAWN_BIN" "$PATH"
  if ! full_agent_kind "$agent"; then
    [ "$mode" != resume ] || die "cannot resume '$agent': no conversation adapter"
    agent_command=("$(agent_executable "$agent")") || die "unknown agent '$agent': not an executable on PATH"
    export TMUX_AGENTS_KIND="$agent"
    unset TMUX_AGENTS_ID TMUX_AGENTS_PINNED CLAUDECODE
    return 0
  fi
  # Codex runs commands in a shared app-server daemon that keeps the env of
  # whichever pane started it; pin this pane's identity for its commands.
  # Snapshot explicit overrides without promoting option/default values.
  local role key
  local preferences=()
  for role in "${CHAIN_ENV_ROLES[@]}"; do
    key="TMUX_AGENTS_CHAIN_$role"
    export "$key=${!key:-}"
    preferences+=("$key" "${!key}")
    key="${key}_ARGS"
    # Preserve absence: a role-only override still resolves option/default args.
    if [ "${!key+x}" = x ]; then
      export "${key?}"
      preferences+=("$key" "${!key}")
    fi
  done
  export TMUX_AGENTS_CODEX_HOMES="${codex_homes:-}"
  # Only sub agents consume the auto-mode preference; top-level starts keep
  # agent defaults. Read here so tmux options also resolve inside the child.
  if [ "$launch_mode" = spawn ]; then
    settings_get sub_auto TMUX_AGENTS_SUB_AUTO @tmux_agents_sub_auto on
  fi
  # A new process must not inherit a parent Claude session marker.
  unset CLAUDECODE TMUX_AGENTS_PINNED TMUX_AGENTS_ID
  # A new Claude gets the session id we recorded; --resume reopens one.
  case "$agent" in
    claude)
      # A resumed record may previously have launched Codex.
      local claude_launch_record_id
      if [ -n "${TMUX_PANE:-}" ]; then
        claude_launch_record_id="$(pane_agent_id "$TMUX_PANE")"
        if valid_agent_id "$claude_launch_record_id"; then
          export TMUX_AGENTS_ID="$claude_launch_record_id"
          record_set "$claude_launch_record_id" codex_preferences ""
        fi
      fi
      # Permission hooks feed the chip: an agent waiting for approval can't
      # report anything itself. Claude runs hooks in its own process, so its
      # commands can carry the pane id. Any tool event proves a permission
      # dialog closed (a denial fires no PostToolUse); StopFailure replaces Stop
      # when an API error ends the turn. An MCP elicitation dialog asks the user
      # like AskUserQuestion; ElicitationResult or its completion notice clears
      # it. Each notification has one type, so its matcher groups never race.
      report="'$here/tmux-agent-report' --pane '${TMUX_PANE:-}'"
      claude_hooks="$(printf '{"hooks":{"Notification":[{"matcher":"permission_prompt","hooks":[{"type":"command","command":"%s --perm on"}]},{"matcher":"elicitation_dialog|elicitation_url_dialog","hooks":[{"type":"command","command":"%s --asking"}]},{"matcher":"elicitation_complete|elicitation_response","hooks":[{"type":"command","command":"%s --tool-end"}]}],"ElicitationResult":[{"hooks":[{"type":"command","command":"%s --tool-end"}]}],"PreToolUse":[{"hooks":[{"type":"command","command":"%s --tool-start"}]}],"PostToolUse":[{"hooks":[{"type":"command","command":"%s --tool-end"}]}],"PostToolUseFailure":[{"hooks":[{"type":"command","command":"%s --tool-end"}]}],"UserPromptSubmit":[{"hooks":[{"type":"command","command":"%s --turn-start"}]}],"Stop":[{"hooks":[{"type":"command","command":"%s --turn-end"}]}],"StopFailure":[{"hooks":[{"type":"command","command":"%s --turn-end"}]}]}}' "$report" "$report" "$report" "$report" "$report" "$report" "$report" "$report" "$report" "$report")"
      agent_command=(claude)
      [ "$sub_auto" != on ] || agent_command+=(--permission-mode auto)
      agent_command+=(--settings "$claude_hooks")
      if [ "$mode" = resume ]; then agent_command+=(--resume "$sid"); elif [ -n "$sid" ]; then agent_command+=(--session-id "$sid"); fi ;;
    # No hooks for Codex: with auto_review its escalations go to a review
    # model, never to the user, so PermissionRequest only ever misfired.
    *)
      if [ "$agent" != codex ]; then
        home="$(codex_home_for "$agent")" || die "unknown agent '$agent' (claude, codex, or a TMUX_AGENTS_CODEX_HOMES profile)"
        export CODEX_HOME="$home"
      fi
      # JSON strings are single-line TOML basic strings. Check the encoder
      # before launching: process substitution would hide a failed encoder.
      notify_id="$(pane_agent_id "${TMUX_PANE:-}")"
      local pins pin snapshot
      pins="$(python3 -S -c '
import json, sys
args = sys.argv[4:]
print(json.dumps(dict(zip(args[::2], args[1::2]))))
for key, raw in zip(("TMUX_PANE", "TMUX", "TMUX_AGENTS_CODEX_HOMES"), sys.argv[1:4]):
    value = json.dumps(raw, ensure_ascii=False).replace(chr(127), r"\u007f")
    print(f"shell_environment_policy.set.{key}={value}")
' "${TMUX_PANE:-}" "${TMUX:-}" "$TMUX_AGENTS_CODEX_HOMES" \
        "${preferences[@]}")" || die "cannot encode Codex environment"
      snapshot="${pins%%$'\n'*}"
      valid_agent_id "$notify_id" || die "cannot verify Codex launch identity"
      record_set "$notify_id" codex_preferences "$snapshot" || die "cannot save Codex launch preferences"
      codex_env=(-c "shell_environment_policy.set.TMUX_AGENTS_ID=\"$notify_id\"")
      while IFS= read -r pin; do
        codex_env+=(-c "$pin")
      done <<< "${pins#*$'\n'}"
      pins="$(codex_mcp_pins "$notify_id")" || die "cannot encode Codex MCP environment"
      if [ -n "$pins" ]; then
        while IFS= read -r pin; do codex_env+=("$pin"); done <<< "$pins"
      fi
      # Codex says when a turn ends through notify (not a hook, so no trust
      # prompt); tmux-agent-report finds the pane from the turn's messages.
      codex_notify=(-c "notify=[\"$here/tmux-agent-report\",\"--agent-id\",\"$notify_id\",\"--codex-notify\"]")
      # The TUI can start a daemon shared by unwrapped callers. Only the
      # per-session policy may mark its commands as pinned.
      unset TMUX_AGENTS_PINNED TMUX_AGENTS_DEPTH TMUX_AGENTS_KIND
      agent_command=(codex)
      [ "$mode" != resume ] || agent_command+=(resume)
      [ "$sub_auto" != on ] || agent_command+=(-c 'approvals_reviewer="auto_review"')
      agent_command+=("${codex_env[@]}" "${codex_notify[@]}")
      [ "$mode" != resume ] || agent_command+=("$sid") ;;
  esac
  [ -z "${TMUX_PANE:-}" ] || tmux set-option -p -t "$TMUX_PANE" @launch_hooks 1

}

# Command history is separate from resumable agent sessions.
shell_commands_dir() {
  local dir
  dir="$(sessions_dir)"
  printf '%s/commands\n' "${dir%/sessions}"
}

valid_command_id() {
  [ "${#1}" -eq 13 ] || return 1
  case "$1" in c*[!0-9a-f]*|[!c]*|'') return 1 ;; esac
}

clear_shell_command() {
  local id="$1" dir
  valid_command_id "$id" || die 'invalid command ID'
  dir="$(shell_commands_dir)"
  [ -d "$dir" ] || return 0
  # A kernel lock is released even if a process or pane is forcibly killed.
  perl -MFcntl=:flock -e '
    my ($dir, $id) = @ARGV;
    open my $lock, ">>", "$dir/.lock" or die $!;
    $SIG{ALRM} = sub { die "lock timeout after 5 seconds: $dir/.lock\n" };
    alarm 5;
    flock($lock, LOCK_EX) or die $!;
    alarm 0;
    my $pane = "";
    if (open my $record, "<", "$dir/$id.record") {
      while (<$record>) { $pane = $1 if /^pane=(%[0-9]+)$/; }
    }
    if ($pane ne "") {
      open my $query, "-|", "tmux", "display-message", "-p", "-t", $pane, "#{\@shell_command_id}" or die $!;
      my $live = <$query> // ""; close $query; chomp $live;
      system("tmux", "kill-pane", "-t", $pane) if $live eq $id;
    }
    require File::Glob;
    unlink "$dir/$id.record", "$dir/$id.command", File::Glob::bsd_glob("$dir/$id.record.*");
  ' "$dir" "$id"
}

clear_owned_shell_commands() {
  local owner="$1" dir record parent id
  [ -n "$owner" ] || return 0
  dir="$(shell_commands_dir)"
  for record in "$dir"/*.record; do
    [ -f "$record" ] || continue
    parent="$(sed -n 's/^parent=//p' "$record")"
    [ "$parent" = "$owner" ] || continue
    id="${record##*/}"; id="${id%.record}"
    clear_shell_command "$id"
  done
}

# --keep-children retains both live command panes and completed command rows.
disown_shell_commands() {
  local owner="$1" dir
  [ -n "$owner" ] || return 0
  dir="$(shell_commands_dir)"
  [ -d "$dir" ] || return 0
  perl -MFcntl=:flock -e '
    my ($dir, $owner) = @ARGV;
    umask 0077;
    open my $lock, ">>", "$dir/.lock" or die $!;
    $SIG{ALRM} = sub { die "lock timeout after 5 seconds: $dir/.lock\n" };
    alarm 5;
    flock($lock, LOCK_EX) or die $!;
    alarm 0;
    opendir my $entries, $dir or die $!;
    while (my $name = readdir $entries) {
      next unless $name =~ /^c[0-9a-f]{12}\.record$/;
      open my $in, "<", "$dir/$name" or next;
      my $text = do { local $/; <$in> }; close $in;
      next unless $text =~ /^parent=\Q$owner\E$/m;
      $text =~ s/^parent=.*$/parent=/m;
      $text =~ s/^parent_name=.*$/parent_name=/m;
      open my $out, ">", "$dir/$name.$$" or die $!;
      print $out $text; close $out or die $!;
      rename "$dir/$name.$$", "$dir/$name" or die $!;
    }
  ' "$dir" "$owner"
}

# Turn-state helpers share the same accounting and identity primitives.
# Older installations have only the lib.sh symlink until install.sh is rerun.
# Keep the normal path subprocess-free for the list budget.
_turn_module="${BASH_SOURCE[0]%/*}/turn-state.sh"
if [ ! -f "$_turn_module" ] && [ -L "${BASH_SOURCE[0]}" ]; then
  _turn_lib="$(readlink "${BASH_SOURCE[0]}")"
  case "$_turn_lib" in /*) ;; *) _turn_lib="${BASH_SOURCE[0]%/*}/$_turn_lib" ;; esac
  _turn_module="${_turn_lib%/*}/turn-state.sh"
  unset _turn_lib
fi
# shellcheck source=bin/turn-state.sh
. "$_turn_module"
unset _turn_module

# Kernel advisory locks cannot be stranded by SIGKILL. The owner PID is
# recorded for diagnosis; the inherited descriptor, not PID reuse or an
# unlink/check race, proves ownership. Never unlink these lock files.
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

# Shared with tmux-ask: pane IDs are only unique within one server.
message_queue_dir() {
  local message_socket="${TMUX:-default}"
  message_socket="${message_socket%%,*}"
  printf '%s\n' "/tmp/tmux-agents-$EUID/queue/${message_socket##*/}"
}

# Check the cursor's input line, not old prompts in scrollback. A resumed
# transcript may contain arbitrary prompt-looking output. Never submit into
# a startup/trust dialog, a replacement pane, or tmux copy mode.
chain_prompt_input() {
  local pane="$1" identity="$2" glyph="$3" expected="${4:-}" position row column screen
  [ -n "$identity" ] && [ "$(pane_agent_id "$pane")" = "$identity" ] || return 1
  position="$(tmux display -p -t "$pane" '#{pane_in_mode}:#{cursor_y}:#{cursor_x}')" || return 1
  case "$position" in 0:*:*) ;; *) return 1 ;; esac
  position="${position#*:}"
  row="${position%%:*}"; column="${position#*:}"
  screen="$(tmux capture-pane -p -e -t "$pane")" || return 1
  printf '%s\n' "$screen" | perl -MEncode=decode,FB_CROAK -e '
    use strict;
    use warnings;
    my ($row, $column, $glyph, $expected) = @ARGV;
    exit 1 unless $row =~ /\A[0-9]+\z/ && $column =~ /\A[0-9]+\z/;
    $glyph = decode("UTF-8", $glyph, FB_CROAK);
    $expected = decode("UTF-8", $expected, FB_CROAK);
    my $dim = 0;
    my (@chars, @dim);
    while (my $line = <STDIN>) {
      $line = decode("UTF-8", $line, FB_CROAK);
      chomp $line;
      while (length $line) {
        if ($line =~ s/\A\e\[([0-9;:]*)m//) {
          my @params = split /;/, $1, -1;
          @params = (0) unless @params;
          while (@params) {
            my $param = shift @params;
            # Colon color subparameters are one attribute, never dim/reset.
            my ($code) = split /:/, $param, -1;
            $code = 0 if !defined($code) || $code eq "";
            if ($code == 38 || $code == 48 || $code == 58) {
              if ($param !~ /:/) {
                my $mode = shift @params;
                exit 1 unless defined $mode;
                my $count = $mode eq "5" ? 1 : $mode eq "2" ? 3 : -1;
                exit 1 if $count < 0 || @params < $count;
                splice @params, 0, $count;
              }
            } elsif ($code == 0 || $code == 22) { $dim = 0; }
            elsif ($code == 2) { $dim = 1; }
          }
        } else {
          my $char = substr($line, 0, 1, "");
          exit 1 if $char =~ /[\x00-\x1f\x7f]/;
          if ($. == $row + 1) { push @chars, $char; push @dim, $dim; }
        }
      }
      last if $. == $row + 1;
    }
    my $text = join "", @chars;
    # Match U+00A0 explicitly: locale must not change prompt recognition.
    exit 1 unless $text =~ /\A([ \x{a0}]*)\Q$glyph\E/;
    my $start = length($1) + 2;
    my $separator = $chars[$start - 1];
    exit 1 if defined($separator) && $separator ne " " && $separator ne "\x{a0}";
    # capture-pane trims trailing blanks, so a bare glyph can be empty input.
    exit 1 unless $column == $start + length($expected);
    my $input = "";
    for (my $i = $start; $i < @chars; $i++) {
      if ($i < $start + length($expected)) {
        exit 1 if $dim[$i];
        $input .= $chars[$i];
      } else {
        # Cursor cells and padding may have a background but no dim attribute.
        exit 1 unless $dim[$i] || $chars[$i] eq " " || $chars[$i] eq "\x{a0}";
      }
    }
    exit($input eq $expected ? 0 : 1);
  ' "$row" "$column" "$glyph" "$expected"
}

chain_claude_prompt() {
  local screen
  chain_prompt_input "$1" "$2" ❯ || return 1
  # Never deliver /rc to the trust selector, even before the observer polls.
  screen="$(tmux capture-pane -p -t "$1")" || return 1
  ! claude_trust_dialog "$screen"
}

# Project policy travels with the checkout and is read from its worktree root.
project_base_branch() {
  local root base
  root="$(git rev-parse --show-toplevel 2>/dev/null)" || { printf 'main\n'; return; }
  base=main
  if [ -f "$root/.tmux-agents.conf" ]; then
    base="$(git config --file "$root/.tmux-agents.conf" --get chain.baseBranch)" || {
      [ "$?" = 1 ] || die 'cannot read .tmux-agents.conf'
      base=main
    }
  fi
  git check-ref-format "refs/heads/$base" >/dev/null 2>&1 || die 'invalid chain.baseBranch'
  printf '%s\n' "$base"
}

mailbox_root() {
  local sessions
  sessions="$(sessions_dir)"
  printf '%s/mailbox\n' "${sessions%/sessions}"
}

# Import each legacy body once. Hold the old delivery lock so an existing
# worker cannot paste while we copy across filesystems. Never infer identity
# from a reused label, pane number or a different server's queue.
mailbox_import() {
  local queue="$1" root="$2" restart="$3" f pane relative
  for f in "$queue"/*.msg "$queue"/*.sending "$queue"/*.undelivered; do
    [ -f "$f" ] || continue
    agents_core import "$queue" "$root" "${4:-}" | while IFS=$'\t' read -r pane relative; do
      # The old worker will exit when its /tmp body disappears.
      "$restart" "$pane" "$root/$relative" || printf 'notice retained at %s\n' "$root/$relative" >&2
    done || printf 'tmux-ask: could not finish importing %s\n' "$queue" >&2
    return 0
  done
}
