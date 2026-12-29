//! The tmux side of `bin/tmux-spawn`'s create path: `open_window`,
//! `open_split`, the private launch environment both forward, `adopt`'s
//! pane options and the split gate.
//!
//! Every tmux call keeps bash's argv. A failing `tmux set-option` stops the
//! spawn under `set -e`, so setters return tmux's exit status as `Err`.

use crate::cmd::Tmux;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::process::Stdio;
use ta_core::roles::ENV_ROLES;

/// A failed tmux command's exit status, as `set -e` would exit with it.
pub type Status = u8;

/// What a new pane is started with, besides its place.
pub struct Launch<'a> {
    pub dir: &'a OsStr,
    /// The quoted `tmux-spawn --run ...` command string.
    pub command: &'a OsStr,
    /// `TMUX_SPAWN_SUB_EXIT`: `keep` for hidden windows, the setting for splits.
    pub sub_exit: &'a str,
    pub depth: &'a str,
    pub codex_homes: &'a OsStr,
    /// The caller's `PATH`, forwarded only for agents without a full adapter.
    pub path: Option<&'a OsStr>,
}

fn pair(key: &str, value: &[u8]) -> [OsString; 2] {
    let mut v = format!("{key}=").into_bytes();
    v.extend_from_slice(value);
    ["-e".into(), OsString::from_vec(v)]
}

/// The `-e KEY=VALUE` arguments in bash order. `var` reads the caller's
/// environment: chain overrides as `${!key:-}` and `${!key+x}`, then
/// `TMUX_SPAWN_BIN` and `TMUX_AGENTS_SUB_AUTO` when non-empty.
pub fn launch_env(l: &Launch, var: impl Fn(&str) -> Option<OsString>) -> Vec<OsString> {
    let mut e = Vec::new();
    e.extend(pair("TMUX_SPAWN_SUB_EXIT", l.sub_exit.as_bytes()));
    e.extend(pair("TMUX_SPAWN_DEPTH", l.depth.as_bytes()));
    e.extend(pair("TMUX_SPAWN_CODEX_HOMES", l.codex_homes.as_bytes()));
    if let Some(path) = l.path {
        e.extend(pair("TMUX_SPAWN_PATH", path.as_bytes()));
    }
    for role in ENV_ROLES {
        for key in [format!("CHAIN_{role}"), format!("CHAIN_{role}_ARGS")] {
            let value = var(&format!("TMUX_AGENTS_{key}"));
            let text = value.as_deref().map_or(&[][..], OsStr::as_bytes);
            e.extend(pair(&format!("TMUX_SPAWN_{key}"), text));
            if key.ends_with("_ARGS") {
                let present: &[u8] = if value.is_some() { b"x" } else { b"" };
                e.extend(pair(&format!("TMUX_SPAWN_{key}_PRESENT"), present));
            }
        }
    }
    let set = |key: &str| var(key).filter(|v| !v.is_empty());
    if let Some(bin) = set("TMUX_SPAWN_BIN") {
        e.extend(pair("TMUX_SPAWN_LAUNCH_BIN", bin.as_bytes()));
    }
    if let Some(auto) = set("TMUX_AGENTS_SUB_AUTO") {
        e.extend(pair("TMUX_SPAWN_AUTO", auto.as_bytes()));
    }
    e
}

/// `$(tmux ...)` with tmux's stderr on ours: the trimmed stdout on success.
fn capture(tmux: &Tmux, args: &[OsString]) -> Option<String> {
    let mut cmd = tmux.command();
    let out = cmd.args(args).stderr(Stdio::inherit()).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Some(text.trim_end_matches('\n').to_owned())
}

fn words(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}

/// The tail every pane-creating command shares: `-c DIR`, the environment,
/// `-P -F '#{pane_id}'` and the command string.
fn tail(mut args: Vec<OsString>, l: &Launch, env: Vec<OsString>) -> Vec<OsString> {
    args.extend(["-c".into(), l.dir.into()]);
    args.extend(env);
    args.extend(words(&["-P", "-F", "#{pane_id}"]));
    args.push(l.command.into());
    args
}

/// `open_window`: a detached window in `session`, creating the session when
/// it is missing. The new pane id, or `None` when tmux failed.
pub fn open_window(
    tmux: &Tmux,
    session: &str,
    name: &str,
    l: &Launch,
    env: Vec<OsString>,
) -> Option<String> {
    let exact = format!("={session}");
    let mut probe = tmux.command();
    let probe = probe.args(["has-session", "-t", &exact]);
    let exists = probe.stderr(Stdio::null()).stdout(Stdio::null()).status();
    let head = match exists.is_ok_and(|s| s.success()) {
        true => words(&["new-window", "-d", "-t", &format!("{exact}:"), "-n", name]),
        false => words(&["new-session", "-d", "-s", session, "-n", name]),
    };
    capture(tmux, &tail(head, l, env))
}

/// `open_split`: split `target` without moving focus. `below` is `--below`.
pub fn open_split(
    tmux: &Tmux,
    target: &str,
    below: bool,
    size: &OsStr,
    l: &Launch,
    env: Vec<OsString>,
) -> Option<String> {
    let direction = if below { "-v" } else { "-h" };
    let mut head = words(&["split-window", "-d", direction, "-l"]);
    head.push(size.into());
    head.extend(words(&["-t", target]));
    capture(tmux, &tail(head, l, env))
}

