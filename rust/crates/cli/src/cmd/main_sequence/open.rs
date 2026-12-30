//! The opening pass of `main-sequence`: the bootstrap session, one window
//! per configured row, and the `main-N` client it ends with.
use super::{capture, loose, or, os, output, status, warn, Ctx, Run};
use std::{
    env,
    ffi::{OsStr, OsString},
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::Path,
    process::Stdio,
};
use ta_core::projects;

/// The owner session and the per-window state of one opening pass.
struct Open {
    owner: Vec<u8>,
    bootstrap: Vec<u8>,
    first: Vec<u8>,
}

impl Ctx {
    /// `attach_session`: a fresh `SESSION-N` client in the owner's group.
    fn attach(&self, owner: &[u8], caller_inside: bool) -> Run {
        let mut number = 1;
        let client = |n: i32| [&self.session[..], format!("-{n}").as_bytes()].concat();
        while self
            .tmux()
            .arg("has-session")
            .arg("-t")
            .arg(os(&[b"=", &client(number)[..]].concat()))
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
        {
            number += 1;
        }
        let mut cmd = self.tmux();
        cmd.args(["new-session", "-d", "-t"])
            .arg(os(owner))
            .arg("-s")
            .arg(os(&client(number)));
        let id = capture(cmd.args(["-P", "-F", "#{session_id}"]))?;
        let join = match caller_inside && self.sock.is_none() {
            true => "switch-client",
            false => "attach-session",
        };
        let mut cmd = self.tmux();
        cmd.args(["set-option", "-t"]).arg(os(&id)).args([
            "destroy-unattached",
            "on",
            ";",
            join,
            "-t",
        ]);
        status(cmd.arg(os(&id)))
    }

    /// The temporary bootstrap window, which takes no configured index or name.
    fn bootstrap(&mut self, dir: &[u8]) -> Run<Open> {
        let mut cmd = self.tmux();
        cmd.args(["new-session", "-d", "-s"])
            .arg(os(&self.session))
            .arg("-c")
            .arg(os(dir));
        let owner = capture(cmd.args(["-P", "-F", "#{session_id}", "exec cat"]))?;
        // A newly started server has now loaded its service options.
        self.settings.invalidate();
        status(self.tmux().args(["has-session", "-t"]).arg(os(&owner)))?;
        let socket = capture(&mut self.display(Some(os(&owner)), "#{socket_path}"))?;
        if socket.is_empty() {
            return Err(self.die(b"missing project socket path"));
        }
        if self.sock.is_some() && socket.ends_with(b"/default") {
            return Err(self.die(b"unsafe named project socket"));
        }
        env::set_var("TMUX", os(&socket));
        self.set(&[], &owner, "@main_sequence_busy", "1")?;
        let first = os(&[&owner[..], b":"].concat()).to_owned();
        let bootstrap = capture(&mut self.display(Some(&first), "#{pane_id}"))?;
        self.set(&[], &owner, "base-index", "0")?;
        self.set(&[], &owner, "renumber-windows", "off")?;
        let last = os(&[&owner[..], b":999999"].concat()).to_owned();
        status(
            self.tmux()
                .args(["move-window", "-s"])
                .arg(first)
                .arg("-t")
                .arg(last),
        )?;
        Ok(Open {
            owner,
            bootstrap,
            first: vec![],
        })
    }

    /// A `shell` row: a plain window, optionally running `command=` first.
    fn plain(&self, target: &OsStr, r: &projects::Record) -> Run<Vec<u8>> {
        let [dir, name, _, resume, command, _] = r;
        if !resume.is_empty() {
            warn(&[
                b"main-sequence: ",
                name,
                b" opens a plain window; ignoring resume\n",
            ]);
        }
        let mut cmd = self.tmux();
        cmd.args(["new-window", "-d", "-t"])
            .arg(target)
            .arg("-n")
            .arg(os(name));
        cmd.arg("-c").arg(os(dir)).args(["-P", "-F", "#{pane_id}"]);
        if !command.is_empty() {
            let shell = capture(self.tmux().args(["show-option", "-gv", "default-shell"]))?;
            let shell = Some(OsString::from_vec(shell)).filter(|s| !s.is_empty());
            let shell = shell.unwrap_or_else(|| or("SHELL", "/bin/sh"));
            // Exact command bytes as argv; the wrapper keeps an interactive shell.
            cmd.args([
                "/bin/sh",
                "-c",
                r#""$1" -c "$2"; exec "$1" -i"#,
                "tmux-main-sequence",
            ]);
            cmd.arg(shell).arg(os(command));
        }
        let pane = capture(&mut cmd)?;
        self.set(&["-w"], &pane, "automatic-rename", "off")?;
        self.set(&["-w"], &pane, "allow-rename", "off")?;
        Ok(pane)
    }

