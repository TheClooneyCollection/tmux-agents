//! What `build_agent_command` reads and writes, against the launcher state,
//! and the lib.sh pane, name and identity helpers the launch calls (M151
//! T97d1, T97k). Without `TMUX`, bash's tmux would still find the default
//! server, so each helper then runs its lib.sh body as before.
use super::shell::{argv, die, run_status, Ctx, Res, PROGRAM};
use crate::adapters::{self, Real};
use crate::cmd::peers::Adapter;
use std::{
    borrow::Cow,
    ffi::{OsStr, OsString},
    io,
    os::unix::{ffi::OsStrExt, fs::PermissionsExt},
    path::{Path, PathBuf},
};
use ta_core::launch::LaunchHost;
use ta_store::identity;
use ta_tmux::{
    cmd::Tmux,
    lifecycle::{Hooks, RENAME_PROGRAM},
    options,
    panes::{self, Env, Error, Panes},
    prompt::{self, LiveProcesses},
};

pub struct Host<'a>(pub &'a Ctx);

impl LaunchHost for Host<'_> {
    fn env(&self, key: &str) -> Option<OsString> {
        self.0.var(key)
    }
    fn is_executable_file(&self, path: &Path) -> bool {
        path.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    fn sub_auto(&mut self) -> OsString {
        let mut settings = options::settings(None);
        let env = self.0.var("TMUX_AGENTS_SUB_AUTO");
        settings.get(env.as_deref(), "@tmux_agents_sub_auto", "on")
    }
    fn pane_agent_id(&mut self, pane: &OsStr) -> Option<OsString> {
        let (ok, id) = self.0.tmux(
            &argv("display-message -p -t", &[pane, OsStr::new("#{@agent_id}")]),
            true,
        );
        ok.then_some(id)
    }
    fn record_set(&mut self, id: &str, key: &str, value: &str) -> bool {
        adapters::record_set(id, key.as_bytes(), value.as_bytes()).is_ok()
    }
    fn read_file(&mut self, path: &Path) -> Option<Vec<u8>> {
        path.is_file().then(|| std::fs::read(path).ok()).flatten()
    }
    fn set_launch_hooks(&mut self, pane: &OsStr) -> bool {
        let args = argv(
            "set-option -p -t",
            &[pane, OsStr::new("@launch_hooks"), OsStr::new("1")],
        );
        self.0.tmux(&args, false).0
    }
}

pub(super) fn text(s: &OsStr) -> Cow<'_, str> {
    s.to_string_lossy()
}

/// A `die` prints `tmux-agents-start: MESSAGE`; every failure exits 1.
fn fail<T>(e: Error) -> Res<T> {
    match e {
        Error::Die(message) => die(message),
        Error::Fail => Err(1),
    }
}

/// An identity lock or migration error, printed as the helper fails.
fn io_fail(e: io::Error) -> Error {
    eprintln!("{e}");
    Error::Fail
}

/// The pane helpers' host, only made with `TMUX` set: option writes,
/// identities and lookups in Rust, the lookups as `tmux-peers` makes them.
pub(super) struct Lib<'a> {
    cx: &'a Ctx,
    tmux: &'a Tmux,
}

impl panes::Host for Lib<'_> {
    fn set(&mut self, pane: &str, option: &str, value: Option<&str>) -> panes::Result<()> {
        match value {
            Some(v) => adapters::agent_set(pane, &[option, v]),
            None => adapters::agent_unset_quiet(pane, &[option]),
        }
        .map_err(|_| Error::Fail)
    }
    fn get(&mut self, pane: &str, option: &str) -> String {
        Adapter(PROGRAM).get(pane, option)
    }
    /// `ensure_agent_ids || return 1; ensure_agent_id PANE >/dev/null || return 1`.
    fn ensure_id(&mut self, pane: &str) -> panes::Result<()> {
        let (dir, mut t) = (adapters::sessions_dir(), Real(self.tmux));
        identity::ensure_agent_ids(&mut t, &dir, None).map_err(io_fail)?;
        match identity::ensure_agent_id(&mut t, &dir, pane.as_bytes(), "", false) {
            Ok(Some(_)) => Ok(()),
            Ok(None) => Err(Error::Fail),
            Err(e) => Err(io_fail(e)),
        }
    }
    fn name_kind(&mut self, pane: &str) -> String {
        Adapter(PROGRAM).name_kind(pane)
    }
    fn name_by_id(&mut self, aid: &str) -> String {
        Adapter(PROGRAM).name_by_id(aid)
    }
    fn pause(&mut self) {
        Adapter(PROGRAM).pause();
    }
}

