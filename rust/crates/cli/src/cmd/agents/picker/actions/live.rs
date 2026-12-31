//! The production [`Picker`]: tmux, the session records and this binary.
use super::super::{check, here, preview, tm, var};
use crate::{adapters::Plain, self_exe::self_exe};
use std::fs;
use std::io;
use std::os::unix::process::CommandExt;
use ta_store::identity;
use ta_tmux::{
    options,
    panes::{Error, Result},
    ports::Picker,
};

pub struct Live;

impl Picker for Live {
    fn require(&self) -> Result<()> {
        crate::cmd::agents::chip::require_tmux()
    }
    fn tmux(&mut self, args: &[&str]) -> Result<String> {
        tm(args)
    }
    fn prefix(&self) -> String {
        let mut settings = options::settings(None);
        let key = "@tmux_agents_session_prefix";
        let prefix = options::get(&mut settings, "TMUX_AGENTS_PREFIX", key, "agents");
        prefix.to_string_lossy().into_owned()
    }
    fn remove_record(&mut self, id: &str) -> Result<()> {
        let dir = crate::adapters::sessions_dir();
        for file in [dir.join(id), dir.join(format!(".record-{id}.lock"))] {
            match fs::remove_file(&file) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => {
                    eprintln!("rm: {}: {e}", file.display());
                    return Err(Error::Fail);
                }
                _ => {}
            }
        }
        Ok(())
    }
    fn run(&mut self, name: &str, args: &[&str]) -> Result<()> {
        check(self_exe(&format!("tmux-{name}")).args(args))
    }
    fn resume(&mut self, id: &str) -> std::result::Result<String, String> {
        use std::io::Read;
        let failed = || String::new();
        let (mut reader, writer) = io::pipe().map_err(|_| failed())?;
        let mut child = self_exe("tmux-spawn")
            .args(["--resume-id", id])
            .stdout(writer.try_clone().map_err(|_| failed())?)
            .stderr(writer)
            .spawn()
            .map_err(|_| failed())?;
        let mut output = Vec::new();
        let read = reader.read_to_end(&mut output);
        let status = child.wait().map_err(|_| failed())?;
        read.map_err(|_| failed())?;
        if !status.success() {
            return Err(String::from_utf8_lossy(&output).into_owned());
        }
        // An invalid ID or a failed listing leaves no pane, which accept refuses.
        let pane = identity::find_pane_by_id(&mut Plain, id);
        Ok(String::from_utf8_lossy(&pane).into_owned())
    }
    fn viewer(&self) -> String {
        here()
    }
    fn show_command(&mut self, target: &str) -> Result<()> {
        preview::command(target)?;
        use std::io::IsTerminal;
        if io::stdin().is_terminal() {
            eprint!("Press Enter to return")
        }
        let _ = io::stdin().read_line(&mut String::new());
        Ok(())
    }
    fn attach(&mut self, session: &str, window: &str) -> Result<()> {
        let socket = var("TMUX");
        let socket = socket.split(',').next().unwrap_or("");
        let target = format!("={session}");
        let args = [
            "-S",
            socket,
            "attach-session",
            "-t",
            &target,
            ";",
            "select-window",
            "-t",
            window,
        ];
        check(ta_tmux::cmd::command().env_remove("TMUX").args(args))
    }
    fn reopen(&mut self, args: &[&str]) -> Result<()> {
        let _ = self_exe("tmux-agents").args(args).exec();
        Err(Error::Fail)
    }
}
