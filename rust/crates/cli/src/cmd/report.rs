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
mod native;
use crate::{fallback::bin_dir, units::Outcome};
use std::{
    ffi::OsString,
    io::{self, BufRead, IsTerminal},
    process::{Command, ExitCode, Stdio},
};
use ta_core::turn::{self, Tool, ToolStep};
type Result<T> = std::result::Result<T, u8>;

fn get(p: &str, key: &str) -> Result<String> {
    native::get(p, key)
}

fn fail(msg: &str) -> u8 {
    eprintln!("tmux-agent-report: {msg}");
    1
}

fn usage() -> u8 {
    eprint!("{USAGE}");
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
    // Preserve non-UTF-8 arguments through the original entry point, and
    // leave a call without `TMUX` to it too.
    if !native::init() {
        return None;
    }
    let args = args
        .iter()
        .map(|a| a.to_str())
        .collect::<Option<Vec<_>>>()?;
    Some(ExitCode::from(parse(&args).err().unwrap_or(0)))
}

fn value<'a>(args: &mut &[&'a str]) -> Result<&'a str> {
    let (v, tail) = args.split_first().ok_or(1)?;
    *args = tail;
    Ok(*v)
}

fn parse(mut args: &[&str]) -> Result<()> {
    let mut o = Options::default();
    while let Some((&key, rest)) = args.split_first() {
        if !key.starts_with('-') {
            break;
        }
        args = rest;
        let mut next = || value(&mut args);
        match key {
            "-h" | "--help" => {
                print!("{USAGE}");
                return Ok(());
            }
            "--agent-id" => o.agent = next()?,
            "--mission" => {
                o.mission = next()
                    .ok()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| fail("--mission needs an ID"))?
            }
            "--from" => o.from = next()?,
            "--pane" => o.pane = next()?,
            "--save-work" => o.save = true,
            "--perm" => o.perm = next()?,
            "--tool-start" => o.tool = Some(Tool::Start),
            "--tool-end" => o.tool = Some(Tool::End),
            "--asking" => o.tool = Some(Tool::Ask),
            "--codex-hook" => {
                let _ = io::copy(&mut io::stdin(), &mut io::sink());
                return Ok(());
            }
            "--needs-you" | "--waiting" | "--local" | "--local-done" => {
                if !o.modes.contains(&key) {
                    o.modes.push(key)
                }
            }
            "--turn-start" => o.turn = "start",
            "--turn-end" => o.turn = "end",
            "--codex-notify" => {
                o.json = next()?;
                o.turn = "end"
            }
            _ => return Err(usage()),
        }
    }
    dispatch(o, args)
}

fn dispatch(o: Options, args: &[&str]) -> Result<()> {
    let hook = o.tool.is_some() || !o.turn.is_empty() || !o.perm.is_empty();
    let mode = o.modes.first().copied().unwrap_or_default();
    if !o.mission.is_empty() && (hook || o.save || mode == "--local-done") {
        return Err(fail("--mission requires a progress report"));
    }
    if o.modes.len() > 1 || (!mode.is_empty() && hook) {
        return Err(usage());
    }
    match mode {
        "--local-done" => {
            if !args.is_empty() {
                return Err(usage());
            }
            fail("--local-done is no longer needed");
            return Ok(());
        }
        "--waiting" | "--local" => {
            fail(&format!("{mode} is deprecated; reporting progress"));
        }
        _ => (),
    }
    if let Some(tool) = o.tool {
        return hooks::tool_hook(o.pane, tool);
    }
    let text = args.join(" ");
    if (!hook && !o.save && text.is_empty()) || (o.save && !mode.is_empty()) {
        return Err(usage());
    }
    process(&o, hook, mode, &text)
}

fn process(o: &Options, hook: bool, mode: &str, text: &str) -> Result<()> {
    if !o.json.is_empty() && !hooks::live() {
        return Ok(());
    }
    native::ensure_ids()?;
    if o.perm.is_empty() {
        native::migrate_turn_state()?;
    }
    let (pane, rebound, user_input) = if o.json.is_empty() {
        (o.pane.to_owned(), "", false)
    } else {
        let Some(target) = hooks::route(o)? else {
            return Ok(());
        };
        target
    };
    let p = native::target(o.from, &pane)?;
    if p.is_empty() {
        return Ok(());
    }
    if !hook && !o.save {
        mission(&p, o.mission, text)?;
    }
    if mode == "--needs-you" {
        return attention(&p, &clean(text));
    }
    if get(&p, "shell")? == "1" {
        return Ok(());
    }
    if o.save {
        return native::save_work(&p);
    }
    if !o.turn.is_empty() {
        native::track(&p)?;
    }
    match o.turn {
        "start" => hooks::start(&p),
        "end" => hooks::end(&p, o, rebound, user_input),
        _ => report(&p, o.perm, text),
    }
}

fn clean(text: &str) -> String {
    text.replace(['\n', '\t'], " ").chars().take(60).collect()
}

fn report(p: &str, perm: &str, text: &str) -> Result<()> {
    match perm {
        "on" => {
            if turn::perm_on_applies(&get(p, "asking")?) {
                native::set_perm(p, true)?;
            }
        }
        "off" => {
            let since = get(p, "perm_since")?;
            native::set_perm(p, false)?;
            if !since.is_empty()
                && turn::perm_off_resumes(
                    &since,
                    &get(p, "state")?,
                    &get(p, "explicit_needs_you")?,
                    &get(p, "asking")?,
                )
            {
                native::set_working(p)?;
            }
        }
        _ => {
            if text.is_empty() {
                return Err(usage());
            }
            let text = clean(text);
            native::set_activity(p, &text)?;
            native::progress(p)?;
            println!("reported: {text}");
        }
    }
    Ok(())
}

fn mission(p: &str, id: &str, text: &str) -> Result<()> {
    let inherited = id.is_empty();
    let id = if inherited {
        get(p, "mission")?
    } else {
        id.to_owned()
    };
    if id.is_empty() {
        return Ok(());
    }
    let name = native::agent_name(p)?;
    let line: String = text
        .split(['\r', '\n'])
        .next()
        .unwrap_or_default()
        .replace('\t', " ")
        .chars()
        .take(240)
        .collect();
    if !Command::new(bin_dir().join("tmux-agents-mission"))
        .args(["log", "--from", &name, "--kind", "report", "--", &id, &line])
        .status()
        .is_ok_and(|s| s.success())
    {
        if !inherited {
            return Err(1);
        }
        eprintln!(
            "tmux-agent-report: warning: could not log inherited mission '{id}'; continuing report"
        );
    }
    Ok(())
}

fn attention(p: &str, text: &str) -> Result<()> {
    if get(p, "shell")? == "1" || get(p, "tracked")? != "1" {
        return Err(fail("--needs-you requires a tracked agent"));
    }
    if text.trim().is_empty() {
        return Err(usage());
    }
    native::needs_you(p, text)?;
    println!("needs you: {text}");
    Ok(())
}
