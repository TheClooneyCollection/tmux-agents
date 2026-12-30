use super::peers::Adapter;
use crate::units::Outcome;
use std::{ffi::OsString, path::PathBuf, process::ExitCode};
use ta_core::names::format_given_name;
use ta_store::paths::Paths;
use ta_tmux::{
    cmd::Tmux,
    lifecycle::{Hooks, RENAME_PROGRAM},
    panes::{Env, Error, Host, Panes, Result},
};
const HOST: Adapter = Adapter("tmux-rename");
const USAGE: &str = r#"usage: tmux-rename [--from ME] <agent> <new> [--exact]

Give a live agent a new name and update its saved label and peer labels.
With --from, rename yourself or a descendant. Without it, the user may rename
any agent. The renamed agent and its peers receive notices; use the new name
in later commands, including --from. There is no alias for the old name.

Short names are sanitised, then get the command-directory prefix; a matching prefix is kept.
--exact uses the name verbatim and requires letters, digits, . _ ~ or -;
existing live pane names are refused; closed names may be reused.

Setting: option @tmux_agents_name_format, env TMUX_AGENTS_NAME_FORMAT
(exact or prefixed; default prefixed). --exact overrides either setting.
"#;
pub fn run(args: &[OsString]) -> Outcome {
    let mut args = args.iter();
    let (mut from, mut target, mut new, mut exact) = ("", "", "", false);
    let fail = |msg: String| HOST.finish(Err(Error::Die(msg)));
    while let Some(arg) = args.next() {
        match arg.to_str()? {
            "-h" | "--help" => {
                print!("{USAGE}");
                return Some(ExitCode::SUCCESS);
            }
            "--from" => {
                from = match args.next() {
                    Some(v) if !v.is_empty() => v.to_str()?,
                    _ => return fail("--from needs an agent".into()),
                }
            }
            "--exact" => exact = true,
            s if s.starts_with('-') => return fail(format!("unknown option '{s}'")),
            s if target.is_empty() => target = s,
            s if new.is_empty() => new = s,
            _ => return fail("only an agent and a new name are allowed".into()),
        }
    }
    if target.is_empty() || new.is_empty() {
        eprint!("{USAGE}");
        return Some(ExitCode::FAILURE);
    }
    let tmux = Tmux::from_env_or_plain();
    let mut panes = Panes::new(&tmux, HOST, Env::from_env(HOST.0, from));
    HOST.finish(rename(&mut panes, target, new, exact))
}
fn rename(p: &mut Panes<Adapter>, target: &str, given: &str, exact: bool) -> Result<()> {
    p.tmux.require_tmux().map_err(Error::Die)?;
    super::peers::native::ensure_ids(p.tmux).map_err(|_| Error::Fail)?;
    let pane = p.resolve_pane(target)?;
    p.require_agent_pane(&pane)?;
    if !p.env.from_pane.is_empty() {
        let caller = p.resolve_pane(&p.env.from_pane)?;
        p.require_agent_pane(&caller)?;
        if caller != pane && !p.pane_is_descendant(&pane, &caller, "") {
            return Err(Error::Die(format!(
                "'{target}' is not you or your descendant"
            )));
        }
    }
    let new = formatted(p, &pane, given, exact)?;
    if let Err(e) = p.rename_agent(&pane, &new) {
        if let Error::Die(msg) = e {
            eprintln!("{RENAME_PROGRAM}: {msg}")
        }
        return Err(Error::Fail);
    }
    println!("renamed to {new} ({pane})");
    Ok(())
}

fn formatted(p: &mut Panes<Adapter>, pane: &str, given: &str, exact: bool) -> Result<String> {
    let kind = p.host.name_kind(pane);
    let dir = p
        .tmux
        .command()
        .args(["display-message", "-p", "-t", pane, "#{pane_current_path}"])
        .stderr(std::process::Stdio::inherit())
        .output()
        .map(|o| o.stdout)
        .unwrap_or_default();
    let dir = String::from_utf8_lossy(&dir);
    let format = (!exact).then(|| {
        ta_tmux::options::settings(Some(p.tmux))
            .get(
                std::env::var_os("TMUX_AGENTS_NAME_FORMAT").as_deref(),
                "@tmux_agents_name_format",
                "prefixed",
            )
            .to_string_lossy()
            .into_owned()
    });
    format_given_name(
        &kind,
        dir.trim_end_matches('\n'),
        &p.env.home,
        given,
        exact,
        format.as_deref(),
    )
    .map_err(|e| Error::Die(e.to_string()))
}

impl Hooks for Adapter {
    fn sessions_dir(&self) -> PathBuf {
        Paths::from_env().sessions_dir()
    }
    fn save_work(&mut self, pane: &str) -> Result<()> {
        crate::adapters::save_work(pane).map_err(|_| Error::Fail)
    }
    fn registry_sync(&mut self) -> Result<()> {
        crate::adapters::registry_sync().map_err(|_| Error::Fail)
    }
    fn migrate_ids_locked(&mut self) -> Result<()> {
        let t = Tmux::from_env_or_plain();
        ta_store::identity::migrate_agent_ids_locked(
            &mut crate::adapters::Real(&t),
            &self.sessions_dir(),
            None,
        )
        .map_err(|e| {
            eprintln!("{e}");
            Error::Fail
        })
    }
    fn ensure_id_locked(&mut self, pane: &str) -> Result<String> {
        let t = Tmux::from_env_or_plain();
        ta_store::identity::ensure_agent_id_locked(
            &mut crate::adapters::Real(&t),
            &self.sessions_dir(),
            pane.as_bytes(),
            "",
            false,
        )
        .ok_or(Error::Fail)
    }
    fn record_set(&mut self, aid: &str, key: &str, value: &str) -> Result<()> {
        crate::adapters::record_set(aid, key.as_bytes(), value.as_bytes()).map_err(|_| Error::Fail)
    }
    fn notice(&mut self, pane: &str, text: &str) -> Result<()> {
        // `"$ask" --system-notice`: the tmux-ask launcher's unit selection.
        let argv = crate::adapters::module::launcher("ask", "tmux-ask");
        if std::process::Command::new(&argv[0])
            .args(&argv[1..])
            .args(["--system-notice", pane, text])
            .status()
            .is_ok_and(|s| s.success())
        {
            Ok(())
        } else {
            Err(Error::Fail)
        }
    }
    fn codex_home(&mut self, kind: &str) -> bool {
        let t = Some(Tmux::from_env_or_plain());
        let homes =
            ta_tmux::options::codex_homes(t.as_ref(), &mut ta_tmux::options::settings(t.as_ref()));
        ta_core::codex_homes::home_for(&homes, kind.as_ref()).is_some()
    }
}
