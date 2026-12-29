//! `list` fused with `render`: one process builds the picker rows.
//!
//! Replaces the bash `list_agents` pipeline: settings, client window and the
//! clock are read here, tmux is asked once for settings and the window, the
//! registry snapshot is the one `list-panes -a`, and git roots of plain
//! repositories are found without running git.
use crate::{
    cmd::{list, render::rows},
    fallback, trace,
    units::Outcome,
};

mod git;
use std::{
    env,
    ffi::{OsStr, OsString},
    io::{self, Write},
    os::unix::{
        ffi::{OsStrExt, OsStringExt},
        process::ExitStatusExt,
    },
    process::{Command, ExitCode, ExitStatus, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};
use ta_core::list::{rows::rows, timefmt::number};

/// Marks the window lines in the shared tmux reply. tmux escapes control
/// bytes in formats, and no option line can start with `=`.
const MARK: &str = "=tmux-agents-window=";

type Options = Vec<(Vec<u8>, Vec<u8>)>;

pub fn run(args: &[OsString]) -> Outcome {
    let [dir, projection, mode, scope, client] = args else {
        return None;
    };
    // Match awk on an early picker exit.
    // SAFETY: restoring the default disposition has no preconditions.
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    let (prefix, days, window) = match context(client) {
        Ok(found) => found,
        Err(code) => return Some(code),
    };
    let now = clock();
    let list_args = [
        dir.clone(),
        projection.clone(),
        prefix.clone(),
        window,
        scope.clone(),
        now.clone(),
        days,
    ];
    let (input, listed) = build(&list_args);
    let mut prefix = prefix.into_vec();
    prefix.push(b'-');
    let windows = scope == "all";
    let now = number(now.as_bytes());
    let records = rows(&input, &prefix, now, mode == "all", windows);
    let fields = env::var_os("TMUX_AGENTS_LIST_FIELDS").is_some_and(|v| v == "1");
    let output = rows::render(&records, windows, fields);
    trace::record("render", true);
    let mut stdout = io::stdout().lock();
    if let Err(err) = stdout.write_all(&output).and_then(|()| stdout.flush()) {
        eprintln!("tmux-agents-rs: render: {err}");
        return Some(ExitCode::from(2));
    }
    Some(listed)
}

/// The list rows and the status the list step ended with, as pipefail sees it.
fn build(args: &[OsString]) -> (Vec<u8>, ExitCode) {
    match list::build(args, &mut git::root) {
        Ok(rows) => {
            trace::record("list", true);
            (rows, ExitCode::SUCCESS)
        }
        Err(Some(code)) => {
            trace::record("list", true);
            (Vec::new(), code)
        }
        Err(None) => {
            trace::record("list", false);
            legacy(args)
        }
    }
}

/// The Python list, as the unit's own fallback runs it, with output captured.
fn legacy(args: &[OsString]) -> (Vec<u8>, ExitCode) {
    let result = Command::new("python3")
        .arg("-S")
        .arg(fallback::bin_dir().join("tmux_agents_list.py"))
        .args(args)
        .env_remove("TMUX_AGENTS_RUST_SCRIPT")
        .env_remove("TMUX_AGENTS_RUST_DIR")
        .env("TMUX_AGENTS_RUST_SKIP", "1")
        .stderr(Stdio::inherit())
        .output();
    match result {
        Ok(out) => (out.stdout, status(out.status)),
        Err(err) => {
            eprintln!("tmux-agents-rs: list: {err}");
            let missing = err.kind() == io::ErrorKind::NotFound;
            (Vec::new(), ExitCode::from(if missing { 127 } else { 126 }))
        }
    }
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
fn clock() -> OsString {
    if let Some(now) = env::var_os("TMUX_AGENTS_LIST_NOW") {
        if !now.is_empty() && now.as_bytes().iter().all(u8::is_ascii_digit) {
            return now;
        }
    }
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    secs.to_string().into()
}

/// A setting as `settings_get` reads it: its variable, else its option.
fn setting(var: &str, option: &[u8], options: &Options, default: &str) -> OsString {
    if let Some(value) = env::var_os(var).filter(|v| !v.is_empty()) {
        return value;
    }
    match options.iter().find(|(key, _)| key == option) {
        Some((_, value)) if !value.is_empty() => OsString::from_vec(value.clone()),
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
    let prefix_option = b"@tmux_agents_session_prefix";
    let prefix = setting("TMUX_AGENTS_PREFIX", prefix_option, &options, "agents");
    let days_option = b"@tmux_agents_resume_days";
    let days = setting("TMUX_AGENTS_RESUME_DAYS", days_option, &options, "7");
    Ok((prefix, days, window(client, lookup.is_empty(), &lines)))
}

/// One tmux call. Settings alone fail quietly, as `settings_load` does; a
/// failed window lookup ends the build as it ends the bash pipeline.
fn ask(args: &[OsString], lookup: bool) -> Result<(Options, Vec<Vec<u8>>), ExitCode> {
    let out = match Command::new("tmux").args(args).output() {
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
    let mut options = Vec::new();
    let mut lines = Vec::new();
    for line in out.stdout.split(|&b| b == b'\n') {
        match line.strip_prefix(MARK.as_bytes()) {
            Some(rest) => lines.push(rest.to_vec()),
            None => options.extend(option(line)),
        }
    }
    Ok((options, lines))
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

/// One `show-options -g` line through the `settings_load` Perl filter.
fn option(line: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let space = |b: &u8| matches!(b, b' ' | b'\t' | b'\r' | b'\x0b' | b'\x0c');
    let head = b"@tmux_agents_";
    let rest = line.strip_prefix(head)?;
    let name = rest.iter().position(space).unwrap_or(rest.len());
    let gap = rest[name..].iter().take_while(|b| space(b)).count();
    if name == 0 || gap == 0 {
        return None;
    }
    let key = line[..head.len() + name].to_vec();
    let mut value = &rest[name + gap..];
    if value == b"''" {
        value = b"";
    } else if value.len() >= 2 && value.starts_with(b"\"") && value.ends_with(b"\"") {
        value = &value[1..value.len() - 1];
    }
    Some((key, unescape(value)))
}

/// One escape at `value[0] == b'\\'`: the bytes it stands for and its length.
fn escape(value: &[u8]) -> Option<(Vec<u8>, usize)> {
    let octal = value
        .get(1..4)
        .filter(|d| d.iter().all(|b| (b'0'..=b'7').contains(b)));
    if let Some(digits) = octal {
        let code = digits.iter().fold(0u32, |n, d| n * 8 + u32::from(d - b'0'));
        // Perl prints a character above 255 as its UTF-8 bytes.
        let bytes = match u8::try_from(code) {
            Ok(byte) => vec![byte],
            Err(_) => char::from_u32(code).unwrap_or('?').to_string().into_bytes(),
        };
        return Some((bytes, 4));
    }
    let byte = match *value.get(1)? {
        b'n' => b'\n',
        b'r' => b'\r',
        b't' => b'\t',
        other => other,
    };
    Some((vec![byte], 2))
}

/// Perl's `s/\\([0-7]{3}|.)/.../ge` over bytes.
fn unescape(value: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(value.len());
    let mut i = 0;
    while i < value.len() {
        match (value[i], escape(&value[i..])) {
            (b'\\', Some((bytes, len))) => {
                out.extend(bytes);
                i += len;
            }
            (byte, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_parse_like_the_perl_filter() {
        let value = |line: &[u8]| option(line).map(|(_, v)| v);
        assert_eq!(
            option(b"@tmux_agents_resume_days 3"),
            Some((b"@tmux_agents_resume_days".to_vec(), b"3".to_vec()))
        );
        assert_eq!(value(b"@tmux_agents_x ''").unwrap(), b"");
        assert_eq!(value(b"@tmux_agents_x  \"a b\"").unwrap(), b"a b");
        assert_eq!(value(b"@tmux_agents_x a\\tb\\101\\\\").unwrap(), b"a\tbA\\");
        assert_eq!(value(b"@tmux_agents_x \\"), Some(b"\\".to_vec()));
        assert_eq!(value(b"@tmux_agents_x \\777"), Some("\u{1ff}".into()));
        assert_eq!(option(b"@tmux_agents_x"), None);
        assert_eq!(option(b"@tmux_agents_ x"), None);
        assert_eq!(option(b"status on"), None);
    }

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
