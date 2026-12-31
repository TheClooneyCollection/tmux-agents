//! Production dependencies for commands that return their output to the caller.
use super::{native, Native};
use crate::units::Outcome;
use std::{
    ffi::OsString,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    time::SystemTime,
};
use ta_tmux::{
    cmd,
    panes::{Env, Error, Host, Panes, Result},
    ports::*,
};

pub(crate) fn wrapper() -> bool {
    std::env::var_os("TMUX_AGENTS_SOCK").is_some_and(|s| !s.is_empty())
}
pub(crate) fn shell(tmux: &cmd::Tmux, p: &str) -> bool {
    tmux.run(&["show-option", "-pqv", "-t", p, "@shell"])
        .is_ok_and(|o| o.stdout == b"1\n")
}

struct System;
struct Session<'a>(Panes<'a, Native>);

pub fn with_ports<T>(host: Native, from: &str, run: impl FnOnce(&mut Ports) -> T) -> T {
    let tmux = cmd::Tmux::from_env_or_plain();
    let env = Env::from_env(host.0, from);
    let mut session = Session(Panes::new(&tmux, host, env));
    run(&mut Ports {
        tmux: &mut session,
        fs: &System,
        proc: &System,
        git: &System,
        clock: &System,
        env: &System,
    })
}
pub fn finish(host: Native, result: Result<Output>) -> Outcome {
    match result {
        Err(e) => host.finish(Err(e)),
        Ok(out) => io::stdout()
            .lock()
            .write_all(&out.stdout)
            .ok()
            .map_or(Some(ExitCode::FAILURE), |_| Some(ExitCode::from(out.code))),
    }
}

impl Tmux for Session<'_> {
    fn require(&self) -> Result<()> {
        self.0.tmux.require_tmux().map_err(Error::Die)
    }
    fn refresh(&mut self) -> Result<()> {
        self.0.refresh_labels(true)
    }
    fn identify(&mut self, mode: &str) -> Result<String> {
        native::ensure_ids(self.0.tmux).map_err(|_| Error::Fail)?;
        self.0.self_pane(mode)
    }
    fn trusted(&self) -> bool {
        self.0.trusted_pane()
    }
    fn require_trusted(&self) -> Result<()> {
        self.0.require_trusted_pane("")
    }
    fn name(&self, p: &str) -> String {
        self.0.pane_name(p)
    }
    fn auto_name(&mut self, p: &str) -> Result<String> {
        self.0.auto_name(p, false)
    }
    fn id(&self, p: &str) -> String {
        self.0.pane_agent_id(p)
    }
    fn command(&self, p: &str) -> String {
        native::agent_command(self.0.tmux, p)
    }
    fn location(&self, p: &str) -> String {
        self.0.pane_location(p)
    }
    fn peers(&mut self, p: &str) -> Vec<String> {
        self.0.get_peers(p)
    }
    fn closed(&self, p: &str) -> String {
        self.0.closed_names(p)
    }
    fn name_by_id(&mut self, id: &str) -> String {
        self.0.host.name_by_id(id)
    }
    fn wrapper_peers(&self, args: &[&str]) -> Result<String> {
        let mut argv = vec!["wrapper-peers"];
        argv.extend_from_slice(args);
        native::core(&argv)
            .unwrap_or(Err(()))
            .map_err(|()| Error::Fail)
    }
    fn wrapped(&self, target: &str) -> bool {
        matches!(native::core(&["wrapped", "", target]), Some(Ok(_)))
    }
    fn find(&self, target: &str) -> Result<String> {
        if target.starts_with('%') {
            self.0.resolve_pane(target)
        } else {
            Ok(self.0.find_pane(target))
        }
    }
    fn shell(&self, p: &str) -> bool {
        shell(self.0.tmux, p)
    }
    fn require_agent(&self, p: &str) -> Result<()> {
        self.0.require_agent_pane(p)
    }
    fn descendant(&self, child: &str, parent: &str) -> bool {
        self.0.pane_is_descendant(child, parent, "")
    }
    fn resolve_peer(&mut self, p: &str, target: &str) -> Result<String> {
        self.0.resolve_peer(p, target)
    }
    fn capture(&self, args: &[&str]) -> Result<Output> {
        self.0
            .tmux
            .command()
            .args(args)
            .stderr(Stdio::inherit())
            .output()
            .map(convert)
            .map_err(|_| Error::Fail)
    }
}
fn convert(out: std::process::Output) -> Output {
    Output {
        code: out.status.code().unwrap_or(1) as u8,
        stdout: out.stdout,
    }
}
impl Files for System {
    fn entries(&self, path: &Path) -> Vec<PathBuf> {
        fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .collect()
    }
    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }
    fn is_link(&self, path: &Path) -> bool {
        path.is_symlink()
    }
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        fs::read(path)
    }
    fn prune_messages(&self, dir: &Path, now: SystemTime) -> io::Result<()> {
        ta_store::messages::prune_at(dir, now)
    }
}
/// The process environment, for commands that need only it.
pub(crate) struct ProcessEnv;
impl Environment for ProcessEnv {
    fn var(&self, name: &str) -> Option<OsString> {
        std::env::var_os(name)
    }
}
impl Environment for System {
    fn var(&self, name: &str) -> Option<OsString> {
        std::env::var_os(name)
    }
}
impl Clock for System {
    fn now(&self) -> SystemTime {
        SystemTime::now()
    }
}
impl Git for System {
    fn git(&self, dir: &Path, args: &[&str]) -> io::Result<Output> {
        Command::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .map(convert)
    }
}
impl Process for System {
    fn filter(&self, program: &str, args: &[&str], input: &[u8]) -> io::Result<Output> {
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut pipe = child.stdin.take().unwrap();
        std::thread::scope(|scope| {
            let writer = scope.spawn(move || pipe.write_all(input));
            let out = child.wait_with_output()?;
            writer.join().unwrap()?;
            Ok(convert(out))
        })
    }
    /// `mcp --screen MODE SENDER PEER COUNT`, in process.
    fn screen(&self, args: &[&str], pane: Option<&str>) -> Result<Output> {
        let [mode, sender, peer, count] = args else {
            return Err(Error::Fail);
        };
        let (stdout, code) = crate::cmd::mcp::screen([mode, sender, peer, count], pane);
        Ok(Output { code, stdout })
    }
}