    fn window(&mut self, open: &mut Open, index: i64, r: &projects::Record) -> Run {
        let mut cmd = self.tmux();
        cmd.args(["list-windows", "-t"]).arg(os(&open.owner));
        let listing = loose(cmd.args(["-F", "#{window_index}|#{window_name}"]), true);
        let bootstrap = !open.bootstrap.is_empty();
        let Some(slot) = projects::slot(&listing, &r[1], index, bootstrap) else {
            return Ok(());
        };
        let target = os(&[&open.owner[..], format!(":{slot}").as_bytes()].concat()).to_owned();
        let (mut shell, mut command) = (r[2].clone(), r[4].clone());
        let pane = if shell == b"1" {
            self.plain(&target, r)?
        } else if !self.agent.is_empty() {
            let pane = self.start_chain(&target, r)?;
            (shell, command) = (b"1".to_vec(), self.agent.as_bytes().to_vec());
            pane
        } else {
            self.start_main(&target, r, &open.owner)?
        };
        self.set(&["-w"], &pane, "@main_sequence_owner", os(&open.owner))?;
        self.set(&["-w"], &pane, "@main_sequence_pane", os(&pane))?;
        self.set(&["-w"], &pane, "@main_sequence_shell", os(&shell))?;
        self.set(&["-w"], &pane, "@main_sequence_command", os(&command))?;
        if open.first.is_empty() {
            open.first = pane;
        }
        if bootstrap {
            status(
                self.tmux()
                    .args(["kill-pane", "-t"])
                    .arg(os(&open.bootstrap)),
            )?;
            open.bootstrap.clear();
        }
        Ok(())
    }

    fn flags(&self, args: &[OsString]) -> Run<(bool, bool)> {
        let (mut add_missing, mut attach) = (false, true);
        for arg in args {
            match arg.as_bytes() {
                b"--add-missing" => add_missing = true,
                b"--no-attach" => attach = false,
                a => return Err(self.die(&[b"unknown main-sequence argument '", a, b"'"].concat())),
            }
        }
        if !projects::valid_session(&self.session) {
            let msg = b"main-sequence session name must be nonempty and contain no colon or dot";
            return Err(self.die(msg));
        }
        Ok((add_missing, attach))
    }

    /// One window per configured row with a directory, in line order.
    fn windows(
        &mut self,
        records: &[projects::Record],
        found: Option<Vec<u8>>,
    ) -> Run<Option<Open>> {
        let mut open = found.map(|owner| Open {
            owner,
            bootstrap: vec![],
            first: vec![],
        });
        let mut index = 0;
        for r in records {
            if !Path::new(os(&r[0])).is_dir() {
                warn(&[b"main-sequence: skipping missing directory: ", &r[0], b"\n"]);
                continue;
            }
            if open.is_none() {
                open = Some(self.bootstrap(&r[0])?);
            }
            self.window(open.as_mut().unwrap(), index, r)?;
            index += 1;
        }
        Ok(open)
    }

    pub(super) fn open(&mut self, args: &[OsString], caller_inside: bool) -> Run {
        let (add_missing, attach) = self.flags(args)?;
        let format = "#{session_id}|#{session_name}|#{session_group}";
        let listing = loose(self.tmux().args(["list-sessions", "-F", format]), false);
        let found = projects::existing_session(&listing, &self.session);
        let attach = |c: &Ctx, owner: &[u8]| match attach {
            true => c.attach(owner, caller_inside),
            false => Ok(()),
        };
        if let (Some(owner), false) = (&found, add_missing) {
            status(self.config("records").stdout(Stdio::null()))?;
            self.enable(owner)?;
            self.services(owner)?;
            self.sync(owner)?;
            return attach(self, owner);
        }
        // Materialize records first so parser failures never become an empty config.
        let records = projects::records(&output(&mut self.config("records"))?);
        if records.is_empty() {
            warn(&[b"main-sequence: no configured projects; nothing to open\n"]);
            return Ok(());
        }
        let fresh = found.is_none();
        if let Some(owner) = &found {
            self.set(&[], owner, "@main_sequence_busy", "1")?;
        }
        let Some(Open { owner, first, .. }) = self.windows(&records, found)? else {
            return Ok(());
        };
        if fresh && !first.is_empty() {
            status(self.tmux().args(["select-window", "-t"]).arg(os(&first)))?;
        }
        self.enable(&owner)?;
        self.set(&[], &owner, "@main_sequence_busy", "0")?;
        self.sync(&owner)?;
        self.services(&owner)?;
        attach(self, &owner)
    }
}