/// One `tmux set-option`, its status as `set -e` sees it.
pub fn set_option(tmux: &Tmux, args: &[&OsStr]) -> Result<(), Status> {
    let mut cmd = tmux.command();
    let status = cmd
        .arg("set-option")
        .args(args)
        .stdin(Stdio::null())
        .status();
    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(s.code().map_or(1, |c| c as u8)),
        Err(_) => Err(127),
    }
}

/// `tmux set-option -p -t PANE KEY VALUE`.
pub fn set_pane(tmux: &Tmux, pane: &str, key: &str, value: &OsStr) -> Result<(), Status> {
    let args: [&OsStr; 5] = [
        "-p".as_ref(),
        "-t".as_ref(),
        pane.as_ref(),
        key.as_ref(),
        value,
    ];
    set_option(tmux, &args)
}

/// `adopt`'s own options, before naming: keep a hidden or kept pane's
/// transcript, stop hidden windows renaming themselves, mark membership.
pub fn adopt_options(
    tmux: &Tmux,
    pane: &str,
    split: bool,
    shell_exit: bool,
    member: bool,
) -> Result<(), Status> {
    let remain = if split && shell_exit { "off" } else { "on" };
    set_pane(tmux, pane, "remain-on-exit", remain.as_ref())?;
    if !split {
        let args: [&OsStr; 5] = [
            "-w".as_ref(),
            "-t".as_ref(),
            pane.as_ref(),
            "automatic-rename".as_ref(),
            "off".as_ref(),
        ];
        set_option(tmux, &args)?;
    }
    set_pane(
        tmux,
        pane,
        "@member",
        if member { "1" } else { "0" }.as_ref(),
    )
}

/// `$(tmux show-options -pqv -t PANE KEY)`, empty on any failure.
pub fn show(tmux: &Tmux, pane: &str, key: &str) -> String {
    let args = words(&["show-options", "-pqv", "-t", pane, key]);
    let mut cmd = tmux.command();
    let out = cmd.args(args).stderr(Stdio::null()).output();
    out.map(|o| {
        String::from_utf8_lossy(&o.stdout)
            .trim_end_matches('\n')
            .to_owned()
    })
    .unwrap_or_default()
}

/// `$(tmux display-message -p -t PANE FORMAT)`, tmux's stderr on ours.
pub fn display(tmux: &Tmux, pane: &str, format: &str) -> Option<String> {
    capture(tmux, &words(&["display-message", "-p", "-t", pane, format]))
}

/// `tmux wait-for -S GATE`: release the child waiting in `--run`.
pub fn release(tmux: &Tmux, gate: &str) -> Result<(), Status> {
    let mut cmd = tmux.command();
    match cmd.args(["wait-for", "-S", gate]).status() {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(s.code().map_or(1, |c| c as u8)),
        Err(_) => Err(127),
    }
}

/// The exit trap: `tmux kill-pane -t PANE 2>/dev/null || true`.
pub fn kill(tmux: &Tmux, pane: &str) {
    let mut cmd = tmux.command();
    let cmd = cmd.args(["kill-pane", "-t", pane]).stderr(Stdio::null());
    let _ = cmd.stdout(Stdio::null()).status();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(env: &[OsString]) -> Vec<String> {
        env.iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn launch_env_matches_open_window_order() {
        let l = Launch {
            dir: "/p".as_ref(),
            command: " 'x'".as_ref(),
            sub_exit: "keep",
            depth: "2",
            codex_homes: "work=/w".as_ref(),
            path: Some("/bin".as_ref()),
        };
        let env = launch_env(&l, |k| match k {
            "TMUX_AGENTS_CHAIN_WORKER" => Some("codex".into()),
            "TMUX_AGENTS_CHAIN_MAIN_ARGS" => Some("".into()),
            "TMUX_SPAWN_BIN" => Some("/stub".into()),
            "TMUX_AGENTS_SUB_AUTO" => Some("".into()),
            _ => None,
        });
        let env = text(&env);
        let values: Vec<&str> = env.iter().skip(1).step_by(2).map(String::as_str).collect();
        assert_eq!(
            values[..4],
            [
                "TMUX_SPAWN_SUB_EXIT=keep",
                "TMUX_SPAWN_DEPTH=2",
                "TMUX_SPAWN_CODEX_HOMES=work=/w",
                "TMUX_SPAWN_PATH=/bin"
            ]
        );
        assert_eq!(
            values[4..7],
            [
                "TMUX_SPAWN_CHAIN_MAIN=",
                "TMUX_SPAWN_CHAIN_MAIN_ARGS=",
                "TMUX_SPAWN_CHAIN_MAIN_ARGS_PRESENT=x"
            ]
        );
        assert!(values.contains(&"TMUX_SPAWN_CHAIN_WORKER=codex"));
        assert!(values.contains(&"TMUX_SPAWN_CHAIN_WORKER_ARGS_PRESENT="));
        assert_eq!(values.last(), Some(&"TMUX_SPAWN_LAUNCH_BIN=/stub"));
        assert_eq!(values.len(), 4 + 7 * 3 + 1);
        assert!(env.iter().step_by(2).all(|f| f == "-e"));
    }
}
