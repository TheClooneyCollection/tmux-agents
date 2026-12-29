//! Launch command building: `full_agent_kind`, `agent_executable`,
//! `pane_name_kind`, the decision half of `pane_agent_command` and
//! `process_codex_home`, `launch_env_snapshot`, `warn_launch_hooks`,
//! `warn_missing_role`, `claude_trust_dialog`, `codex_mcp_pins`,
//! `build_agent_command` and `project_base_branch`.
//!
//! Everything here is pure: tmux, records, processes, files and git come in
//! through closures or host traits. Command lines are argument vectors; the
//! caller quotes them once at the tmux boundary.

use crate::codex_homes;
use crate::ids::valid_agent_id;
use crate::names;
use crate::roles::ENV_ROLES;
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

/// An environment change: `Some` exports the value, `None` unsets.
pub type EnvChange = (String, Option<OsString>);

/// `full_agent_kind`: `claude`, `codex` or a configured Codex profile.
/// Full adapters keep priority over same-named executables.
pub fn full_agent_kind(kind: &OsStr, homes: &OsStr) -> bool {
    kind == "claude" || kind == "codex" || codex_homes::home_for(homes, kind).is_some()
}

/// The `agent_executable` name check: a command basename, never shell
/// syntax or a path.
fn executable_name(name: &[u8]) -> bool {
    !name.is_empty()
        && name[0] != b'-'
        && name
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(b))
}

/// `agent_executable`: the first `type -P` match on
/// `${TMUX_SPAWN_BIN:+$TMUX_SPAWN_BIN:}$PATH` that is an executable regular
/// file. `is_executable_file` is `[ -f "$x" ] && [ -x "$x" ]`. An empty
/// `PATH` element is the current directory, printed as `./name`.
pub fn agent_executable(
    name: &OsStr,
    spawn_bin: Option<&OsStr>,
    path: &OsStr,
    is_executable_file: impl Fn(&Path) -> bool,
) -> Option<OsString> {
    if !executable_name(name.as_bytes()) {
        return None;
    }
    let mut search = Vec::new();
    if let Some(bin) = spawn_bin.filter(|b| !b.is_empty()) {
        search.extend_from_slice(bin.as_bytes());
        search.push(b':');
    }
    search.extend_from_slice(path.as_bytes());
    if search.is_empty() {
        return None;
    }
    search.split(|&b| b == b':').find_map(|dir| {
        let dir: &[u8] = if dir.is_empty() { b"." } else { dir };
        let mut full = dir.to_vec();
        full.push(b'/');
        full.extend_from_slice(name.as_bytes());
        let full = OsString::from_vec(full);
        is_executable_file(Path::new(&full)).then_some(full)
    })
}

/// `pane_name_kind`: the naming prefix for a pane's recorded kind, else the
/// pane's foreground command. `record_kind` reads the record's `kind`,
/// `homes` resolves the Codex profiles (only for kinds other than `claude`
/// or `codex`), `is_executable` is the `agent_executable` lookup and
/// `pane_command` is `$(pane_command PANE)`.
pub fn pane_name_kind(
    agent_id: &str,
    record_kind: impl FnOnce(&str) -> String,
    homes: impl FnOnce() -> OsString,
    is_executable: impl FnOnce(&str) -> bool,
    pane_command: impl FnOnce() -> String,
) -> String {
    let kind = if valid_agent_id(agent_id) {
        record_kind(agent_id)
    } else {
        String::new()
    };
    let homes = match kind.as_str() {
        "" | "claude" | "codex" => OsString::new(),
        _ => homes(),
    };
    names::name_kind_for(
        &kind,
        |k| codex_homes::home_for(&homes, OsStr::new(k)).is_some(),
        is_executable,
    )
    .unwrap_or_else(pane_command)
}

/// The `tmux display-message` format `pane_agent_command` reads.
pub const PANE_SNAPSHOT_FORMAT: &str =
    "#{@agent_id}|#{pane_pid}|#{pane_dead}|#{@tracked}|#{@shell}|#{pane_current_command}";

/// [`PANE_SNAPSHOT_FORMAT`] fields, split as `IFS='|' read -r` does.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct PaneSnapshot {
    pub id: String,
    pub pid: String,
    pub dead: String,
    pub tracked: String,
    pub shell: String,
    pub raw: String,
}

impl PaneSnapshot {
    /// The display output. The last field keeps any further `|`, except
    /// that a lone trailing `|` is dropped, as `read` does.
    pub fn parse(output: &str) -> Self {
        let line = output.split('\n').next().unwrap_or("");
        let mut parts = line.splitn(6, '|');
        let mut next = || parts.next().unwrap_or("").to_string();
        let (id, pid, dead, tracked, shell) = (next(), next(), next(), next(), next());
        let mut raw = next();
        if raw.ends_with('|') && !raw[..raw.len() - 1].contains('|') {
            raw.pop();
        }
        Self {
            id,
            pid,
            dead,
            tracked,
            shell,
            raw,
        }
    }
}

