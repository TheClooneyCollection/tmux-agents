//! `list` fused with `render`: the picker rows, built in process.
//!
//! Replaces the bash `list_agents` pipeline: settings, client window and the
//! clock are read here, tmux is asked once for settings and the window, the
//! registry snapshot is the one `list-panes -a`, and git roots of plain
//! repositories are found without running git.
use crate::cmd::{list, render::rows};

mod git;
use std::{
    env,
    ffi::{OsStr, OsString},
    io::{self, Write},
    os::unix::{
        ffi::{OsStrExt, OsStringExt},
        process::ExitStatusExt,
    },
    process::{ExitCode, ExitStatus},
    time::{SystemTime, UNIX_EPOCH},
};
use ta_core::list::{graph::Snapshot, rows::rows};

/// Marks the window lines in the shared tmux reply. tmux escapes control
/// bytes in formats, and no option line can start with `=`.
const MARK: &str = "=tmux-agents-window=";

type Options = Vec<(OsString, OsString)>;

/// The picker rows for `tmux-agents --list`: the registry snapshot under
/// `dir`, rendered for `mode` and `scope` in `client`'s window, and the
/// status the list step ended with. `Err` is a failed settings read.
pub fn picker_rows(
    dir: &OsStr,
    projection: &str,
    mode: &str,
    scope: &str,
    client: &OsStr,
) -> Result<(Vec<u8>, ExitCode), ExitCode> {
    let (prefix, days, window) = context(client)?;
    let days = days.to_str().and_then(|d| d.trim().parse().ok());
    let Some(days) = days else {
        eprintln!("tmux-agents-rs: list: invalid input");
        return Ok((Vec::new(), ExitCode::from(2)));
    };
    let req = list::Request {
        dir,
        projection,
        prefix: prefix.as_bytes(),
        target: window.as_bytes(),
        all: scope == "all",
        now: clock(),
        days,
    };
    let fields = env::var_os("TMUX_AGENTS_LIST_FIELDS").is_some_and(|v| v == "1");
    let hidden = [prefix.as_bytes(), b"-"].concat();
    let render = |snap: &Snapshot| {
        let records = rows(snap, &hidden, req.now, mode == "all", req.all);
        rows::render(&records, req.all, fields)
    };
    Ok(match list::build(&req, &mut git::root, render) {
        Ok(rows) => (rows, ExitCode::SUCCESS),
        Err(Some(code)) => (Vec::new(), code),
        Err(None) => {
            eprintln!("tmux-agents-rs: list: invalid input");
            (Vec::new(), ExitCode::from(2))
        }
    })
}

/// The status bash reports for a finished child.
fn status(status: ExitStatus) -> ExitCode {
    match (status.code(), status.signal()) {
        (Some(0), _) => ExitCode::SUCCESS,
        (Some(code), _) => ExitCode::from(code as u8),
        (None, Some(signal)) => ExitCode::from((128 + signal) as u8),
        (None, None) => ExitCode::FAILURE,
    }
}

/// `date +%s`. `TMUX_AGENTS_LIST_NOW` pins it, for suites that pin `date`.
fn clock() -> i64 {
    let pinned = env::var("TMUX_AGENTS_LIST_NOW")
        .ok()
        .and_then(|n| n.parse().ok());
    pinned.unwrap_or_else(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64)
    })
}

/// A setting as `settings_get` reads it: its variable, else its option.
fn setting(var: &str, option: &str, options: &Options, default: &str) -> OsString {
    if let Some(value) = env::var_os(var).filter(|v| !v.is_empty()) {
        return value;
    }
    match options.iter().find(|(key, _)| key == option) {
        Some((_, value)) if !value.is_empty() => value.clone(),
        _ => default.into(),
    }
}

fn unset(var: &str) -> bool {
    env::var_os(var).is_none_or(|v| v.is_empty())
}

/// The tmux command sequence for the settings and the window lookup.
fn query(settings: bool, lookup: &[&str]) -> Vec<OsString> {
    let mut args: Vec<OsString> = Vec::new();
    if settings {
        args.extend(["show-options".into(), "-g".into()]);
    }
    if let [command, flag, format] = lookup {
        if settings {
            args.push(";".into());
        }
        args.extend([command, flag].map(OsString::from));
        args.push(format!("{MARK}{format}").into());
    }
    args
}

