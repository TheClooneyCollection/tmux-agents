use super::{
    peers::Adapter,
    shell_history::Temp,
    shell_run::{traps, Setup, SIGNAL},
};
use crate::{fallback::bin_dir, units::Outcome};
use std::{
    env,
    ffi::OsString,
    fs,
    os::unix::ffi::OsStrExt,
    process::{self, Command, ExitCode, Stdio},
    sync::atomic::Ordering,
};
use ta_core::{launch::shell_quote, names::name_for};
use ta_tmux::{
    cmd::Tmux,
    panes::{Env, Error, Panes, Result},
};
const HOST: Adapter = Adapter("tmux-shell");
pub(super) const LOCK: &str = "tmux-agents-shell-create";
fn die(s: &str) -> Error {
    Error::Die(s.into())
}
pub(super) fn fail(_: std::io::Error) -> Error {
    Error::Fail
}
fn q(s: &str) -> String {
    String::from_utf8(shell_quote(s.as_bytes())).unwrap()
}
fn script(name: &str) -> String {
    q(&bin_dir().join(name).to_string_lossy())
}
pub(super) fn tmux(args: &[&str]) -> Result<String> {
    let out = Tmux::from_env_or_plain()
        .command()
        .args(args)
        .stderr(Stdio::inherit())
        .output()
        .map_err(fail)?;
    if !out.status.success() {
        return Err(Error::Fail);
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .trim_end_matches('\n')
        .into())
}
#[derive(Default)]
struct Options {
    from: String,
    client: String,
    opener: String,
    clear: String,
    pick: bool,
    raw: Option<Vec<u8>>,
}
pub fn run(args: &[OsString]) -> Outcome {
    let mut o = Options::default();
    let mut args = args.iter();
    let error = |msg: &str| HOST.finish(Err(die(msg)));
    while let Some(arg) = args.next() {
        let key = arg.to_str()?;
        match key {
            "--command" if args.len() == 0 => return error("--command needs a command"),
            "--command" | "--pick" if o.pick || o.raw.is_some() => {
                return error("choose --command or --pick")
            }
            "--command" => o.raw = Some(args.next()?.as_bytes().to_vec()),
            "--pick" => o.pick = true,
            "--from" | "--client" | "--pane" | "--clear-command" => {
                let Some(v) = args.next().filter(|v| !v.is_empty()) else {
                    let message = format!("{key} needs a value");
                    return error(if key == "--clear-command" {
                        "--clear-command needs an ID"
                    } else {
                        &message
                    });
                };
                let v = v.to_str()?.to_owned();
                match key {
                    "--from" => o.from = v,
                    "--client" => o.client = v,
                    "--pane" => o.opener = v,
                    _ => o.clear = v,
                }
            }
            "-h" | "--help" => {
                println!("usage: tmux-shell [--from AGENT] [--client CLIENT] [--pane OPENER] [--command CMD | --pick] | --clear-command ID");
                return Some(ExitCode::SUCCESS);
            }
            _ => return error(&format!("unknown option '{key}'")),
        }
    }
    let t = Tmux::from_env_or_plain();
    let mut p = Panes::new(&t, HOST, Env::from_env(HOST.0, &o.from));
    let result = open(&mut p, o);
    match SIGNAL.load(Ordering::Relaxed) {
        0 => HOST.finish(result),
        libc::SIGINT => Some(ExitCode::from(130)),
        _ => Some(ExitCode::from(143)),
    }
}
fn open(p: &mut Panes<Adapter>, mut o: Options) -> Result<()> {
    p.tmux.require_tmux().map_err(Error::Die)?;
    if !o.clear.is_empty() {
        if o.pick || o.raw.is_some() {
            return Err(die(
                "--clear-command cannot be combined with --command or --pick",
            ));
        }
        if !o.from.is_empty() {
            return Err(die("--clear-command is a user action"));
        }
        return p.clear_shell_command(&o.clear).map_err(|e| match e {
            ta_store::shellcmd::Error::InvalidId => die("invalid command ID"),
            ta_store::shellcmd::Error::Io(e) => Error::Die(e.to_string()),
        });
    }
    let mut owner = String::new();
    if !o.from.is_empty() {
        if o.pick {
            return Err(die("--pick is a user action; agents use --command"));
        }
        owner = p.self_pane("")?;
        p.require_agent_pane(&owner)?;
    }
    if o.opener.is_empty() {
        o.opener = if owner.is_empty() {
            p.env.tmux_pane.clone()
        } else {
            owner.clone()
        }
    }
    if o.opener.is_empty() || !p.pane_alive(&o.opener) {
        return Err(die("no live opener pane (pass --pane)"));
    }
    if o.client.is_empty() {
        o.client = client(o.opener.clone())?
    }
    launch(p, o, owner)
}
fn launch(p: &mut Panes<Adapter>, mut o: Options, owner: String) -> Result<()> {
    let fmt =
        "#{pane_current_path}\n#{window_id}\n#{default-shell}\n#{@tmux_agents_shell_close_secs}";
    let metadata = tmux(&["display-message", "-p", "-t", &o.opener, fmt])?;
    let mut fields = metadata.split('\n');
    let dir = fields.next().unwrap();
    let origin = fields.next().ok_or(Error::Fail)?;
    let shell = fields.next().ok_or(Error::Fail)?;
    let session = super::spawn::create::native::agents_session_for(p.tmux, dir.as_ref());
    let check = Command::new("test")
        .args(["-x", shell])
        .status()
        .map_err(fail)?;
    if !check.success() {
        return Err(die(&format!("configured shell is not executable: {shell}")));
    }
    let default = fields.next().filter(|s| !s.is_empty()).unwrap_or("3");
    let secs = env::var("TMUX_AGENTS_SHELL_CLOSE_SECS")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default.into());
    if (o.pick || o.raw.is_some()) && !secs.bytes().all(|b| b.is_ascii_digit()) {
        return Err(die("shell close seconds must be a nonnegative integer"));
    }
    if o.pick {
        o.raw = pick(&o.client, shell)?;
        if o.raw.is_none() {
            return Ok(());
        }
    }
    let setup = Setup {
        dir,
        origin,
        shell,
        session,
        owner,
        secs,
        ..Default::default()
    };
    setup.start(p, o.raw, &o.client)
}
fn client(mut pane: String) -> Result<String> {
    let mut seen = std::collections::HashSet::new();
    while !pane.is_empty() && seen.insert(pane.clone()) {
        let window = tmux(&["display-message", "-p", "-t", &pane, "#{window_id}"])?;
        let clients = tmux(&["list-clients", "-F", "#{client_name} #{window_id}"])?;
        for line in clients.lines() {
            let mut cols = line.split_whitespace();
            let name = cols.next().unwrap_or_default();
            if cols.next() == Some(&window) {
                return Ok(name.into());
            }
        }
        pane = tmux(&["show-option", "-pqv", "-t", &pane, "@parent"])?;
    }
    Err(die("no opener client (pass --client)"))
}
fn pick(client: &str, shell: &str) -> Result<Option<Vec<u8>>> {
    let tmp = Temp::new("pick").map_err(Error::Die)?;
    let path = tmp.0.join("command");
    let helper = script("tmux-shell-history");
    let (sh, out) = (q(shell), q(&path.to_string_lossy()));
    let picker = format!("{helper} --pick --shell {sh} --output {out}");
    let mut popup = vec!["display-popup", "-c", client, "-E"];
    popup.extend(["-w", "90%", "-h", "90%", &picker]);
    let _ = tmux(&popup);
    if !path.is_file() {
        return Ok(None);
    }
    fs::read(path).map(Some).map_err(fail)
}
impl Setup<'_> {
    fn start(mut self, p: &mut Panes<Adapter>, raw: Option<Vec<u8>>, client: &str) -> Result<()> {
        tmux(&["wait-for", "-L", LOCK])?;
        traps(true);
        let result = self.create(p, raw);
        if result.is_err() {
            if !self.pane.is_empty() {
                let _ = p.tmux.run(&["kill-pane", "-t", &self.pane]);
            }
            self.record.discard();
            let _ = tmux(&["wait-for", "-U", LOCK]);
        }
        traps(false);
        result?;
        println!("opened {} ({})", self.name, self.pane);
        let client = q(client);
        let view = format!(
            "{} --view {} {client}",
            script("tmux-agents"),
            q(&self.pane)
        );
        let title = q(&format!(" {}  (prefix + d: back to the list) ", self.name));
        let popup = format!(
            "tmux display-popup -c {client} -E -w 90% -h 90% -T {title} {}",
            q(&view)
        );
        tmux(&["run-shell", "-b", &popup])?;
        // bash ran refresh_labels without set -e: a window that closes
        // mid-refresh (a zero-second command pane) must not fail the open.
        p.refresh_labels(false)
    }
    fn create(&mut self, p: &Panes<Adapter>, raw: Option<Vec<u8>>) -> Result<()> {
        let names = tmux(&["list-panes", "-a", "-F", "#{@agent}"])?;
        let taken = names.lines().collect::<Vec<_>>();
        self.name = name_for("shell", self.dir, &p.env.home, &taken);
        let nonce = ta_core::ids::random_hex12().map_err(fail)?;
        self.gate = format!("tmux-agents-shell-{}-{nonce}", process::id());
        let (mut parent, mut label) = (String::new(), String::new());
        let exec = if let Some(raw) = raw {
            self.record.create(&raw).map_err(fail)?;
            if !self.owner.is_empty() {
                parent = crate::adapters::ensure_agent_id(p.tmux, &self.owner, false)
                    .ok_or(Error::Fail)?;
                label = p.pane_name(&self.owner);
            }
            // `/bin/bash "$here/tmux-shell-run"`, or its selected Rust unit.
            let run = crate::adapters::module::launcher("shell-run", "tmux-shell-run");
            let run = run
                .iter()
                .map(|a| q(&a.to_string_lossy()))
                .collect::<Vec<_>>();
            format!(
                "{} {} {} {} {}",
                run.join(" "),
                self.record.id,
                q(self.shell),
                self.secs,
                q(&self.record.dir.to_string_lossy())
            )
        } else {
            format!("{} -l", q(self.shell))
        };
        let command = format!("tmux wait-for {} && exec {exec}", self.gate);
        self.pane = self.spawn(p, &command)?;
        if !self.record.id.is_empty() {
            let (name, pane) = (&self.name, &self.pane);
            self.record
                .prepare(name, pane, &parent, &label, self.origin, self.dir)
                .map_err(fail)?;
        }
        self.install()
    }
    fn spawn(&self, p: &Panes<Adapter>, command: &str) -> Result<String> {
        let target = format!("={}", self.session);
        let window = format!("{target}:");
        let mut args = if p
            .tmux
            .run(&["has-session", "-t", &target])
            .is_ok_and(|o| o.status.success())
        {
            vec!["new-window", "-d", "-t", &window]
        } else {
            vec!["new-session", "-d", "-s", &self.session]
        };
        args.extend(["-n", &self.name, "-c", self.dir]);
        args.extend(["-P", "-F", "#{pane_id}", command]);
        tmux(&args)
    }
}