/// awk's comparison of two field values: numeric when both look numeric.
fn awk_equal(a: &str, b: &str) -> bool {
    match (a.trim().parse::<i128>(), b.trim().parse::<i128>()) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

/// awk's `value+0` for a pid field.
fn awk_number(value: &str) -> i128 {
    let value = value.trim_start();
    let end = value
        .char_indices()
        .find(|&(i, c)| !(c.is_ascii_digit() || (i == 0 && (c == '-' || c == '+'))))
        .map_or(value.len(), |(i, _)| i);
    value[..end].parse().unwrap_or(0)
}

/// `sub(/^[[:space:]]*[0-9]+[[:space:]]+[0-9]+[[:space:]]+/, "")`.
fn strip_pid_columns(line: &str) -> &str {
    let space = |c: char| matches!(c, ' ' | '\t' | '\x0b' | '\x0c' | '\r');
    let digits = |s: &str| s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let mut rest = line.trim_start_matches(space);
    for _ in 0..2 {
        let n = digits(rest);
        if n == 0 {
            return line;
        }
        let after = rest[n..].trim_start_matches(space);
        if after.len() == rest.len() - n {
            return line;
        }
        rest = after;
    }
    rest
}

/// The `pane_agent_command` process match over `ps -axo pid=,ppid=,comm=`
/// output: the nearest descendant of `root` (or `root` itself) whose
/// command basename is `executable`, or one of the `|`-delimited
/// `candidates` when they are non-empty. Ties go to the lower pid.
/// Returns `command|pid`.
pub fn match_agent_process(
    processes: &str,
    root: &str,
    executable: &str,
    candidates: &str,
) -> Option<String> {
    let mut parent: HashMap<&str, &str> = HashMap::new();
    let mut command: HashMap<&str, &str> = HashMap::new();
    // `printf '%s\n' "$(ps ...)"`: one record per line, at least one.
    for line in processes.trim_end_matches('\n').split('\n') {
        let mut fields = line.split_ascii_whitespace();
        let pid = fields.next().unwrap_or("");
        let ppid = fields.next().unwrap_or("");
        let cmd = strip_pid_columns(line);
        let cmd = cmd.rfind('/').map_or(cmd, |i| &cmd[i + 1..]);
        parent.insert(pid, ppid);
        command.insert(pid, cmd);
    }
    let mut best: Option<(usize, &str)> = None;
    for (&pid, &cmd) in &command {
        if !candidates.is_empty() {
            if !candidates.contains(&format!("|{cmd}|")) {
                continue;
            }
        } else if cmd != executable {
            continue;
        }
        let mut cursor = pid;
        let mut visited: Vec<&str> = Vec::new();
        let mut depth = 0;
        while let Some(&up) = parent.get(cursor) {
            if visited.contains(&cursor) {
                break;
            }
            if awk_equal(cursor, root) {
                let better = match best {
                    None => true,
                    Some((d, p)) => depth < d || (depth == d && awk_number(pid) < awk_number(p)),
                };
                if better {
                    best = Some((depth, pid));
                }
                break;
            }
            visited.push(cursor);
            cursor = up;
            depth += 1;
        }
    }
    best.map(|(_, pid)| format!("{}|{pid}", command[pid]))
}

/// What `pane_agent_command` reads besides its pane snapshot.
pub trait ProcessHost {
    /// `record_get ID kind`.
    fn record_kind(&mut self, id: &str) -> String;
    /// `resolve_codex_homes`.
    fn codex_homes(&mut self) -> OsString;
    /// `ps -axo pid=,ppid=,comm=` output, or `None` when it fails.
    fn processes(&mut self) -> Option<String>;
    /// `process_codex_home PID`; `None` or empty when unknown.
    fn process_codex_home(&mut self, pid: &str) -> Option<OsString>;
}

/// `pane_agent_command`, after the snapshot was read. `Ok` is the printed
/// line without its newline; `Err` is the exit status (1 no match in detect
/// mode, 2 inspection failed).
pub fn pane_agent_command(
    snapshot: &PaneSnapshot,
    detect: bool,
    host: &mut impl ProcessHost,
) -> Result<String, i32> {
    let mut candidates = String::new();
    let executable;
    let mut homes = OsString::new();
    let mut kind = String::new();
    if detect {
        if snapshot.shell == "1" || snapshot.dead == "1" {
            return Err(1);
        }
        homes = host.codex_homes();
        candidates.push_str("|claude|codex|");
        for entry in homes
            .as_bytes()
            .split(|b| matches!(b, b' ' | b'\t' | b'\n'))
            .filter(|e| !e.is_empty())
        {
            let profile = entry.split(|&b| b == b'=').next().unwrap_or(entry);
            if codex_homes::home_for(&homes, OsStr::from_bytes(profile)).is_some() {
                candidates.push_str(&String::from_utf8_lossy(profile));
                candidates.push('|');
            }
        }
        executable = String::new();
    } else {
        if snapshot.tracked != "1" || snapshot.shell == "1" {
            return Ok(snapshot.raw.clone());
        }
        kind = host.record_kind(&snapshot.id);
        executable = match kind.as_str() {
            "claude" | "codex" => kind.clone(),
            "" => return Ok(snapshot.raw.clone()),
            _ => {
                homes = host.codex_homes();
                if codex_homes::home_for(&homes, OsStr::new(&kind)).is_none() {
                    return Ok(snapshot.raw.clone());
                }
                "codex".to_string()
            }
        };
    }
    if snapshot.dead != "1" {
        let processes = host.processes().ok_or(2)?;
        if let Some(found) =
            match_agent_process(&processes, &snapshot.pid, &executable, &candidates)
        {
            if !detect {
                return Ok(kind);
            }
            let (command, pid) = found.split_once('|').unwrap_or((&found, ""));
            if command == "codex" {
                let home = host.process_codex_home(pid).unwrap_or_default();
                let profile = codex_homes::profile_for_home(&homes, &home).unwrap_or_default();
                if !home.is_empty() && !profile.is_empty() {
                    return Ok(format!("{}|{pid}", profile.to_string_lossy()));
                }
            }
            return Ok(found);
        }
    }
    if detect {
        return Err(1);
    }
    Ok(format!("{kind} (exited)"))
}

/// The Linux half of `process_codex_home`, over `/proc/PID/environ`: the
/// first `CODEX_HOME=` entry, without its terminating NUL.
pub fn codex_home_from_environ(environ: &[u8]) -> Option<Vec<u8>> {
    environ
        .split_inclusive(|&b| b == 0)
        .find_map(|entry| entry.strip_prefix(b"CODEX_HOME="))
        .map(|value| value.strip_suffix(b"\0").unwrap_or(value).to_vec())
}

/// The Darwin half of `process_codex_home`, over
/// `ps -E -p PID -o command=` output: the first `CODEX_HOME=` word that
/// starts a line or follows whitespace and has a value.
pub fn codex_home_from_ps(output: &[u8]) -> Option<Vec<u8>> {
    // Perl's `\s` on bytes: ASCII whitespace including vertical tab.
    let space = |b: u8| matches!(b, b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r');
    const KEY: &[u8] = b"CODEX_HOME=";
    for line in output.split_inclusive(|&b| b == b'\n') {
        for i in 0..line.len() {
            if line[i..].starts_with(KEY) && (i == 0 || space(line[i - 1])) {
                let rest = &line[i + KEY.len()..];
                let n = rest.iter().take_while(|&&b| !space(b)).count();
                if n > 0 {
                    return Some(rest[..n].to_vec());
                }
            }
        }
    }
    None
}

/// The variables a launcher or `build_agent_command` changes, in
/// `launch_env_snapshot` order.
pub fn launch_env_names() -> Vec<String> {
    let mut names: Vec<String> = [
        "PATH",
        "CODEX_HOME",
        "CLAUDECODE",
        "TMUX_SPAWN_BIN",
        "TMUX_AGENTS_SUB_AUTO",
        "TMUX_AGENTS_KIND",
        "TMUX_AGENTS_ID",
        "TMUX_AGENTS_PINNED",
        "TMUX_AGENTS_DEPTH",
        "TMUX_AGENTS_CODEX_HOMES",
    ]
    .map(String::from)
    .to_vec();
    for role in ENV_ROLES {
        names.push(format!("TMUX_AGENTS_CHAIN_{role}"));
        names.push(format!("TMUX_AGENTS_CHAIN_{role}_ARGS"));
    }
    names
}

/// `launch_env_snapshot`. Applying the result in order is
/// `launch_env_restore`: present values (including empty ones) are
/// exported again, absent ones unset.
pub fn launch_env_snapshot(get: impl Fn(&str) -> Option<OsString>) -> Vec<EnvChange> {
    launch_env_names()
        .into_iter()
        .map(|name| {
            let value = get(&name);
            (name, value)
        })
        .collect()
}

/// Bash 3.2 `printf %q`.
pub fn shell_quote(value: &[u8]) -> Vec<u8> {
    if value.is_empty() {
        return b"''".to_vec();
    }
    let mut out = Vec::with_capacity(value.len() + 2);
    if value.iter().any(|&b| b < 0x20 || b == 0x7f) {
        out.extend_from_slice(b"$'");
        for &b in value {
            match b {
                0x07 => out.extend_from_slice(b"\\a"),
                0x08 => out.extend_from_slice(b"\\b"),
                0x1b => out.extend_from_slice(b"\\E"),
                0x0c => out.extend_from_slice(b"\\f"),
                b'\n' => out.extend_from_slice(b"\\n"),
                b'\r' => out.extend_from_slice(b"\\r"),
                b'\t' => out.extend_from_slice(b"\\t"),
                0x0b => out.extend_from_slice(b"\\v"),
                b'\\' => out.extend_from_slice(b"\\\\"),
                b'\'' => out.extend_from_slice(b"\\'"),
                b if b < 0x20 || b == 0x7f => {
                    out.extend_from_slice(format!("\\{b:03o}").as_bytes())
                }
                b => out.push(b),
            }
        }
        out.push(b'\'');
        return out;
    }
    for (i, &b) in value.iter().enumerate() {
        if b" \t\n'\"\\|&;()<>!{}*[?]^$`,".contains(&b) || (b == b'#' && i == 0) {
            out.push(b'\\');
        }
        out.push(b);
    }
    out
}

/// The roles `warn_launch_hooks` names in its relaunch hint.
const CHAIN_ROLES: [&str; 7] = [
    "main",
    "designer",
    "interface",
    "worker",
    "reviewer",
    "runner",
    "researcher",
];

/// `warn_launch_hooks TRACKED LAUNCH_HOOKS NAME ROLE`: the warning line
/// with its newline, when a tracked pane has no verified launch hooks.
pub fn warn_launch_hooks(tracked: &str, launch_hooks: &str, name: &[u8], role: &str) -> Vec<u8> {
    if tracked != "1" || launch_hooks == "1" {
        return Vec::new();
    }
    let mut out = b"WARNING: launch hooks not verified; needs-you may stay set after an answer. Relaunch with: ".to_vec();
    if CHAIN_ROLES.contains(&role) {
        out.extend_from_slice(format!("tmux-agents start {role} --name ").as_bytes());
        out.extend_from_slice(&shell_quote(name));
        out.extend_from_slice(b" -- <resume arguments>\n");
    } else {
        out.extend_from_slice(b"tmux-agents start <agent> --name ");
        out.extend_from_slice(&shell_quote(name));
        out.extend_from_slice(b" --exact -- <resume arguments>\n");
    }
    out
}

/// `warn_missing_role TRACKED ROLE NAME`.
pub fn warn_missing_role(tracked: &str, role: &str, name: &[u8]) -> Vec<u8> {
    if tracked != "1" || !role.is_empty() {
        return Vec::new();
    }
    let mut out = b"WARNING: no role assigned; set it with: tmux-agents role ROLE --from ".to_vec();
    out.extend_from_slice(&shell_quote(name));
    out.push(b'\n');
    out
}

/// `claude_trust_dialog`: Claude's folder trust selector is on screen.
pub fn claude_trust_dialog(screen: &str) -> bool {
    screen.contains("Accessing workspace:") && screen.contains("Yes, I trust this folder")
}

/// `launch_startup_observer`'s command after `nohup`, or `None` for kinds
/// without folder trust. `pid` is the launching shell's `$$`.
pub fn startup_observer_args(
    here: &OsStr,
    kind: &OsStr,
    homes: &OsStr,
    pane: &OsStr,
    agent_id: &OsStr,
    pid: u32,
) -> Option<Vec<OsString>> {
    if !full_agent_kind(kind, homes) {
        return None;
    }
    let mut script = here.to_owned();
    script.push("/tmux-agents-startup.sh");
    Some(vec![
        "/bin/bash".into(),
        script,
        pane.to_owned(),
        agent_id.to_owned(),
        pid.to_string().into(),
        kind.to_owned(),
    ])
}

/// Python's `sys.argv` decoding, UTF-8 with `surrogateescape`, as UTF-16
/// code units so that lone escapes survive.
fn surrogate_escaped(value: &[u8]) -> Vec<u16> {
    let mut units = Vec::with_capacity(value.len());
    let mut rest = value;
    loop {
        match std::str::from_utf8(rest) {
            Ok(s) => {
                units.extend(s.encode_utf16());
                return units;
            }
            Err(e) => {
                let (good, bad) = rest.split_at(e.valid_up_to());
                units.extend(std::str::from_utf8(good).unwrap_or("").encode_utf16());
                let n = e.error_len().unwrap_or(bad.len());
                units.extend(bad[..n].iter().map(|&b| 0xdc00 | u16::from(b)));
                rest = &bad[n..];
            }
        }
    }
}

/// `json.dumps(str)`, `ensure_ascii=True`.
fn json_ascii(value: &[u8], out: &mut String) {
    out.push('"');
    for unit in surrogate_escaped(value) {
        match unit {
            0x22 => out.push_str("\\\""),
            0x5c => out.push_str("\\\\"),
            0x0a => out.push_str("\\n"),
            0x0d => out.push_str("\\r"),
            0x09 => out.push_str("\\t"),
            0x08 => out.push_str("\\b"),
            0x0c => out.push_str("\\f"),
            0x20..=0x7e => out.push(char::from(unit as u8)),
            _ => out.push_str(&format!("\\u{unit:04x}")),
        }
    }
    out.push('"');
}

/// `json.dumps(str, ensure_ascii=False).replace(chr(127), r"\u007f")`,
/// printed to a strict UTF-8 stdout: invalid UTF-8 is `None`.
fn json_utf8(value: &OsStr) -> Option<String> {
    let value = value.to_str()?;
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            c if c < ' ' || c == '\x7f' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    Some(out)
}

/// `grep -Eq '^[[:space:]]*\[mcp_servers\.tmux-agents\][[:space:]]*(#.*)?$'`.
fn has_mcp_table(config: &[u8]) -> bool {
    let space = |b: &u8| matches!(b, b' ' | b'\t' | b'\x0b' | b'\x0c' | b'\r');
    config.split(|&b| b == b'\n').any(|line| {
        let start = line.iter().take_while(|b| space(b)).count();
        let Some(rest) = line[start..].strip_prefix(b"[mcp_servers.tmux-agents]") else {
            return false;
        };
        let rest = &rest[rest.iter().take_while(|b| space(b)).count()..];
        rest.is_empty() || rest[0] == b'#'
    })
}

/// `codex_mcp_pins ID`: the `-c` arguments that pin the tmux-agents MCP
/// server's environment. `config` holds `${CODEX_HOME:-$HOME/.codex}/config.toml`
/// (`None` when it is not a readable regular file). `None` for `tmux` or
/// `pane` is an unset variable, which fails under `set -u`, as does a value
/// that is not UTF-8.
pub fn codex_mcp_pins(
    config: Option<&[u8]>,
    tmux: Option<&OsStr>,
    pane: Option<&OsStr>,
    id: &OsStr,
) -> Option<Vec<OsString>> {
    if !config.is_some_and(has_mcp_table) {
        return Some(Vec::new());
    }
    let mut out = Vec::new();
    for (key, raw) in [
        ("TMUX", tmux?),
        ("TMUX_PANE", pane?),
        ("TMUX_AGENTS_ID", id),
    ] {
        out.push("-c".into());
        let value = json_utf8(raw)?;
        out.push(format!("mcp_servers.tmux-agents.env.{key}={value}").into());
    }
    Some(out)
}

/// The second argument of `build_agent_command`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchMode {
    Spawn,
    Start,
}

/// `build_agent_command KIND spawn|start [SESSION_ID] [new|resume]` and the
/// caller globals it reads.
pub struct LaunchRequest<'a> {
    pub agent: &'a OsStr,
    pub launch_mode: LaunchMode,
    pub sid: &'a OsStr,
    /// The fourth argument is `resume`; anything else launches new.
    pub resume: bool,
    /// `$here`, the bin directory.
    pub here: &'a OsStr,
    /// `$codex_homes`, already resolved.
    pub codex_homes: &'a OsStr,
}

