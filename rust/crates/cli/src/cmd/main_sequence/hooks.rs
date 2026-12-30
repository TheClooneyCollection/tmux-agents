//! The session side of `tmux-agents-projects.sh`: `projects_enable`,
//! `projects_hooks`, `projects_unhook` and `projects_services`.
use super::{loose, or, os, status, var, warn, Ctx, Run};
use std::{
    env, fs,
    os::unix::{ffi::OsStrExt, fs::PermissionsExt},
    path::Path,
    process::Stdio,
};
use ta_core::projects;

impl Ctx {
    fn socket_word(&self) -> Vec<u8> {
        let path = loose(&mut self.display(None, "#{socket_path}"), true);
        [b"TMUX=", projects::trim(&path)].concat()
    }

    /// `projects_unhook`: drop the legacy session-level entry, and the whole
    /// session hook once nothing of the user's is left in it.
    fn unhook(&self, target: &[u8], hook: &str) {
        let mut cmd = self.tmux();
        cmd.args(["set-hook", "-u", "-t"])
            .arg(os(target))
            .arg(format!("{hook}[46]"));
        if !cmd
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
        {
            return;
        }
        let mut cmd = self.tmux();
        let shown = loose(cmd.args(["show-hooks", "-t"]).arg(os(target)), false);
        let prefix = format!("{hook}[");
        if !shown
            .split(|&b| b == b'\n')
            .any(|l| l.starts_with(prefix.as_bytes()))
        {
            let mut cmd = self.tmux();
            let _ = cmd
                .args(["set-hook", "-u", "-t"])
                .arg(os(target))
                .arg(hook)
                .stderr(Stdio::null())
                .status();
        }
    }

    /// `projects_hooks`: global hooks that call `project-sync --hook`.
    fn hooks(&self, target: &[u8]) -> Run {
        let state = [&b"XDG_STATE_HOME="[..], self.state().as_bytes()].concat();
        let home = [&b"HOME="[..], var("HOME").as_bytes()].concat();
        let sync = self.here.join("tmux-agents-project-sync");
        let words = [
            &b"env"[..],
            &home,
            &state,
            &self.socket_word(),
            sync.as_os_str().as_bytes(),
            b"--hook",
        ];
        let command = projects::quote(&words);
        for hook in projects::HOOKS {
            if !target.is_empty() {
                self.unhook(target, hook);
            }
            let mut cmd = self.tmux();
            status(
                cmd.args(["set-hook", "-g"])
                    .arg(format!("{hook}[46]"))
                    .arg(os(&projects::hook(&command))),
            )?;
        }
        Ok(())
    }

    /// `projects_enable`: record the config paths, hook the group, own its windows.
    pub(super) fn enable(&self, owner: &[u8]) -> Run {
        self.set(&[], owner, "@main_sequence_read", &self.read)?;
        self.set(&[], owner, "@main_sequence_write", &self.write)?;
        let mut cmd = self.tmux();
        let listing = loose(
            cmd.args([
                "list-sessions",
                "-F",
                "#{session_id}|#{session_name}|#{session_group}",
            ]),
            true,
        );
        for line in projects::lines(&listing) {
            let f = projects::fields(line, 3);
            if f[0] == owner || f[2] == self.session {
                self.hooks(f[0])?;
            }
        }
        let mut cmd = self.tmux();
        let panes = loose(
            cmd.args(["list-windows", "-t"])
                .arg(os(owner))
                .args(["-F", "#{pane_id}"]),
            true,
        );
        for pane in projects::lines(&panes) {
            self.set(&["-w"], pane, "@main_sequence_owner", os(owner))?;
        }
        Ok(())
    }

    /// `projects_services`: the web board and startup command, once per owner.
    pub(super) fn services(&mut self, owner: &[u8]) -> Run {
        let mut cmd = self.tmux();
        let done = loose(
            cmd.args(["show-option", "-qv", "-t"])
                .arg(os(owner))
                .arg("@main_sequence_services"),
            true,
        );
        if projects::trim(&done) == b"1" {
            return Ok(());
        }
        let port = self.get("TMUX_AGENTS_BOARD_PORT", "@tmux_agents_board_port", "8765");
        let startup = self.get(
            "TMUX_MAIN_SEQUENCE_STARTUP",
            "@tmux_agents_main_sequence_startup",
            "",
        );
        if !projects::valid_port(port.as_bytes()) {
            return Err(self.die(b"board port must be between 0 and 65535"));
        }
        self.set(&[], owner, "@main_sequence_services", "1")?;
        let state = [&b"XDG_STATE_HOME="[..], self.state().as_bytes()].concat();
        let home = [&b"HOME="[..], var("HOME").as_bytes()].concat();
        let mut words = vec![b"env".to_vec(), home, state, self.socket_word()];
        words.extend(self.board_serve()?);
        words.extend([port.as_bytes(), b"--ensure", b"--session", owner].map(<[u8]>::to_vec));
        status(
            self.tmux()
                .args(["run-shell", "-b"])
                .arg(os(&projects::quote(&words))),
        )?;
        if !startup.is_empty() {
            status(self.tmux().args(["run-shell", "-b"]).arg(&startup))?;
        }
        Ok(())
    }

    /// `_agents_argv board-serve`, from the same switch `impl.sh` reads.
    fn board_serve(&self) -> Run<Vec<Vec<u8>>> {
        let file = Path::new(&or(
            "XDG_CONFIG_HOME",
            Path::new(&var("HOME")).join(".config"),
        ))
        .join("tmux-agents/rust");
        let saved = fs::read(&file).ok().filter(|_| file.is_file());
        let saved = saved.map(|d| d.split(|&b| b == b'\n').next().unwrap_or_default().to_vec());
        let units = env::var_os("TMUX_AGENTS_RUST")
            .map(|v| v.into_encoded_bytes())
            .or(saved)
            .unwrap_or_default();
        let units = [b" ", &units[..], b" "].concat();
        let selected = units.windows(5).any(|w| w == b" all ")
            || units.windows(13).any(|w| w == b" board-serve ");
        let bin = Some(var("TMUX_AGENTS_RS")).filter(|v| !v.is_empty());
        let bin = bin.unwrap_or_else(|| self.here.join("tmux-agents-rs").into());
        if selected && executable_path(Path::new(&bin)) {
            return Ok(vec![bin.as_bytes().to_vec(), b"board-serve".to_vec()]);
        }
        if selected && var("TMUX_AGENTS_RUST_STRICT") == "1" {
            warn(&[
                b"tmux-agents: board-serve requires executable ",
                bin.as_bytes(),
                b"\n",
            ]);
            return Err(1);
        }
        let script = self.here.join("tmux-agents-board-serve.py");
        Ok(vec![
            b"python3".to_vec(),
            script.as_os_str().as_bytes().to_vec(),
        ])
    }
}

pub(super) fn executable_path(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}
