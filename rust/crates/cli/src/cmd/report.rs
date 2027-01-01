const USAGE: &str = r#"usage: tmux-agent-report [--from ME] [--mission ID] "what you're doing now"
       tmux-agent-report [--from ME] --needs-you "reason"
       tmux-agent-report --pane PANE --perm on|off
       tmux-agent-report --pane PANE --tool-start|--tool-end|--asking
       tmux-agent-report --pane PANE --turn-start|--turn-end
       tmux-agent-report [--agent-id ID] --codex-notify JSON

Progress reports start work. Turn ends show idle (top level) or done (sub
agent). --needs-you preserves attention until a non-notice turn or report.
Legacy --waiting and --local are progress reports; --local-done is a no-op.
"#;

mod hooks;
mod live;
mod native;
#[cfg(test)]
mod tests;
use super::arguments::messaging::{self as cli, ordered, ordered::End};
use crate::units::Outcome;
use clap::ArgMatches;
use std::{
    ffi::OsString,
    io::{self, BufRead, IsTerminal},
    process::{ExitCode, Stdio},
};
use ta_core::turn::{self, Tool, ToolStep};
use ta_tmux::ports::Report;
type Result<T> = std::result::Result<T, u8>;

fn fail(r: &mut dyn Report, msg: &str) -> u8 {
    r.err(&format!("tmux-agent-report: {msg}\n"));
    1
}

fn usage(r: &mut dyn Report) -> u8 {
    r.err(USAGE);
    1
}

#[derive(Default)]
struct Options<'a> {
    pane: &'a str,
    from: &'a str,
    mission: &'a str,
    agent: &'a str,
    json: &'a str,
    perm: &'a str,
    turn: &'a str,
    tool: Option<Tool>,
    save: bool,
    modes: Vec<&'a str>,
}

pub fn run(args: &[OsString]) -> Outcome {
    // Preserve non-UTF-8 arguments through the original entry point.
    let words = args
        .iter()
        .map(|a| a.to_str())
        .collect::<Option<Vec<_>>>()?;
    let mut live = live::Live::new(native::init(), native::PROGRAM, "", ());
    let code = parse(&mut live, args, &words).err().unwrap_or(0);
    Some(ExitCode::from(code))
}

fn parse(r: &mut dyn Report, args: &[OsString], words: &[&str]) -> Result<()> {
    let (m, end) = ordered::parse(cli::report(), args, &["--codex-hook"], |_, _| false);
    if ordered::values(&m, "mission")
        .iter()
        .any(|(_, v)| v.is_empty())
    {
        return Err(fail(r, "--mission needs an ID"));
    }
    match end {
        End::Help(_) => r.print(USAGE),
        End::Version(_, line) => r.print(&line),
        End::Stop(_) => r.drain(),
        End::Missing(i) if words[i] == "--mission" => return Err(fail(r, "--mission needs an ID")),
        End::Missing(_) => return Err(1),
        End::Bad(i, explain) => {
            if explain {
                ordered::explain(cli::report(), &args[i]);
            }
            return Err(usage(r));
        }
        End::Dash(_) => return Err(usage(r)),
        End::Text(i) => return dispatch(r, options(&m), &words[i..]),
    }
    Ok(())
}

/// The option given last of `ids`.
fn latest<'i>(m: &ArgMatches, ids: &[&'i str]) -> Option<&'i str> {
    let given = ids
        .iter()
        .filter_map(|id| Some((ordered::last_at(m, id)?, *id)));
    given.max().map(|(_, id)| id)
}

fn options(m: &ArgMatches) -> Options<'_> {
    let text = |id| ordered::value(m, id).and_then(|v| v.to_str()).unwrap_or("");
    let mut modes: Vec<_> = ["--needs-you", "--waiting", "--local", "--local-done"]
        .into_iter()
        .filter_map(|key| Some((ordered::last_at(m, &key[2..])?, key)))
        .collect();
    modes.sort();
    Options {
        pane: text("pane"),
        from: text("from"),
        mission: text("mission"),
        agent: text("agent-id"),
        json: text("codex-notify"),
        perm: text("perm"),
        turn: match latest(m, &["turn-start", "turn-end", "codex-notify"]) {
            Some("turn-start") => "start",
            Some(_) => "end",
            None => "",
        },
        tool: latest(m, &["tool-start", "tool-end", "asking"]).map(|id| match id {
            "tool-start" => Tool::Start,
            "tool-end" => Tool::End,
            _ => Tool::Ask,
        }),
        save: m.get_flag("save-work"),
        modes: modes.into_iter().map(|(_, key)| key).collect(),
    }
}