/// What `build_agent_command` reads and writes outside its own variables.
pub trait LaunchHost {
    /// The process environment before the launch.
    fn env(&self, key: &str) -> Option<OsString>;
    /// `[ -f PATH ] && [ -x PATH ]`.
    fn is_executable_file(&self, path: &Path) -> bool;
    /// `settings_get sub_auto TMUX_AGENTS_SUB_AUTO @tmux_agents_sub_auto on`.
    fn sub_auto(&mut self) -> OsString;
    /// `$(pane_agent_id PANE)`; `None` when tmux fails.
    fn pane_agent_id(&mut self, pane: &OsStr) -> Option<OsString>;
    /// `record_set ID KEY VALUE`; `false` on failure.
    fn record_set(&mut self, id: &str, key: &str, value: &str) -> bool;
    /// The contents of a readable regular file, else `None`.
    fn read_file(&mut self, path: &Path) -> Option<Vec<u8>>;
    /// `tmux set-option -p -t PANE @launch_hooks 1`; `false` on failure.
    fn set_launch_hooks(&mut self, pane: &OsStr) -> bool;
}

/// A built launch: `agent_command` and the environment changes, in order.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Launch {
    pub argv: Vec<OsString>,
    pub env: Vec<EnvChange>,
}

/// How `build_agent_command` fails.
#[derive(Debug, PartialEq, Eq)]
pub enum LaunchError {
    /// `die MESSAGE`.
    Die(String),
    /// A `set -e` abort with no message of its own.
    Aborted,
}

/// The Claude hooks JSON, with `report` spliced in raw as `printf %s` does.
fn claude_hooks(report: &[u8]) -> Vec<u8> {
    const EVENTS: [(&str, &str, &str); 10] = [
        ("Notification", "permission_prompt", "--perm on"),
        (
            "Notification",
            "elicitation_dialog|elicitation_url_dialog",
            "--asking",
        ),
        (
            "Notification",
            "elicitation_complete|elicitation_response",
            "--tool-end",
        ),
        ("ElicitationResult", "", "--tool-end"),
        ("PreToolUse", "", "--tool-start"),
        ("PostToolUse", "", "--tool-end"),
        ("PostToolUseFailure", "", "--tool-end"),
        ("UserPromptSubmit", "", "--turn-start"),
        ("Stop", "", "--turn-end"),
        ("StopFailure", "", "--turn-end"),
    ];
    let mut out = b"{\"hooks\":{".to_vec();
    let mut previous = "";
    for (event, matcher, flag) in EVENTS {
        if event == previous {
            out.push(b',');
        } else {
            if !previous.is_empty() {
                out.extend_from_slice(b"],");
            }
            out.extend_from_slice(format!("\"{event}\":[").as_bytes());
        }
        previous = event;
        out.push(b'{');
        if !matcher.is_empty() {
            out.extend_from_slice(format!("\"matcher\":\"{matcher}\",").as_bytes());
        }
        out.extend_from_slice(b"\"hooks\":[{\"type\":\"command\",\"command\":\"");
        out.extend_from_slice(report);
        out.extend_from_slice(format!(" {flag}\"}}]}}").as_bytes());
    }
    out.extend_from_slice(b"]}}");
    out
}

