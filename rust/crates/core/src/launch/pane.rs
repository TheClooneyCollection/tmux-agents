//! `pane_agent_command` and `process_codex_home`: which agent runs in a pane.

use crate::codex_homes;
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;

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
    let mut homes = OsString::new();
    let mut kind = String::new();
    let executable = if detect {
        if snapshot.shell == "1" || snapshot.dead == "1" {
            return Err(1);
        }
        homes = host.codex_homes();
        candidates = detect_candidates(&homes);
        String::new()
    } else {
        if snapshot.tracked != "1" || snapshot.shell == "1" {
            return Ok(snapshot.raw.clone());
        }
        kind = host.record_kind(&snapshot.id);
        match kind.as_str() {
            "claude" | "codex" => kind.clone(),
            "" => return Ok(snapshot.raw.clone()),
            _ => {
                homes = host.codex_homes();
                if codex_homes::home_for(&homes, OsStr::new(&kind)).is_none() {
                    return Ok(snapshot.raw.clone());
                }
                "codex".to_string()
            }
        }
    };
    if snapshot.dead != "1" {
        let processes = host.processes().ok_or(2)?;
        if let Some(found) =
            match_agent_process(&processes, &snapshot.pid, &executable, &candidates)
        {
            if !detect {
                return Ok(kind);
            }
            return Ok(detected_profile(found, &homes, host));
        }
    }
    if detect {
        return Err(1);
    }
    Ok(format!("{kind} (exited)"))
}

/// The detect mode `|claude|codex|PROFILE|...|` candidate list.
fn detect_candidates(homes: &OsStr) -> String {
    let mut candidates = String::from("|claude|codex|");
    for entry in homes
        .as_bytes()
        .split(|b| matches!(b, b' ' | b'\t' | b'\n'))
        .filter(|e| !e.is_empty())
    {
        let profile = entry.split(|&b| b == b'=').next().unwrap_or(entry);
        if codex_homes::home_for(homes, OsStr::from_bytes(profile)).is_some() {
            candidates.push_str(&String::from_utf8_lossy(profile));
            candidates.push('|');
        }
    }
    candidates
}

/// A detected `command|pid`, with `codex` named by its profile when the
/// process runs under a configured Codex home.
fn detected_profile(found: String, homes: &OsStr, host: &mut impl ProcessHost) -> String {
    let (command, pid) = found.split_once('|').unwrap_or((&found, ""));
    if command == "codex" {
        let home = host.process_codex_home(pid).unwrap_or_default();
        let profile = codex_homes::profile_for_home(homes, &home).unwrap_or_default();
        if !home.is_empty() && !profile.is_empty() {
            return format!("{}|{pid}", profile.to_string_lossy());
        }
    }
    found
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
