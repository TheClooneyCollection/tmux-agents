//! The window launchers and session services of `tmux-agents-projects.sh`:
//! `projects_start_main`, `projects_start_chain`, `projects_enable`,
//! `projects_hooks` and `projects_services`.
use super::{capture, hooks::executable_path, loose, or, os, status, var, warn, Ctx, Run};
use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    os::unix::ffi::OsStrExt,
    path::Path,
};
use ta_core::{ids, kv, launch, projects, roles};
use ta_store::paths::Paths;
use ta_tmux::{cmd::Tmux, options};

impl Ctx {
    /// `projects_start_chain` with a custom agent command: a plain window.
    pub(super) fn start_chain(&self, target: &OsStr, r: &projects::Record) -> Run<Vec<u8>> {
        let [dir, name, _, resume, _, _] = r;
        if !resume.is_empty() {
            warn(&[b"warning: resume is unsupported for a custom main-sequence agent command; starting fresh\n"]);
        }
        let mut target = target.as_bytes().to_vec();
        if !target.contains(&b':') {
            target.push(b':');
        }
        let fallback = Path::new(os(dir))
            .file_name()
            .unwrap_or_default()
            .as_bytes();
        let name = if name.is_empty() { fallback } else { name };
        let name = if name.is_empty() { b"root" } else { name };
        let mut cmd = self.tmux();
        cmd.args(["new-window", "-P", "-F", "#{pane_id}", "-d", "-t"])
            .arg(os(&target));
        cmd.arg("-n")
            .arg(os(name))
            .arg("-c")
            .arg(os(dir))
            .arg(&self.agent);
        let pane = capture(&mut cmd)?;
        // Inside `$(...)` errexit is off: later failures do not stop it.
        let _ = self.set(&["-w"], &pane, "automatic-rename", "off");
        let _ = self.set(&["-w"], &pane, "allow-rename", "off");
        Ok(pane)
    }

    /// `trusted_pane`, asked of the project server.
    fn trusted(&self) -> Option<String> {
        if var("TMUX")
            .as_bytes()
            .split(|&b| b == b',')
            .next()?
            .is_empty()
        {
            return None;
        }
        let pane = env::var("TMUX_PANE").ok()?;
        let id = env::var("TMUX_AGENTS_ID").ok()?;
        let digits = pane.strip_prefix('%')?;
        if digits.is_empty()
            || !digits.bytes().all(|b| b.is_ascii_digit())
            || !ids::valid_agent_id(&id)
        {
            return None;
        }
        let value = loose(
            &mut self.display(Some(OsStr::new(&pane)), "#{@agent_id}"),
            true,
        );
        (projects::trim(&value) == id.as_bytes()).then_some(id)
    }