fn lossy(value: &OsStr) -> String {
    value.to_string_lossy().into_owned()
}

fn joined(parts: &[&OsStr]) -> OsString {
    let mut out = OsString::new();
    for part in parts {
        out.push(part);
    }
    out
}

/// `build_agent_command`: the agent's argument vector and the environment
/// the child runs with. Records and `@launch_hooks` are written through
/// `host` in the bash order, so a failure leaves the same state behind.
pub fn build_agent_command(
    request: &LaunchRequest,
    host: &mut impl LaunchHost,
) -> Result<Launch, LaunchError> {
    let agent = request.agent;
    let here = request.here;
    let mut env = Vec::<EnvChange>::new();

    // `printf -v PATH '%s:%s' "$here" "$PATH"` fails under `set -u`.
    let old_path = host.env("PATH").ok_or(LaunchError::Aborted)?;
    let mut path = joined(&[here, OsStr::new(":"), &old_path]);
    let spawn_bin = host.env("TMUX_SPAWN_BIN").filter(|b| !b.is_empty());
    if let Some(bin) = &spawn_bin {
        path = joined(&[bin, OsStr::new(":"), &path]);
    }
    env.push(("PATH".into(), Some(path.clone())));

    if !full_agent_kind(agent, request.codex_homes) {
        if request.resume {
            return Err(LaunchError::Die(format!(
                "cannot resume '{}': no conversation adapter",
                lossy(agent)
            )));
        }
        let executable = agent_executable(agent, spawn_bin.as_deref(), &path, |p| {
            host.is_executable_file(p)
        })
        .ok_or_else(|| {
            LaunchError::Die(format!(
                "unknown agent '{}': not an executable on PATH",
                lossy(agent)
            ))
        })?;
        env.push(("TMUX_AGENTS_KIND".into(), Some(agent.to_owned())));
        for key in ["TMUX_AGENTS_ID", "TMUX_AGENTS_PINNED", "CLAUDECODE"] {
            env.push((key.into(), None));
        }
        return Ok(Launch {
            argv: vec![executable],
            env,
        });
    }

    // Explicit role overrides, without promoting option or default values.
    let mut preferences: Vec<(String, OsString)> = Vec::new();
    for role in ENV_ROLES {
        let key = format!("TMUX_AGENTS_CHAIN_{role}");
        let value = host.env(&key).unwrap_or_default();
        env.push((key.clone(), Some(value.clone())));
        preferences.push((key.clone(), value));
        let key = format!("{key}_ARGS");
        if let Some(value) = host.env(&key) {
            env.push((key.clone(), Some(value.clone())));
            preferences.push((key, value));
        }
    }
    env.push((
        "TMUX_AGENTS_CODEX_HOMES".into(),
        Some(request.codex_homes.to_owned()),
    ));
    let sub_auto = match request.launch_mode {
        LaunchMode::Spawn => host.sub_auto(),
        LaunchMode::Start => "off".into(),
    };
    for key in ["CLAUDECODE", "TMUX_AGENTS_PINNED", "TMUX_AGENTS_ID"] {
        env.push((key.into(), None));
    }
    let pane = host.env("TMUX_PANE").unwrap_or_default();
    let mut argv: Vec<OsString> = Vec::new();

    if agent == "claude" {
        if !pane.is_empty() {
            let id = host.pane_agent_id(&pane).ok_or(LaunchError::Aborted)?;
            if let Some(id) = id.to_str().filter(|id| valid_agent_id(id)) {
                env.push(("TMUX_AGENTS_ID".into(), Some(id.into())));
                if !host.record_set(id, "codex_preferences", "") {
                    return Err(LaunchError::Aborted);
                }
            }
        }
        let report = joined(&[
            OsStr::new("'"),
            here,
            OsStr::new("/tmux-agent-report' --pane '"),
            &pane,
            OsStr::new("'"),
        ]);
        argv.push("claude".into());
        if sub_auto == "on" {
            argv.extend(["--permission-mode".into(), "auto".into()]);
        }
        argv.push("--settings".into());
        argv.push(OsString::from_vec(claude_hooks(report.as_bytes())));
        if request.resume {
            argv.extend(["--resume".into(), request.sid.to_owned()]);
        } else if !request.sid.is_empty() {
            argv.extend(["--session-id".into(), request.sid.to_owned()]);
        }
    } else {
        let mut codex_home = host.env("CODEX_HOME");
        if agent != "codex" {
            let home = codex_homes::home_for(request.codex_homes, agent).ok_or_else(|| {
                LaunchError::Die(format!(
                    "unknown agent '{}' (claude, codex, or a TMUX_AGENTS_CODEX_HOMES profile)",
                    lossy(agent)
                ))
            })?;
            env.push(("CODEX_HOME".into(), Some(home.to_owned())));
            codex_home = Some(home.to_owned());
        }
        let notify_id = host.pane_agent_id(&pane).ok_or(LaunchError::Aborted)?;
        let mut snapshot = String::from("{");
        for (i, (key, value)) in preferences.iter().enumerate() {
            if i > 0 {
                snapshot.push_str(", ");
            }
            json_ascii(key.as_bytes(), &mut snapshot);
            snapshot.push_str(": ");
            json_ascii(value.as_bytes(), &mut snapshot);
        }
        snapshot.push('}');
        let mut pins = Vec::new();
        for (key, raw) in [
            ("TMUX_PANE", pane.clone()),
            ("TMUX", host.env("TMUX").unwrap_or_default()),
            ("TMUX_AGENTS_CODEX_HOMES", request.codex_homes.to_owned()),
        ] {
            let value = json_utf8(&raw)
                .ok_or_else(|| LaunchError::Die("cannot encode Codex environment".into()))?;
            pins.push(format!("shell_environment_policy.set.{key}={value}"));
        }
        let notify_id = notify_id
            .to_str()
            .filter(|id| valid_agent_id(id))
            .ok_or_else(|| LaunchError::Die("cannot verify Codex launch identity".into()))?
            .to_string();
        if !host.record_set(&notify_id, "codex_preferences", &snapshot) {
            return Err(LaunchError::Die(
                "cannot save Codex launch preferences".into(),
            ));
        }
        let mut codex_env: Vec<OsString> = vec![
            "-c".into(),
            format!("shell_environment_policy.set.TMUX_AGENTS_ID=\"{notify_id}\"").into(),
        ];
        for pin in pins {
            codex_env.push("-c".into());
            codex_env.push(pin.into());
        }
        let mcp_error = || LaunchError::Die("cannot encode Codex MCP environment".into());
        // `${CODEX_HOME:-$HOME/.codex}` under `set -u`.
        let dir = match codex_home.filter(|h| !h.is_empty()) {
            Some(home) => home,
            None => joined(&[
                &host.env("HOME").ok_or_else(mcp_error)?,
                OsStr::new("/.codex"),
            ]),
        };
        let config = host.read_file(&PathBuf::from(dir).join("config.toml"));
        codex_env.extend(
            codex_mcp_pins(
                config.as_deref(),
                host.env("TMUX").as_deref(),
                host.env("TMUX_PANE").as_deref(),
                OsStr::new(&notify_id),
            )
            .ok_or_else(mcp_error)?,
        );
        let notify = joined(&[
            OsStr::new("notify=[\""),
            here,
            OsStr::new(&format!(
                "/tmux-agent-report\",\"--agent-id\",\"{notify_id}\",\"--codex-notify\"]"
            )),
        ]);
        for key in [
            "TMUX_AGENTS_PINNED",
            "TMUX_AGENTS_DEPTH",
            "TMUX_AGENTS_KIND",
        ] {
            env.push((key.into(), None));
        }
        argv.push("codex".into());
        if request.resume {
            argv.push("resume".into());
        }
        if sub_auto == "on" {
            argv.extend(["-c".into(), "approvals_reviewer=\"auto_review\"".into()]);
        }
        argv.extend(codex_env);
        argv.extend(["-c".into(), notify]);
        if request.resume {
            argv.push(request.sid.to_owned());
        }
    }
    if !pane.is_empty() && !host.set_launch_hooks(&pane) {
        return Err(LaunchError::Aborted);
    }
    Ok(Launch { argv, env })
}