impl Hooks for Lib<'_> {
    fn sessions_dir(&self) -> PathBuf {
        adapters::sessions_dir()
    }
    fn save_work(&mut self, pane: &str) -> panes::Result<()> {
        adapters::save_work(pane).map_err(|_| Error::Fail)
    }
    fn registry_sync(&mut self) -> panes::Result<()> {
        adapters::registry_sync().map_err(|_| Error::Fail)
    }
    fn migrate_ids_locked(&mut self) -> panes::Result<()> {
        let dir = adapters::sessions_dir();
        identity::migrate_agent_ids_locked(&mut Real(self.tmux), &dir, None).map_err(io_fail)
    }
    fn ensure_id_locked(&mut self, pane: &str) -> panes::Result<String> {
        ensure_id_locked(self.tmux, pane).ok_or(Error::Fail)
    }
    fn record_set(&mut self, aid: &str, key: &str, value: &str) -> panes::Result<()> {
        adapters::record_set(aid, key.as_bytes(), value.as_bytes()).map_err(|_| Error::Fail)
    }
    /// `"$here/tmux-ask" --system-notice PANE TEXT`.
    fn notice(&mut self, pane: &str, text: &str) -> panes::Result<()> {
        let mut ask = self.cx.command(self.cx.here.join("tmux-ask"));
        match run_status(ask.args(["--system-notice", pane, text])) {
            0 => Ok(()),
            _ => Err(Error::Fail),
        }
    }
    /// `codex_home_for KIND` against the launcher's `$codex_homes`.
    fn codex_home(&mut self, kind: &str) -> bool {
        ta_core::codex_homes::home_for(&self.cx.codex_homes, OsStr::new(kind)).is_some()
    }
}

/// `_ensure_agent_id_locked PANE` under a held identity lock: the pane's
/// ID, drawn new unless it has a valid one; `None` where bash returns 1.
fn ensure_id_locked(tmux: &Tmux, pane: &str) -> Option<String> {
    let mut t = Real(tmux);
    let run = |t: &mut Real, args: &[&str], quiet| {
        let args: Vec<&[u8]> = args.iter().map(|a| a.as_bytes()).collect();
        identity::Tmux::run(t, &args, quiet)
            .ok()
            .filter(|(ok, _)| *ok)
    };
    let (_, panes) = run(&mut t, &["list-panes", "-a", "-F", "#{pane_id}"], false)?;
    panes
        .split(|&b| b == b'\n')
        .any(|p| p == pane.as_bytes())
        .then_some(())?;
    let shell = run(
        &mut t,
        &["show-option", "-pqv", "-t", pane, "@shell"],
        false,
    );
    (shell.map(|(_, out)| out) != Some(b"1\n".to_vec())).then_some(())?;
    let (ok, aid) = identity::pane_agent_id(&mut t, pane.as_bytes());
    let mut aid = String::from_utf8_lossy(&aid).into_owned();
    if !ok {
        return None;
    }
    if !ta_core::ids::valid_agent_id(&aid) {
        aid = identity::new_agent_id(&mut t, &adapters::sessions_dir()).ok()?;
    }
    run(
        &mut t,
        &["set-option", "-p", "-t", pane, "@agent_id", &aid],
        false,
    )?;
    Some(aid)
}

/// The environment `self_pane` and its checks read, as bash sees it now.
fn env(cx: &Ctx) -> Env {
    let var = |k: &str| {
        cx.var(k)
            .map_or_else(String::new, |v| text(&v).into_owned())
    };
    Env {
        program: PROGRAM.into(),
        from_pane: var("FROM_PANE"),
        tmux_pane: var("TMUX_PANE"),
        tmux: var("TMUX"),
        agents_id: var("TMUX_AGENTS_ID"),
        pinned: var("TMUX_AGENTS_PINNED"),
        claudecode: var("CLAUDECODE"),
        codex_thread_id: var("CODEX_THREAD_ID"),
        home: var("HOME"),
    }
}

/// The server bash's `tmux` reaches: `TMUX`'s, else the default one.
/// Always `Some`; the `None` arms keep the bash fallbacks until T97p.
fn server() -> Option<Tmux> {
    Some(Tmux::from_env_or_plain())
}

/// `f` on this server's panes.
pub(super) fn panes<T>(
    cx: &Ctx,
    f: impl FnOnce(&mut Panes<Lib>) -> panes::Result<T>,
) -> Option<Res<T>> {
    let tmux = server()?;
    let lib = Lib { cx, tmux: &tmux };
    let mut p = Panes::new(&tmux, lib, env(cx));
    Some(f(&mut p).or_else(fail))
}

/// `self_pane locator`.
pub fn self_pane(cx: &Ctx) -> Res<OsString> {
    match panes(cx, |p| p.self_pane("locator")) {
        Some(pane) => pane.map(OsString::from),
        None => cx.lib_line("self_pane locator", &[]),
    }
}