    /// `load_codex_preferences` for this one call.
    fn preferences(&self) -> Run<Vec<roles::EnvChange>> {
        let Some(id) = self.trusted() else {
            return Ok(vec![]);
        };
        let data = fs::read(Paths::from_env().sessions_dir().join(&id)).unwrap_or_default();
        let fields = kv::any_fields(&data);
        let get = |key: &[u8]| {
            let value = fields
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.as_slice());
            std::str::from_utf8(value.unwrap_or_default()).unwrap_or("")
        };
        let changes = roles::codex_preferences(get(b"codex_preferences"), get(b"kind"));
        changes
            .map(Option::unwrap_or_default)
            .map_err(|e| self.die(e.as_bytes()))
    }

    /// The resume arguments `start main` takes for the legacy main role, and
    /// the preference-adjusted `TMUX_AGENTS_CHAIN_MAIN`.
    fn resume(&mut self) -> Run<([&'static str; 2], OsString)> {
        let changes = self.preferences()?;
        let read = |key: &str| match changes.iter().find(|(k, _)| k == key) {
            Some((_, v)) => v.clone().map(OsString::from),
            None => env::var_os(key),
        };
        let named = self
            .sock
            .as_deref()
            .and_then(|s| Tmux::named(s.to_str()?).ok());
        let homes = options::codex_homes(named.as_ref(), &mut self.settings);
        let known = |a: &OsStr| launch::full_agent_kind(a, &homes) || executable(a);
        let rows = roles::resolve(
            &["main"],
            &Default::default(),
            read,
            &mut self.settings,
            known,
        );
        let kind = rows
            .map_err(|e| self.die(e.as_bytes()))?
            .remove("main")
            .unwrap()
            .agent;
        let full = kind != "claude" && launch::full_agent_kind(&kind, &homes);
        let flag = if full {
            ["--", "resume"]
        } else {
            ["--", "--resume"]
        };
        Ok((flag, read("TMUX_AGENTS_CHAIN_MAIN").unwrap_or_default()))
    }

    /// The quoted `env ... tmux-agents start main` launcher of a main window.
    fn launcher(&mut self, r: &projects::Record) -> Run<Vec<u8>> {
        let [_, name, _, resume, _, named] = r;
        let mut args = crate::self_exe::self_argv("tmux-agents");
        args.extend(["start", "main"].map(OsString::from));
        // Only an explicit name= row names the agent; otherwise start main derives <project>-main.
        if named == b"1" {
            args.extend(["--name".into(), os(name).to_owned()]);
        }
        let mut chain_main = var("TMUX_AGENTS_CHAIN_MAIN");
        if !resume.is_empty() {
            let (flag, main) = self.resume()?;
            args.extend(flag.map(OsString::from));
            args.push(os(resume).to_owned());
            chain_main = main;
        }
        let home = Path::new(&var("HOME")).to_owned();
        let pairs = [
            ("HOME", var("HOME")),
            ("PATH", var("PATH")),
            ("TMUX_SPAWN_BIN", var("TMUX_SPAWN_BIN")),
            ("XDG_STATE_HOME", self.state()),
            ("TMUX_AGENTS_CHAIN_MAIN", chain_main),
            ("CODEX_HOME", or("CODEX_HOME", home.join(".codex"))),
            (
                "CLAUDE_CONFIG_DIR",
                or("CLAUDE_CONFIG_DIR", home.join(".claude")),
            ),
            ("TMUX_AGENTS_CODEX_HOMES", var("TMUX_AGENTS_CODEX_HOMES")),
        ];
        let mut words = vec![b"env".to_vec()];
        words.extend(
            pairs
                .iter()
                .map(|(k, v)| [k.as_bytes(), b"=", v.as_bytes()].concat()),
        );
        words.extend(args.iter().map(|a| a.as_bytes().to_vec()));
        Ok(projects::quote(&words))
    }

    /// Window options, then the board and shell panes beside the main pane.
    fn layout(&self, pane: &[u8], r: &projects::Record, owner: &[u8]) {
        let dir = os(&r[0]);
        for (key, value) in [
            ("automatic-rename", &b"off"[..]),
            ("allow-rename", b"off"),
            ("@main_sequence_owner", owner),
            ("@main_sequence_pane", pane),
            ("@main_sequence_shell", b"0"),
            ("@main_sequence_resume", &r[3]),
        ] {
            let _ = self.set(&["-w"], pane, key, os(value));
        }
        let state = [&b"XDG_STATE_HOME="[..], self.state().as_bytes()].concat();
        let mut cmd = self.tmux();
        cmd.args(["split-window", "-h", "-d", "-t"])
            .arg(os(pane))
            .arg("-c")
            .arg(dir);
        cmd.args(["-P", "-F", "#{pane_id}", "env"]).arg(os(&state));
        cmd.args(crate::self_exe::self_argv("tmux-agents"))
            .args(["board", "--watch"]);
        let board = loose(&mut cmd, true);
        let mut cmd = self.tmux();
        cmd.args(["split-window", "-v", "-d", "-t"])
            .arg(os(projects::trim(&board)));
        let _ = status(cmd.arg("-c").arg(dir));
        let _ = status(self.tmux().args(["select-pane", "-t"]).arg(os(pane)));
    }

    /// `projects_start_main`: the main agent with its board and shell panes.
    /// Inside `$(...)` errexit is off: only a role resolution error stops it.
    pub(super) fn start_main(
        &mut self,
        target: &OsStr,
        r: &projects::Record,
        owner: &[u8],
    ) -> Run<Vec<u8>> {
        let launcher = self.launcher(r)?;
        let gate = format!("main-sequence-{}-{}", std::process::id(), random());
        let shell = loose(
            self.tmux().args(["show-option", "-gv", "default-shell"]),
            true,
        );
        let body = projects::main_command(gate.as_bytes(), &launcher, projects::trim(&shell));
        let mut cmd = self.tmux();
        cmd.args(["new-window", "-d", "-t"])
            .arg(target)
            .arg("-n")
            .arg(os(&r[1]));
        cmd.arg("-c")
            .arg(os(&r[0]))
            .args(["-P", "-F", "#{pane_id}", "/bin/sh", "-c"]);
        let out = loose(cmd.arg(os(&body)), true);
        let pane = projects::trim(&out).to_vec();
        self.layout(&pane, r, owner);
        let _ = status(self.tmux().args(["wait-for", "-S"]).arg(&gate));
        Ok(pane)
    }

    pub(super) fn state(&self) -> OsString {
        or(
            "XDG_STATE_HOME",
            Path::new(&var("HOME")).join(".local/state"),
        )
    }
}

/// `projects_start_main`'s launcher for suites (`fixture project-launcher`).
#[cfg(feature = "test-units")]
pub(crate) fn launcher_for_test(r: &projects::Record) -> Run<Vec<u8>> {
    Ctx::load()?.launcher(r)
}

/// `agent_executable`: a command basename found on the spawn path.
fn executable(agent: &OsStr) -> bool {
    let spawn = env::var_os("TMUX_SPAWN_BIN");
    let path = var("PATH");
    launch::agent_executable(agent, spawn.as_deref(), &path, executable_path).is_some()
}

/// `$RANDOM`: 0 to 32767.
fn random() -> u32 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    (nanos ^ std::process::id().rotate_left(7)) % 32768
}