/// The session prefix, resume days and target window `list_agents` passes on.
fn context(client: &OsStr) -> Result<(OsString, OsString, OsString), ExitCode> {
    let settings = unset("TMUX_AGENTS_PREFIX") || unset("TMUX_AGENTS_RESUME_DAYS");
    let lookup: &[&str] = if !client.is_empty() {
        &["list-clients", "-F", "#{client_name}\t#{window_id}"]
    } else if unset("TMUX_PANE") {
        &["display-message", "-p", "#{window_id}"]
    } else {
        &[]
    };
    let args = query(settings, lookup);
    let (options, lines) = if args.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        ask(&args, !lookup.is_empty())?
    };
    let prefix_option = "@tmux_agents_session_prefix";
    let prefix = setting("TMUX_AGENTS_PREFIX", prefix_option, &options, "agents");
    let days_option = "@tmux_agents_resume_days";
    let days = setting("TMUX_AGENTS_RESUME_DAYS", days_option, &options, "7");
    Ok((prefix, days, window(client, lookup.is_empty(), &lines)))
}

/// One tmux call. Settings alone fail quietly, as `settings_load` does; a
/// failed window lookup ends the build as it ends the bash pipeline.
fn ask(args: &[OsString], lookup: bool) -> Result<(Options, Vec<Vec<u8>>), ExitCode> {
    let out = match ta_tmux::cmd::command().args(args).output() {
        Ok(out) => out,
        Err(_) if !lookup => return Ok((Vec::new(), Vec::new())),
        Err(err) => {
            eprintln!("tmux-agents-rs: tmux: {err}");
            return Err(ExitCode::from(127));
        }
    };
    if lookup && !out.status.success() {
        let _ = io::stderr().write_all(&out.stderr);
        return Err(status(out.status));
    }
    let mut settings = Vec::new();
    let mut lines = Vec::new();
    for line in out.stdout.split_inclusive(|&b| b == b'\n') {
        match line.strip_prefix(MARK.as_bytes()) {
            Some(rest) => lines.push(rest.strip_suffix(b"\n").unwrap_or(rest).to_vec()),
            None => settings.extend_from_slice(line),
        }
    }
    Ok((ta_core::settings::decode(&settings), lines))
}

/// `IFS=$tab read -r c w`: edge tabs trimmed, split at the first run of tabs.
fn fields(line: &[u8]) -> (&[u8], &[u8]) {
    let tab = |b: &u8| *b == b'\t';
    let start = line.iter().position(|b| !tab(b)).unwrap_or(line.len());
    let end = line.iter().rposition(|b| !tab(b)).map_or(start, |i| i + 1);
    let line = &line[start..end];
    let cut = line.iter().position(tab).unwrap_or(line.len());
    let rest = &line[cut..];
    let skip = rest.iter().position(|b| !tab(b)).unwrap_or(rest.len());
    (&line[..cut], &rest[skip..])
}

/// The window `list_agents` targets: the client's, the current one, or none.
fn window(client: &OsStr, none: bool, lines: &[Vec<u8>]) -> OsString {
    if none {
        return OsString::new();
    }
    if client.is_empty() {
        // `$(...)` keeps the one line without its newline.
        return OsString::from_vec(lines.first().cloned().unwrap_or_default());
    }
    for line in lines {
        let (name, window) = fields(line);
        if name == client.as_bytes() {
            return OsString::from_vec(window.to_vec());
        }
    }
    "missing-client".into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_window_follows_read() {
        let lines = [b"other\t@1".to_vec(), b"\tme\t\t@2\t".to_vec()];
        assert_eq!(window(OsStr::new("me"), false, &lines), "@2");
        assert_eq!(window(OsStr::new("gone"), false, &lines), "missing-client");
        assert_eq!(window(OsStr::new(""), false, &[b"@7".to_vec()]), "@7");
        assert_eq!(window(OsStr::new(""), true, &[]), "");
    }

    #[test]
    fn query_joins_commands() {
        let lookup = ["list-clients", "-F", "f"];
        let args = query(true, &lookup);
        assert_eq!(args[..4], ["show-options", "-g", ";", "list-clients"]);
        assert!(query(false, &[]).is_empty());
        assert_eq!(query(true, &[]), ["show-options", "-g"]);
    }
}