/// `set_name PANE NAME`.
pub fn set_name(cx: &Ctx, pane: &OsStr, name: &OsStr) -> Res<()> {
    let set = |p: &mut Panes<Lib>| p.set_name(&text(pane), &text(name));
    panes(cx, set).unwrap_or_else(|| cx.call(r#"set_name "$1" "$2""#, &[pane, name]))
}

/// `rename_agent PANE NAME`: a `die` under the rename lock prints as `rename`.
pub fn rename(cx: &Ctx, pane: &OsStr, name: &OsStr) -> Res<()> {
    let run = |p: &mut Panes<Lib>| match p.rename_agent(&text(pane), &text(name)) {
        Err(Error::Die(message)) => {
            eprintln!("{RENAME_PROGRAM}: {message}");
            Err(Error::Fail)
        }
        done => done,
    };
    panes(cx, run).unwrap_or_else(|| cx.call(r#"rename_agent "$1" "$2""#, &[pane, name]))
}

/// `clear_agent PANE [1]`.
pub fn clear(cx: &Ctx, pane: &OsStr, keep_connections: bool) -> Res<()> {
    let run = |p: &mut Panes<Lib>| p.clear_agent(&text(pane), keep_connections);
    panes(cx, run).unwrap_or_else(|| match keep_connections {
        true => cx.call(r#"clear_agent "$1" 1"#, &[pane]),
        false => cx.call(r#"clear_agent "$1""#, &[pane]),
    })
}

/// `registry sync; refresh_labels`.
pub fn sync_labels(cx: &Ctx) -> Res<()> {
    if server().is_none() {
        return cx.call("registry sync; refresh_labels", &[]);
    }
    adapters::registry_sync()?;
    panes(cx, |p| p.refresh_labels(true)).unwrap_or(Err(1))
}

/// `print_top_level_resume_hint KIND NAME SID ROLE`, newline included.
pub fn resume_hint(cx: &Ctx, args: [&OsStr; 4]) -> Res<Vec<u8>> {
    let [kind, name, sid, role] = args.map(text);
    let hint = |p: &mut Panes<Lib>| Ok(p.top_level_resume_hint(&kind, &name, &sid, &role));
    match panes(cx, hint) {
        Some(hint) => hint.map(|h| h.unwrap_or_default().into_bytes()),
        None => cx.lib(r#"print_top_level_resume_hint "$1" "$2" "$3" "$4""#, &args),
    }
}

/// `pane_agent_command PANE --detect >/dev/null`: its exit status.
pub fn detect(cx: &Ctx, pane: &OsStr) -> i32 {
    let Some(tmux) = server() else {
        return match cx.lib(r#"pane_agent_command "$1" --detect >/dev/null"#, &[pane]) {
            Ok(_) => 0,
            Err(code) => i32::from(code),
        };
    };
    let mut processes = LiveProcesses {
        record_kind: |_: &str| String::new(),
        codex_homes: || options::codex_homes(None, &mut options::settings(None)),
    };
    prompt::pane_agent_command(&tmux, pane, true, &mut processes).map_or_else(|code| code, |_| 0)
}

/// `_agent_work PANE ACTION VALUE ""`, the Rust unit unless it declines.
fn work(cx: &Ctx, pane: &OsStr, action: &str, value: &str) -> Res<()> {
    let args: [&OsStr; 4] = [pane, action.as_ref(), value.as_ref(), "".as_ref()];
    match adapters::work_unit(&args) {
        Some(done) => done.map_err(|_| 1),
        None => cx.call(r#"_agent_work "$@""#, &args),
    }
}

/// `agent_start_work PANE STATE`.
pub fn start_work(cx: &Ctx, pane: &OsStr, state: &str) -> Res<()> {
    work(cx, pane, "spawn", state)
}

/// `ensure_agent_ids; migrate_turn_state` under `set -e`.
pub fn migrate(cx: &Ctx) -> Res<()> {
    let Some(tmux) = server() else {
        return cx.call("ensure_agent_ids; migrate_turn_state", &[]);
    };
    let (dir, mut t) = (adapters::sessions_dir(), Real(&tmux));
    let done = identity::ensure_agent_ids(&mut t, &dir, None).and_then(|()| {
        let mut set_state = |pane: &[u8], state: &str| {
            let _ = work(cx, OsStr::from_bytes(pane), "state", state);
        };
        identity::migrate_turn_state(&mut t, &dir, &mut set_state)
    });
    done.map_err(|e| {
        eprintln!("{e}");
        1
    })
}

/// `new_agent_id`; `None` when no ID could be drawn.
pub fn new_id(cx: &Ctx) -> Option<OsString> {
    let Some(tmux) = server() else {
        return cx.lib_line("new_agent_id", &[]).ok();
    };
    let id = identity::new_agent_id(&mut Real(&tmux), &adapters::sessions_dir()).ok()?;
    Some(id.into())
}

/// `ensure_agent_id PANE ID >/dev/null` succeeds.
pub fn claim_id(cx: &Ctx, pane: &OsStr, id: &OsStr) -> bool {
    let Some(tmux) = server() else {
        return cx
            .lib(r#"ensure_agent_id "$1" "$2" >/dev/null"#, &[pane, id])
            .is_ok();
    };
    let (dir, mut t) = (adapters::sessions_dir(), Real(&tmux));
    match identity::ensure_agent_id(&mut t, &dir, pane.as_bytes(), &text(id), false) {
        Ok(found) => found.is_some(),
        Err(e) => {
            io_fail(e);
            false
        }
    }
}