/// What `project_base_branch` asks git and the file system.
pub trait GitHost {
    /// `$(git rev-parse --show-toplevel 2>/dev/null)`; `None` on failure.
    fn toplevel(&mut self) -> Option<OsString>;
    /// `[ -f PATH ]`.
    fn is_file(&mut self, path: &Path) -> bool;
    /// `$(git config --file PATH --get chain.baseBranch)`: the output with
    /// trailing newlines removed, or the exit status.
    fn config_base_branch(&mut self, path: &Path) -> Result<OsString, i32>;
    /// `git check-ref-format REFNAME` succeeds.
    fn check_ref_format(&mut self, refname: &OsStr) -> bool;
}

/// `project_base_branch`: `chain.baseBranch` from the worktree root's
/// `.tmux-agents.conf`, else `main`. Errors are the `die` messages.
pub fn project_base_branch(git: &mut impl GitHost) -> Result<OsString, String> {
    let Some(root) = git.toplevel() else {
        return Ok("main".into());
    };
    let mut base = OsString::from("main");
    let conf = Path::new(&joined(&[&root, OsStr::new("/.tmux-agents.conf")])).to_path_buf();
    if git.is_file(&conf) {
        match git.config_base_branch(&conf) {
            Ok(value) => base = value,
            Err(1) => {}
            Err(_) => return Err("cannot read .tmux-agents.conf".into()),
        }
    }
    if !git.check_ref_format(&joined(&[OsStr::new("refs/heads/"), &base])) {
        return Err("invalid chain.baseBranch".into());
    }
    Ok(base)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn os(s: &str) -> &OsStr {
        OsStr::new(s)
    }

    fn strings(argv: &[OsString]) -> Vec<String> {
        argv.iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    const HERE: &str = "/opt/ta/bin";
    const ID: &str = "a0123456789ab";

    /// Stub tmux, records and files, as the bash golden harness used.
    struct Fake {
        env: Vec<(&'static str, OsString)>,
        executables: Vec<&'static str>,
        config: Option<Vec<u8>>,
        pane_id: Option<OsString>,
        record_ok: bool,
        records: RefCell<Vec<(String, String, String)>>,
        hooks: Vec<OsString>,
        reads: Vec<PathBuf>,
    }

    impl Fake {
        fn new(env: &[(&'static str, &str)]) -> Self {
            let mut all = vec![
                ("PATH", OsString::from("/usr/bin:/bin")),
                ("HOME", OsString::from("/home/user")),
                ("TMUX_PANE", OsString::from("%7")),
                ("TMUX", OsString::from("/tmp/sock,1,0")),
            ];
            for (k, v) in env {
                all.retain(|(key, _)| key != k);
                all.push((k, OsString::from(v)));
            }
            Self {
                env: all,
                executables: vec![],
                config: None,
                pane_id: Some(ID.into()),
                record_ok: true,
                records: RefCell::new(vec![]),
                hooks: vec![],
                reads: vec![],
            }
        }

        fn without(mut self, key: &str) -> Self {
            self.env.retain(|(k, _)| *k != key);
            self
        }
    }

    impl LaunchHost for Fake {
        fn env(&self, key: &str) -> Option<OsString> {
            self.env
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v.clone())
        }
        fn is_executable_file(&self, path: &Path) -> bool {
            self.executables.iter().any(|e| Path::new(e) == path)
        }
        fn sub_auto(&mut self) -> OsString {
            self.env("TMUX_AGENTS_SUB_AUTO")
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "on".into())
        }
        fn pane_agent_id(&mut self, _pane: &OsStr) -> Option<OsString> {
            self.pane_id.clone()
        }
        fn record_set(&mut self, id: &str, key: &str, value: &str) -> bool {
            self.records
                .borrow_mut()
                .push((id.into(), key.into(), value.into()));
            self.record_ok
        }
        fn read_file(&mut self, path: &Path) -> Option<Vec<u8>> {
            self.reads.push(path.to_path_buf());
            self.config.clone()
        }
        fn set_launch_hooks(&mut self, pane: &OsStr) -> bool {
            self.hooks.push(pane.to_owned());
            true
        }
    }

    fn build(
        fake: &mut Fake,
        agent: &str,
        mode: LaunchMode,
        sid: &str,
        resume: bool,
        homes: &str,
    ) -> Result<Launch, LaunchError> {
        let request = LaunchRequest {
            agent: os(agent),
            launch_mode: mode,
            sid: os(sid),
            resume,
            here: os(HERE),
            codex_homes: os(homes),
        };
        build_agent_command(&request, fake)
    }

    fn env_of(launch: &Launch, key: &str) -> Option<Option<String>> {
        launch
            .env
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_ref().map(|v| v.to_string_lossy().into_owned()))
    }

    const CLAUDE_HOOKS: &str = r#"{"hooks":{"Notification":[{"matcher":"permission_prompt","hooks":[{"type":"command","command":"'/opt/ta/bin/tmux-agent-report' --pane '%7' --perm on"}]},{"matcher":"elicitation_dialog|elicitation_url_dialog","hooks":[{"type":"command","command":"'/opt/ta/bin/tmux-agent-report' --pane '%7' --asking"}]},{"matcher":"elicitation_complete|elicitation_response","hooks":[{"type":"command","command":"'/opt/ta/bin/tmux-agent-report' --pane '%7' --tool-end"}]}],"ElicitationResult":[{"hooks":[{"type":"command","command":"'/opt/ta/bin/tmux-agent-report' --pane '%7' --tool-end"}]}],"PreToolUse":[{"hooks":[{"type":"command","command":"'/opt/ta/bin/tmux-agent-report' --pane '%7' --tool-start"}]}],"PostToolUse":[{"hooks":[{"type":"command","command":"'/opt/ta/bin/tmux-agent-report' --pane '%7' --tool-end"}]}],"PostToolUseFailure":[{"hooks":[{"type":"command","command":"'/opt/ta/bin/tmux-agent-report' --pane '%7' --tool-end"}]}],"UserPromptSubmit":[{"hooks":[{"type":"command","command":"'/opt/ta/bin/tmux-agent-report' --pane '%7' --turn-start"}]}],"Stop":[{"hooks":[{"type":"command","command":"'/opt/ta/bin/tmux-agent-report' --pane '%7' --turn-end"}]}],"StopFailure":[{"hooks":[{"type":"command","command":"'/opt/ta/bin/tmux-agent-report' --pane '%7' --turn-end"}]}]}}"#;

    // spawn-agent-args.sh

    #[test]
    fn spawn_agent_args_custom_args_follow_generated_claude_flags() {
        let mut fake = Fake::new(&[]);
        let sid = "11111111-2222-3333-4444-555555555555";
        let launch = build(&mut fake, "claude", LaunchMode::Spawn, sid, false, "").unwrap();
        assert_eq!(
            strings(&launch.argv),
            [
                "claude",
                "--permission-mode",
                "auto",
                "--settings",
                CLAUDE_HOOKS,
                "--session-id",
                sid
            ]
        );
        assert_eq!(
            fake.records.borrow().as_slice(),
            [(ID.into(), "codex_preferences".into(), String::new())]
        );
        assert_eq!(fake.hooks, [OsString::from("%7")]);
        assert_eq!(
            env_of(&launch, "PATH"),
            Some(Some("/opt/ta/bin:/usr/bin:/bin".into()))
        );
        assert_eq!(env_of(&launch, "TMUX_AGENTS_ID"), Some(Some(ID.into())));
        assert_eq!(env_of(&launch, "CLAUDECODE"), Some(None));
    }

    #[test]
    fn spawn_agent_args_resume_keeps_the_original_claude_session() {
        let mut fake = Fake::new(&[]);
        let launch = build(&mut fake, "claude", LaunchMode::Start, "sid-x", true, "").unwrap();
        assert_eq!(
            strings(&launch.argv),
            ["claude", "--settings", CLAUDE_HOOKS, "--resume", "sid-x"]
        );
    }

    #[test]
    fn spawn_agent_args_other_executable_receives_exact_args() {
        let mut fake = Fake::new(&[("TMUX_SPAWN_BIN", "/stubs")]);
        fake.executables = vec!["/stubs/other-agent", "/usr/bin/other-agent"];
        let launch = build(&mut fake, "other-agent", LaunchMode::Spawn, "", false, "").unwrap();
        assert_eq!(strings(&launch.argv), ["/stubs/other-agent"]);
        assert_eq!(
            env_of(&launch, "PATH"),
            Some(Some("/stubs:/opt/ta/bin:/usr/bin:/bin".into()))
        );
        assert_eq!(
            env_of(&launch, "TMUX_AGENTS_KIND"),
            Some(Some("other-agent".into()))
        );
        assert!(fake.hooks.is_empty() && fake.records.borrow().is_empty());
        let resume = build(&mut fake, "other-agent", LaunchMode::Spawn, "x", true, "");
        assert_eq!(
            resume,
            Err(LaunchError::Die(
                "cannot resume 'other-agent': no conversation adapter".into()
            ))
        );
        let unknown = build(&mut fake, "nope", LaunchMode::Spawn, "", false, "");
        assert_eq!(
            unknown,
            Err(LaunchError::Die(
                "unknown agent 'nope': not an executable on PATH".into()
            ))
        );
    }

    #[test]
    fn spawn_agent_args_inherited_profile_home_and_resume_replaces_args_after_resume_prefix() {
        let mut fake = Fake::new(&[("TMUX_SPAWN_BIN", "/stubs")]);
        let homes = "p=/h/p other";
        let launch = build(&mut fake, "p", LaunchMode::Start, "t-1", true, homes).unwrap();
        assert_eq!(
            strings(&launch.argv),
            [
                "codex",
                "resume",
                "-c",
                "shell_environment_policy.set.TMUX_AGENTS_ID=\"a0123456789ab\"",
                "-c",
                "shell_environment_policy.set.TMUX_PANE=\"%7\"",
                "-c",
                "shell_environment_policy.set.TMUX=\"/tmp/sock,1,0\"",
                "-c",
                "shell_environment_policy.set.TMUX_AGENTS_CODEX_HOMES=\"p=/h/p other\"",
                "-c",
                "notify=[\"/opt/ta/bin/tmux-agent-report\",\"--agent-id\",\"a0123456789ab\",\"--codex-notify\"]",
                "t-1"
            ]
        );
        assert_eq!(env_of(&launch, "CODEX_HOME"), Some(Some("/h/p".into())));
        assert_eq!(fake.reads, [PathBuf::from("/h/p/config.toml")]);
        assert_eq!(
            fake.records.borrow()[0].2,
            "{\"TMUX_AGENTS_CHAIN_MAIN\": \"\", \"TMUX_AGENTS_CHAIN_DESIGNER\": \"\", \"TMUX_AGENTS_CHAIN_SECONDARY\": \"\", \"TMUX_AGENTS_CHAIN_WORKER\": \"\", \"TMUX_AGENTS_CHAIN_REVIEWER\": \"\", \"TMUX_AGENTS_CHAIN_RUNNER\": \"\", \"TMUX_AGENTS_CHAIN_RESEARCHER\": \"\"}"
        );
    }

    #[test]
    fn spawn_agent_args_explicit_plain_codex_overrides_parent_profile() {
        let mut fake = Fake::new(&[
            ("TMUX_AGENTS_CHAIN_WORKER", "codex"),
            ("TMUX_AGENTS_CHAIN_WORKER_ARGS", "-m \"x\"\t\x7fé"),
            ("TMUX_AGENTS_SUB_AUTO", "off"),
        ]);
        fake.config = Some(b"[mcp_servers.tmux-agents]  # pinned\ncommand = \"x\"\n".to_vec());
        let launch = build(&mut fake, "codex", LaunchMode::Spawn, "", false, "p=/h/p").unwrap();
        assert_eq!(env_of(&launch, "CODEX_HOME"), None);
        assert_eq!(fake.reads, [PathBuf::from("/home/user/.codex/config.toml")]);
        assert_eq!(
            strings(&launch.argv[8..]),
            [
                "shell_environment_policy.set.TMUX_AGENTS_CODEX_HOMES=\"p=/h/p\"",
                "-c",
                "mcp_servers.tmux-agents.env.TMUX=\"/tmp/sock,1,0\"",
                "-c",
                "mcp_servers.tmux-agents.env.TMUX_PANE=\"%7\"",
                "-c",
                "mcp_servers.tmux-agents.env.TMUX_AGENTS_ID=\"a0123456789ab\"",
                "-c",
                "notify=[\"/opt/ta/bin/tmux-agent-report\",\"--agent-id\",\"a0123456789ab\",\"--codex-notify\"]",
            ]
        );
        assert_eq!(
            fake.records.borrow()[0].2,
            "{\"TMUX_AGENTS_CHAIN_MAIN\": \"\", \"TMUX_AGENTS_CHAIN_DESIGNER\": \"\", \"TMUX_AGENTS_CHAIN_SECONDARY\": \"\", \"TMUX_AGENTS_CHAIN_WORKER\": \"codex\", \"TMUX_AGENTS_CHAIN_WORKER_ARGS\": \"-m \\\"x\\\"\\t\\u007f\\u00e9\", \"TMUX_AGENTS_CHAIN_REVIEWER\": \"\", \"TMUX_AGENTS_CHAIN_RUNNER\": \"\", \"TMUX_AGENTS_CHAIN_RESEARCHER\": \"\"}"
        );
        assert_eq!(env_of(&launch, "TMUX_AGENTS_DEPTH"), Some(None));
    }

    #[test]
    fn spawn_agent_args_codex_launch_failures_keep_bash_order() {
        let mut fake = Fake::new(&[]);
        fake.env.push((
            "TMUX_AGENTS_CHAIN_MAIN_ARGS",
            OsString::from_vec(b"\xff".to_vec()),
        ));
        fake.pane_id = Some("not-an-id".into());
        let err = build(&mut fake, "codex", LaunchMode::Start, "", false, "");
        assert_eq!(
            err,
            Err(LaunchError::Die(
                "cannot verify Codex launch identity".into()
            ))
        );
        assert!(fake.records.borrow().is_empty());
        fake.pane_id = Some(ID.into());
        build(&mut fake, "codex", LaunchMode::Start, "", false, "").unwrap();
        assert!(fake.records.borrow()[0]
            .2
            .contains("\"TMUX_AGENTS_CHAIN_MAIN_ARGS\": \"\\udcff\""));
        let mut bad = Fake::new(&[]);
        bad.env
            .push(("TMUX_PANE", OsString::from_vec(b"%\xff".to_vec())));
        bad.env.remove(2);
        assert_eq!(
            build(&mut bad, "codex", LaunchMode::Start, "", false, ""),
            Err(LaunchError::Die("cannot encode Codex environment".into()))
        );
        let mut failing = Fake::new(&[]);
        failing.record_ok = false;
        assert_eq!(
            build(&mut failing, "codex", LaunchMode::Start, "", false, ""),
            Err(LaunchError::Die(
                "cannot save Codex launch preferences".into()
            ))
        );
        assert_eq!(
            build(&mut failing, "claude", LaunchMode::Start, "", false, ""),
            Err(LaunchError::Aborted)
        );
        let mut homeless = Fake::new(&[]).without("HOME");
        assert_eq!(
            build(&mut homeless, "codex", LaunchMode::Start, "", false, ""),
            Err(LaunchError::Die(
                "cannot encode Codex MCP environment".into()
            ))
        );
        let mut tmuxless = Fake::new(&[]).without("TMUX_PANE");
        tmuxless.config = Some(b"[mcp_servers.tmux-agents]".to_vec());
        assert_eq!(
            build(&mut tmuxless, "codex", LaunchMode::Start, "", false, ""),
            Err(LaunchError::Die(
                "cannot encode Codex MCP environment".into()
            ))
        );
        let mut pathless = Fake::new(&[]).without("PATH");
        assert_eq!(
            build(&mut pathless, "claude", LaunchMode::Start, "", false, ""),
            Err(LaunchError::Aborted)
        );
    }

    // pane-pins.sh

    #[test]
    fn pane_pins_wrapper_pins_only_with_the_tmux_agents_table() {
        let id = os(ID);
        let (tmux, pane) = (Some(os("/tmp/s,1,0")), Some(os("%0")));
        let other = b"[mcp_servers.other]\ncommand = \"other\"\n";
        assert!(codex_mcp_pins(Some(other), tmux, pane, id)
            .unwrap()
            .is_empty());
        assert!(codex_mcp_pins(None, tmux, pane, id).unwrap().is_empty());
        let mut both = other.to_vec();
        both.extend_from_slice(b"\t[mcp_servers.tmux-agents] \r\ncommand = \"tmux-agents\"\n");
        let pins = codex_mcp_pins(Some(&both), tmux, pane, id).unwrap();
        assert_eq!(
            strings(&pins),
            [
                "-c",
                "mcp_servers.tmux-agents.env.TMUX=\"/tmp/s,1,0\"",
                "-c",
                "mcp_servers.tmux-agents.env.TMUX_PANE=\"%0\"",
                "-c",
                "mcp_servers.tmux-agents.env.TMUX_AGENTS_ID=\"a0123456789ab\"",
            ]
        );
        for header in [
            &b"[mcp_servers.tmux-agents] x"[..],
            b"# [mcp_servers.tmux-agents]",
        ] {
            assert!(codex_mcp_pins(Some(header), tmux, pane, id)
                .unwrap()
                .is_empty());
        }
        let weird = codex_mcp_pins(Some(&both), Some(os("a\"\\\x01\x7fé")), pane, id).unwrap();
        assert_eq!(
            weird[1],
            "mcp_servers.tmux-agents.env.TMUX=\"a\\\"\\\\\\u0001\\u007fé\""
        );
    }

    // agent-command.sh

    struct Procs {
        kinds: Vec<(&'static str, &'static str)>,
        homes: &'static str,
        ps: Option<&'static str>,
        home: Option<&'static str>,
    }

    impl ProcessHost for Procs {
        fn record_kind(&mut self, id: &str) -> String {
            self.kinds
                .iter()
                .find(|(i, _)| *i == id)
                .map_or(String::new(), |(_, k)| k.to_string())
        }
        fn codex_homes(&mut self) -> OsString {
            self.homes.into()
        }
        fn processes(&mut self) -> Option<String> {
            self.ps.map(String::from)
        }
        fn process_codex_home(&mut self, _pid: &str) -> Option<OsString> {
            self.home.map(OsString::from)
        }
    }

    const PS: &str = "    1     0 /sbin/launchd\n  100     1 /bin/sh\n  101   100 /tmp/bin space/claude\n  200     1 /bin/sh\n  201   200 /tmp/bin space/codex\n  300     1 /bin/sh\n  301   300 /tmp/bin space/claude\n";

    fn procs(ps: Option<&'static str>) -> Procs {
        Procs {
            kinds: vec![(ID, "claude"), ("a000000000002", "account")],
            homes: "account=/tmp/home",
            ps,
            home: Some("/tmp/home"),
        }
    }

    fn pane(id: &str, pid: &str, dead: &str, tracked: &str, shell: &str) -> PaneSnapshot {
        PaneSnapshot::parse(&format!("{id}|{pid}|{dead}|{tracked}|{shell}|sh\n"))
    }

    #[test]
    fn agent_command_untracked_pane_retains_raw_command() {
        let snap = pane(ID, "100", "0", "", "");
        assert_eq!(
            pane_agent_command(&snap, false, &mut procs(Some(PS))),
            Ok("sh".into())
        );
    }

    #[test]
    fn agent_command_marked_shell_retains_raw_command() {
        let snap = pane(ID, "100", "0", "1", "1");
        assert_eq!(
            pane_agent_command(&snap, false, &mut procs(Some(PS))),
            Ok("sh".into())
        );
        assert_eq!(
            pane_agent_command(&snap, true, &mut procs(Some(PS))),
            Err(1)
        );
    }

    #[test]
    fn agent_command_peers_command_identifies_live_claude_child() {
        let snap = pane(ID, "100", "0", "1", "");
        assert_eq!(
            pane_agent_command(&snap, false, &mut procs(Some(PS))),
            Ok("claude".into())
        );
        assert_eq!(
            pane_agent_command(&snap, true, &mut procs(Some(PS))),
            Ok("claude|101".into())
        );
        assert_eq!(pane_agent_command(&snap, false, &mut procs(None)), Err(2));
    }

    #[test]
    fn agent_command_peers_marks_exited_recorded_claude() {
        let ps = "  100     1 /bin/sh\n";
        let snap = pane(ID, "100", "0", "1", "");
        assert_eq!(
            pane_agent_command(&snap, false, &mut procs(Some(ps))),
            Ok("claude (exited)".into())
        );
        assert_eq!(
            pane_agent_command(&snap, true, &mut procs(Some(ps))),
            Err(1)
        );
        let dead = pane(ID, "100", "1", "1", "");
        assert_eq!(
            pane_agent_command(&dead, false, &mut procs(None)),
            Ok("claude (exited)".into())
        );
    }

    #[test]
    fn agent_command_unrelated_live_claude_does_not_revive_exited_claude() {
        let ps = "  100     1 /bin/sh\n  301   300 /tmp/bin space/claude\n  300 1 sh\n";
        let snap = pane(ID, "100", "0", "1", "");
        assert_eq!(
            pane_agent_command(&snap, false, &mut procs(Some(ps))),
            Ok("claude (exited)".into())
        );
    }

    #[test]
    fn agent_command_profile_label_uses_recorded_kind() {
        let snap = pane("a000000000002", "200", "0", "1", "");
        assert_eq!(
            pane_agent_command(&snap, false, &mut procs(Some(PS))),
            Ok("account".into())
        );
        assert_eq!(
            pane_agent_command(&snap, true, &mut procs(Some(PS))),
            Ok("account|201".into())
        );
        let mut plain = procs(Some(PS));
        plain.home = None;
        assert_eq!(
            pane_agent_command(&snap, true, &mut plain),
            Ok("codex|201".into())
        );
        let mut stale = procs(Some(PS));
        stale.homes = "";
        assert_eq!(
            pane_agent_command(&snap, false, &mut stale),
            Ok("sh".into())
        );
    }

    #[test]
    fn agent_command_nearest_wrapper_wins_then_lower_pid() {
        let ps = "10 1 sh\n30 20 codex\n20 10 claude\n12 10 codex\n11 10 claude\n";
        assert_eq!(
            match_agent_process(ps, "10", "codex", ""),
            Some("codex|12".into())
        );
        assert_eq!(
            match_agent_process(ps, "10", "", "|claude|codex|"),
            Some("claude|11".into())
        );
        let cycle = "5 6 claude\n6 5 sh\n";
        assert_eq!(match_agent_process(cycle, "10", "claude", ""), None);
    }

    #[test]
    fn agent_command_fixture_foreground_is_not_the_agent() {
        assert_eq!(PaneSnapshot::parse("a1|2|0|1||cmd|x|\n").raw, "cmd|x|");
        assert_eq!(PaneSnapshot::parse("a1|2|0|1||cmd|\n").raw, "cmd");
        assert_eq!(PaneSnapshot::parse("a1|2\n").pid, "2");
    }

    #[test]
    fn agent_command_process_codex_home_reads_only_the_matched_process() {
        let environ = b"HOME=/h\0XCODEX_HOME=/no\0CODEX_HOME=/a b\nc\0CODEX_HOME=/second\0";
        assert_eq!(codex_home_from_environ(environ), Some(b"/a b\nc".to_vec()));
        assert_eq!(
            codex_home_from_environ(b"CODEX_HOME=/last"),
            Some(b"/last".to_vec())
        );
        assert_eq!(codex_home_from_environ(b"HOME=/h\0"), None);
        let ps = b"codex XCODEX_HOME=/no CODEX_HOME= CODEX_HOME=/yes/home TERM=x\n";
        assert_eq!(codex_home_from_ps(ps), Some(b"/yes/home".to_vec()));
        assert_eq!(
            codex_home_from_ps(b"CODEX_HOME=/first x"),
            Some(b"/first".to_vec())
        );
        assert_eq!(codex_home_from_ps(b"codex\n"), None);
    }

    #[test]
    fn agent_command_name_kind_prefers_profiles_and_falls_back_to_command() {
        let homes = || OsString::from("work=/h");
        let none = |_: &str| false;
        let cmd = || "zsh".to_string();
        assert_eq!(
            pane_name_kind(ID, |_| "work".into(), homes, none, cmd),
            "codex"
        );
        assert_eq!(
            pane_name_kind(ID, |_| "claude".into(), homes, none, cmd),
            "claude"
        );
        assert_eq!(
            pane_name_kind(ID, |_| "removed".into(), homes, none, cmd),
            "zsh"
        );
        assert_eq!(
            pane_name_kind(ID, |_| "aider".into(), homes, |_| true, cmd),
            "aider"
        );
        assert_eq!(
            pane_name_kind("bad", |_| unreachable!(), homes, none, cmd),
            "zsh"
        );
    }

    #[test]
    fn agent_command_executable_lookup_is_a_basename_search() {
        let exe = |p: &Path| ["/stubs/x", "./y", "/usr/bin/x"].contains(&p.to_str().unwrap());
        assert_eq!(
            agent_executable(os("x"), Some(os("/stubs")), os("/usr/bin"), exe),
            Some("/stubs/x".into())
        );
        assert_eq!(
            agent_executable(os("x"), Some(os("")), os("/usr/bin"), exe),
            Some("/usr/bin/x".into())
        );
        assert_eq!(
            agent_executable(os("y"), None, os("/a::/b"), exe),
            Some("./y".into())
        );
        for bad in ["", "-x", "a/x", "a b", "$(x)"] {
            assert_eq!(agent_executable(os(bad), None, os("/usr/bin"), exe), None);
        }
        assert!(full_agent_kind(os("codex"), os("")));
        assert!(full_agent_kind(os("p"), os("p=/h")));
        assert!(!full_agent_kind(os("aider"), os("p=/h")));
    }

    // codex-startup.sh

    #[test]
    fn codex_startup_rejects_trust_selector_as_delivery_target() {
        assert!(claude_trust_dialog(
            " Accessing workspace:\n\n ❯ No, exit\n   Yes, I trust this folder\n"
        ));
    }

    #[test]
    fn codex_startup_claude_exits_observation_at_prompt_despite_wrapped_text() {
        assert!(!claude_trust_dialog(
            "Accessing workspace:\n          Yes, I trust\n this folder\n❯ "
        ));
    }

    #[test]
    fn codex_startup_observer_only_for_full_adapters() {
        let args = startup_observer_args(
            os(HERE),
            os("codex-test"),
            os("codex-test=/p"),
            os("%3"),
            os(ID),
            42,
        )
        .unwrap();
        assert_eq!(
            strings(&args),
            [
                "/bin/bash",
                "/opt/ta/bin/tmux-agents-startup.sh",
                "%3",
                ID,
                "42",
                "codex-test"
            ]
        );
        assert!(
            startup_observer_args(os(HERE), os("aider"), os(""), os("%3"), os(ID), 1).is_none()
        );
    }

    // hermetic-env.sh

    #[test]
    fn hermetic_env_isolated_caller_environment_restores_presence() {
        let names = launch_env_names();
        assert_eq!(names.len(), 24);
        assert_eq!(&names[..2], ["PATH", "CODEX_HOME"]);
        assert!(names.contains(&"TMUX_AGENTS_CHAIN_SECONDARY_ARGS".to_string()));
        let snapshot = launch_env_snapshot(|k| match k {
            "PATH" => Some("/bin".into()),
            "TMUX_AGENTS_DEPTH" => Some("".into()),
            _ => None,
        });
        assert_eq!(snapshot[0], ("PATH".into(), Some("/bin".into())));
        assert_eq!(snapshot[8], ("TMUX_AGENTS_DEPTH".into(), Some("".into())));
        assert_eq!(snapshot[1], ("CODEX_HOME".into(), None));
    }

    // hook-output.sh has no case for this code; tmux-agent-report and
    // tmux-agents-status print these warnings.

    #[test]
    fn launch_warnings_quote_names_as_bash_printf_q() {
        assert_eq!(
            String::from_utf8(warn_launch_hooks("1", "", b"claude-x", "worker")).unwrap(),
            "WARNING: launch hooks not verified; needs-you may stay set after an answer. Relaunch with: tmux-agents start worker --name claude-x -- <resume arguments>\n"
        );
        assert_eq!(
            String::from_utf8(warn_launch_hooks("1", "0", b"a b", "")).unwrap(),
            "WARNING: launch hooks not verified; needs-you may stay set after an answer. Relaunch with: tmux-agents start <agent> --name a\\ b --exact -- <resume arguments>\n"
        );
        assert!(warn_launch_hooks("1", "1", b"x", "").is_empty());
        assert!(warn_launch_hooks("0", "", b"x", "").is_empty());
        assert_eq!(
            String::from_utf8(warn_missing_role("1", "", b"")).unwrap(),
            "WARNING: no role assigned; set it with: tmux-agents role ROLE --from ''\n"
        );
        assert!(warn_missing_role("1", "main", b"x").is_empty());
        let q = |s: &[u8]| String::from_utf8(shell_quote(s)).unwrap();
        assert_eq!(
            q(b"a\x1bb\x01c\x7fd e'f\\g\"$h"),
            "$'a\\Eb\\001c\\177d e\\'f\\\\g\"$h'"
        );
        assert_eq!(q(b"#x"), "\\#x");
        assert_eq!(q(b"a#"), "a#");
        assert_eq!(q(b"\x07\x08\x0b\x0c\r"), "$'\\a\\b\\v\\f\\r'");
        assert_eq!(q("~xé".as_bytes()), "~xé");
        assert_eq!(
            q(b"a,b=c@d%e^f+g:h]i{j}k!l#m"),
            "a\\,b=c@d%e\\^f+g:h\\]i\\{j\\}k\\!l#m"
        );
    }

    // tmux_agents_mission.py `project_base_branch`

    struct Git {
        root: Option<&'static str>,
        conf: bool,
        value: Result<&'static str, i32>,
        valid: bool,
        asked: Vec<OsString>,
    }

    impl GitHost for Git {
        fn toplevel(&mut self) -> Option<OsString> {
            self.root.map(OsString::from)
        }
        fn is_file(&mut self, path: &Path) -> bool {
            assert_eq!(path, Path::new("/repo/.tmux-agents.conf"));
            self.conf
        }
        fn config_base_branch(&mut self, _path: &Path) -> Result<OsString, i32> {
            self.value.map(OsString::from)
        }
        fn check_ref_format(&mut self, refname: &OsStr) -> bool {
            self.asked.push(refname.to_owned());
            self.valid
        }
    }

    #[test]
    fn project_base_branch_reads_the_checkout_policy() {
        let git = |root, conf, value, valid| Git {
            root,
            conf,
            value,
            valid,
            asked: vec![],
        };
        let mut outside = git(None, true, Ok("dev"), false);
        assert_eq!(project_base_branch(&mut outside), Ok("main".into()));
        let mut set = git(Some("/repo"), true, Ok("dev"), true);
        assert_eq!(project_base_branch(&mut set), Ok("dev".into()));
        assert_eq!(set.asked, [OsString::from("refs/heads/dev")]);
        let mut unset = git(Some("/repo"), true, Err(1), true);
        assert_eq!(project_base_branch(&mut unset), Ok("main".into()));
        let mut broken = git(Some("/repo"), true, Err(3), true);
        assert_eq!(
            project_base_branch(&mut broken),
            Err("cannot read .tmux-agents.conf".into())
        );
        let mut invalid = git(Some("/repo"), false, Ok("x"), false);
        assert_eq!(
            project_base_branch(&mut invalid),
            Err("invalid chain.baseBranch".into())
        );
    }
}