fn dispatch(r: &mut dyn Report, o: Options, args: &[&str]) -> Result<()> {
    let hook = o.tool.is_some() || !o.turn.is_empty() || !o.perm.is_empty();
    let mode = o.modes.first().copied().unwrap_or_default();
    if !o.mission.is_empty() && (hook || o.save || mode == "--local-done") {
        return Err(fail(r, "--mission requires a progress report"));
    }
    if o.modes.len() > 1 || (!mode.is_empty() && hook) {
        return Err(usage(r));
    }
    match mode {
        "--local-done" => {
            if !args.is_empty() {
                return Err(usage(r));
            }
            fail(r, "--local-done is no longer needed");
            return Ok(());
        }
        "--waiting" | "--local" => {
            fail(r, &format!("{mode} is deprecated; reporting progress"));
        }
        _ => (),
    }
    if let Some(tool) = o.tool {
        if o.pane.is_empty() {
            return Err(usage(r));
        }
        return r.tool(o.pane, tool);
    }
    let text = args.join(" ");
    if (!hook && !o.save && text.is_empty()) || (o.save && !mode.is_empty()) {
        return Err(usage(r));
    }
    process(r, &o, hook, mode, &text)
}

fn process(r: &mut dyn Report, o: &Options, hook: bool, mode: &str, text: &str) -> Result<()> {
    if !o.json.is_empty() && !r.live() {
        return Ok(());
    }
    r.ensure_ids()?;
    if o.perm.is_empty() {
        r.migrate()?;
    }
    let (pane, rebound, user_input) = if o.json.is_empty() {
        (o.pane.to_owned(), String::new(), false)
    } else {
        let Some(target) = r.notify(o.json, o.agent)? else {
            return Ok(());
        };
        target
    };
    let p = r.target(o.from, &pane)?;
    if p.is_empty() {
        return Ok(());
    }
    if !hook && !o.save {
        mission(r, &p, o.mission, text)?;
    }
    if mode == "--needs-you" {
        return attention(r, &p, &clean(text));
    }
    if r.get(&p, "shell")? == "1" {
        return Ok(());
    }
    if o.save {
        return r.save_work(&p);
    }
    if !o.turn.is_empty() {
        r.track(&p)?;
    }
    match o.turn {
        "start" => r.turn_start(&p),
        "end" => r.turn_end(&p, o.json, &rebound, user_input),
        _ => report(r, &p, o.perm, text),
    }
}

fn clean(text: &str) -> String {
    text.replace(['\n', '\t'], " ").chars().take(60).collect()
}

fn report(r: &mut dyn Report, p: &str, perm: &str, text: &str) -> Result<()> {
    match perm {
        "on" => {
            if turn::perm_on_applies(&r.get(p, "asking")?) {
                r.set_perm(p, true)?;
            }
        }
        "off" => {
            let since = r.get(p, "perm_since")?;
            r.set_perm(p, false)?;
            if !since.is_empty()
                && turn::perm_off_resumes(
                    &since,
                    &r.get(p, "state")?,
                    &r.get(p, "explicit_needs_you")?,
                    &r.get(p, "asking")?,
                )
            {
                r.set_working(p)?;
            }
        }
        _ => {
            if text.is_empty() {
                return Err(usage(r));
            }
            let text = clean(text);
            r.set_activity(p, &text)?;
            r.progress(p)?;
            r.print(&format!("reported: {text}\n"));
        }
    }
    Ok(())
}

fn mission(r: &mut dyn Report, p: &str, id: &str, text: &str) -> Result<()> {
    let inherited = id.is_empty();
    let id = if inherited {
        r.get(p, "mission")?
    } else {
        id.to_owned()
    };
    if id.is_empty() {
        return Ok(());
    }
    let name = r.agent_name(p)?;
    let line: String = text
        .split(['\r', '\n'])
        .next()
        .unwrap_or_default()
        .replace('\t', " ")
        .chars()
        .take(240)
        .collect();
    if !r.mission_log(&name, &id, &line) {
        if !inherited {
            return Err(1);
        }
        r.err(&format!(
            "tmux-agent-report: warning: could not log inherited mission '{id}'; continuing report\n"
        ));
    }
    Ok(())
}

fn attention(r: &mut dyn Report, p: &str, text: &str) -> Result<()> {
    if r.get(p, "shell")? == "1" || r.get(p, "tracked")? != "1" {
        return Err(fail(r, "--needs-you requires a tracked agent"));
    }
    if text.trim().is_empty() {
        return Err(usage(r));
    }
    r.needs_you(p, text)?;
    r.print(&format!("needs you: {text}\n"));
    Ok(())
}
