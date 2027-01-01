use super::arguments::messaging as cli;
use super::peers::Adapter;
use crate::units::Outcome;
use std::{ffi::OsString, process::ExitCode};
use ta_core::names::format_given_name;
use ta_tmux::{
    lifecycle::RENAME_PROGRAM,
    panes::{Error, Host, Panes, Result},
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
    if args.iter().any(|a| a.to_str().is_none()) {
        return None;
    }
    let m = match cli::parse(cli::rename().override_help(USAGE), args) {
        Ok(m) => m,
        Err(code) => return Some(code),
    };
    let from = cli::last(&m, "from");
    let target = cli::last(&m, "NAME");
    let new = cli::last(&m, "NEW");
    let exact = m.get_flag("exact");
    if target.is_empty() || new.is_empty() {
        eprint!("{USAGE}");
        return Some(ExitCode::FAILURE);
    }
    HOST.run(from, |panes| rename(panes, target, new, exact))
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
    outln!("renamed to {new} ({pane})");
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
