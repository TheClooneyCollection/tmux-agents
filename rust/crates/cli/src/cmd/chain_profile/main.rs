//! The caller checks of `chain-profile use` (M151 T97e4): which pane asks
//! and whether it is a live root main. Inside tmux they run here; outside
//! tmux bash's plain `tmux` reaches the default server, which
//! `ta_tmux::cmd::Tmux` cannot name, so the lib.sh bodies still run there.
use super::{helper, trusted};
use crate::adapters::Native;
use std::{
    env,
    ffi::{OsStr, OsString},
    os::unix::ffi::OsStrExt,
    process::Stdio,
};
use ta_tmux::{
    cmd::Tmux,
    panes::{Env, Error, Panes},
};

const PROGRAM: &str = "tmux-agents-chain-profile";
const LIVE: &str = "#{@agent}\t#{pane_dead}\t#{@shell}\t#{@parent}\t#{@role}";

/// A lib.sh `die` message, or nothing for a silent failure.
fn message(e: Error) -> String {
    match e {
        Error::Die(m) => m,
        Error::Fail => String::new(),
    }
}

/// The server bash's `tmux` reaches: `TMUX`'s, else the default one.
/// Always `Some`; the `None` arms keep the bash fallbacks until T97p.
fn server() -> Option<Tmux> {
    Some(Tmux::from_env_or_plain())
}

/// The pane `--from MAIN` (or this pane) names.
fn caller_pane(from: &OsStr) -> Result<OsString, String> {
    let Some(tmux) = server() else {
        let body = r#"
FROM_PANE=$1
[ -n "$FROM_PANE" ] || require_trusted_pane MAIN
require_tmux
case "$FROM_PANE" in ''|%*) ;; *) [ -n "$(find_pane "$FROM_PANE")" ] || die "no agent named '$FROM_PANE'" ;; esac
self_pane"#;
        let out = helper("chain-profile", body, &[from])?;
        return Ok(OsStr::from_bytes(out.strip_suffix(b"\n").unwrap_or(&out)).to_owned());
    };
    let from = from.to_string_lossy();
    let mut p = Panes::new(&tmux, Native(PROGRAM), Env::from_env(PROGRAM, &from));
    if from.is_empty() {
        p.require_trusted_pane("MAIN").map_err(message)?;
    }
    tmux.require_tmux()?;
    if !from.is_empty() && !from.starts_with('%') && p.find_pane(&from).is_empty() {
        return Err(format!("no agent named '{from}'"));
    }
    p.self_pane("").map(OsString::from).map_err(message)
}

pub(super) fn caller(from: &OsStr) -> Result<OsString, String> {
    let pane = caller_pane(from)?;
    if trusted(&Tmux::from_env_or_plain()).is_some()
        && env::var_os("TMUX_PANE").as_deref() != Some(&pane)
    {
        return Err("can only switch your own root main".into());
    }
    Ok(pane)
}

/// `pane_alive PANE || die ...` then the pane's role fields.
fn live(pane: &OsStr) -> Result<Vec<u8>, String> {
    let Some(t) = server() else {
        let body = r#"
pane=$1
pane_alive "$pane" || die 'requires a live named root main'
tmux display-message -p -t "$pane" "$2"
"#;
        return helper("chain-profile", body, &[pane, OsStr::new(LIVE)]);
    };
    let mut list = t.command();
    list.args(["list-panes", "-a", "-F", "#{pane_id}"]);
    let panes = list.stdin(Stdio::null()).stderr(Stdio::inherit()).output();
    let panes = panes.map(|o| o.stdout).unwrap_or_default();
    if !panes.split(|&b| b == b'\n').any(|p| p == pane.as_bytes()) {
        return Err("requires a live named root main".into());
    }
    let mut show = t.command();
    show.args(["display-message", "-p", "-t"])
        .arg(pane)
        .arg(LIVE);
    let out = show.stdin(Stdio::null()).stderr(Stdio::inherit()).output();
    match out {
        Ok(out) if out.status.success() => Ok(out.stdout),
        _ => Err(String::new()),
    }
}

pub(super) fn check_main(pane: &OsStr) -> Result<(), String> {
    let live = live(pane)?;
    let live = live.strip_suffix(b"\n").unwrap_or(&live);
    let fields: Vec<_> = live.split(|b| *b == b'\t').collect();
    if fields.len() != 5 || fields[0].is_empty() {
        return Err("requires a live named root main".into());
    }
    if fields[1] == b"1" {
        return Err("requires a live root main".into());
    }
    if fields[2] == b"1" {
        let name = String::from_utf8_lossy(fields[0]);
        return Err(format!("{name} is a shell, not an agent"));
    }
    if !fields[3].is_empty() {
        return Err("only a root main can switch profiles".into());
    }
    if fields[4] != b"main" {
        return Err("requires explicit role main".into());
    }
    Ok(())
}
