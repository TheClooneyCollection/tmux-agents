//! Direct registrations and the registry rows the picker and board read.

use super::snapshot::{address, record_files, snapshot};
use super::value::{as_str, text};
use super::{clean, dumps, get, put, read_record, string, truthy};
use super::{Error, Map, Panes, Records, Result, Row, Snap, COLUMNS};
use crate::{atomic, lock, paths};
use std::{
    fs, io,
    os::unix::fs::FileTypeExt,
    path::{Path, PathBuf},
};
use ta_core::json::Value;

/// How `registrations` probes a process and finds the socket directory.
pub struct Probe<'a> {
    /// `os.kill(pid, 0)`: `Ok(false)` for ESRCH and EPERM.
    pub alive: &'a dyn Fn(i32) -> io::Result<bool>,
    pub socket_dir: &'a dyn Fn() -> io::Result<PathBuf>,
}

pub(super) fn kill_zero(pid: i32) -> io::Result<bool> {
    // SAFETY: signal 0 only checks that the process exists.
    if unsafe { libc::kill(pid, 0) } == 0 {
        return Ok(true);
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::ESRCH | libc::EPERM) => Ok(false),
        _ => Err(error),
    }
}

impl Probe<'static> {
    pub fn system() -> Self {
        Probe {
            alive: &kill_zero,
            socket_dir: &paths::socket_dir,
        }
    }
}

/// `int(record['pid'])` for the forms this port accepts.
pub(super) fn pid_of(value: Option<&Value>) -> Result<i32> {
    let number;
    let token = match value {
        Some(Value::Number(n)) => {
            number = n.to_string();
            number.as_str()
        }
        Some(Value::Bool(b)) => return Ok(i32::from(*b)),
        Some(Value::String(s)) => s.trim_matches(|c: char| c.is_ascii_whitespace()),
        _ => return Err(Error::Decline),
    };
    let digits = token.strip_prefix(['-', '+']).unwrap_or(token);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Error::Decline);
    }
    token
        .strip_prefix('+')
        .unwrap_or(token)
        .parse()
        .map_err(|_| Error::Decline)
}

pub(super) fn is_socket(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.file_type().is_socket())
}

/// `registrations(root, panes)`: live pane records followed by live direct
/// registrations. Marks dead direct records offline. Caller holds `.lock`.
pub fn registrations(root: &Path, panes: &Records, probe: &Probe) -> Result<Vec<Map>> {
    let mut live: Vec<Map> = panes.iter().map(|(_, r)| r.clone()).collect();
    for (path, stem) in record_files(root) {
        let mut record = read_record(&path)?;
        let address = address(&record)?.to_owned();
        let wrapped = address.starts_with("unix:");
        if !(wrapped || address == format!("mailbox:{stem}")) {
            continue;
        }
        if truthy(get(&record, "alive").ok_or(Error::Decline)?) {
            let socket = Path::new(&address[address.len().min(5)..]);
            let running = (probe.alive)(pid_of(get(&record, "pid"))?)?;
            if !running || (wrapped && !is_socket(socket)) {
                if wrapped && socket == (probe.socket_dir)()?.join(format!("{stem}.sock")) {
                    match fs::remove_file(socket) {
                        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
                        _ => {}
                    }
                }
                put(&mut record, "alive", Value::Bool(false));
                put(&mut record, "peers", Value::Array(Vec::new()));
                put(&mut record, "pid", Value::Null);
                atomic::replace(&path, dumps(&record).as_bytes(), None, None)?;
            }
        }
        if truthy(get(&record, "alive").unwrap()) {
            live.push(record);
        }
    }
    Ok(live)
}

/// Python slice assignment `view[start:end] = items`.
pub(super) fn splice(view: &mut Vec<String>, start: usize, end: usize, items: Vec<String>) {
    let start = start.min(view.len());
    let end = end.clamp(start, view.len());
    view.splice(start..end, items);
}

/// Python index assignment; an index past the end raises.
pub(super) fn assign(view: &mut [String], idx: usize, value: &str) -> Result<()> {
    *view.get_mut(idx).ok_or(Error::Decline)? = value.to_owned();
    Ok(())
}

/// `registry_rows`: one snapshot plus direct registrations, under `.lock`.
/// `tmux_set` is a non-empty `TMUX`.
pub fn registry_rows(
    root: &Path,
    action: &str,
    projection: &str,
    panes: &mut dyn Panes,
    probe: &Probe,
    tmux_set: bool,
) -> Result<(Vec<Row>, Records)> {
    let _guard = lock::locked(&root.join(".lock"), true)?;
    let direct = root
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|n| n == "direct")
        && !tmux_set;
    let (mut rows, mut records) = if direct {
        (Vec::new(), Records::new())
    } else {
        let snap = Snap {
            projection,
            held: true,
            ..Snap::default()
        };
        snapshot(root, panes, &snap)?
    };
    if ["json", "board", "list", "names"].contains(&action) {
        for r in registrations(root, &records, probe)? {
            if !address(&r)?.starts_with("unix:") {
                continue;
            }
            let aid = string(&r, "agent_id")?.to_owned();
            match records.iter_mut().find(|(k, _)| *k == aid) {
                Some(entry) => entry.1 = r.clone(),
                None => records.push((aid.clone(), r.clone())),
            }
            if !projection.is_empty() {
                let mut view = vec!["-".to_owned(); projection.split('\t').count()];
                let name = string(&r, "name")?.to_owned();
                let head = vec!["P".into(), aid.clone(), name, "0".into()];
                splice(&mut view, 0, 4, head);
                let cwd = clean(string(&r, "cwd")?);
                let place = ["direct", "-", &cwd, "direct"].map(String::from).to_vec();
                splice(&mut view, 7, 11, place);
                assign(&mut view, 14, &aid)?;
                assign(&mut view, 23, "0")?;
                assign(&mut view, 28, if action == "board" { "80" } else { "0" })?;
                rows.push(Row {
                    pane: aid,
                    live: r,
                    view: view.join("\t"),
                });
            }
        }
    }
    Ok((rows, records))
}

/// `projected_rows`: each row's columns with registry values filled in.
pub fn projected_rows(
    root: &Path,
    action: &str,
    projection: &str,
    panes: &mut dyn Panes,
    probe: &Probe,
    tmux_set: bool,
) -> Result<Vec<Vec<String>>> {
    let (rows, records) = registry_rows(root, action, projection, panes, probe, tmux_set)?;
    let mut out = Vec::new();
    for row in rows {
        let mut view: Vec<String> = row.view.split('\t').map(String::from).collect();
        if records.iter().any(|(k, _)| *k == row.pane) {
            let live = &row.live;
            for (idx, key) in COLUMNS {
                let fallback = match idx {
                    21 | 22 => "0",
                    0..15 => "-",
                    _ => "",
                };
                let value = match get(live, key) {
                    Some(v) if truthy(v) => as_str(Some(v)).ok_or(Error::Decline)?,
                    _ => fallback,
                };
                assign(&mut view, idx, value)?;
            }
            let kind = get(live, "kind");
            let agent = ["claude", "codex"].iter().any(|k| kind == Some(&text(k)));
            if address(live)?.starts_with("unix:") && agent {
                assign(&mut view, 22, "1")?;
            }
            if action == "board" {
                let pair = vec![
                    string(live, "role")?.into(),
                    string(live, "mission")?.into(),
                ];
                splice(&mut view, 29, 31, pair);
            }
        }
        out.push(view);
    }
    Ok(out)
}
