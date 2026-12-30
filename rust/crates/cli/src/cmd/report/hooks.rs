use super::*;
use crate::adapters::{record_set, sessions_dir};
use crate::turn_state::{self as turn, Event};
use ta_core::json::{self, Style, Value};
use ta_store::{identity, notes};

mod pane;
use pane::{agent_id, option, record, tmux};

fn input() -> Vec<u8> {
    let mut buf = vec![];
    if !io::stdin().is_terminal() {
        let _ = io::stdin().lock().read_until(0, &mut buf);
    }
    buf
}

pub(super) fn tool_hook(p: &str, tool: Tool) -> Result<()> {
    if p.is_empty() {
        return Err(usage());
    }
    let asking = tool == Tool::Start && ta_core::turn::asks_question(&input());
    let Ok(out) = Command::new("tmux")
        .args([
            "display-message",
            "-p",
            "-t",
            p,
            "#{@perm_since}|#{@asking}|#{@state}|#{@tracked}|#{@turn_began}",
        ])
        .output()
    else {
        return Ok(());
    };
    if !out.status.success() {
        return Ok(());
    }
    let marks = ta_core::turn::Marks::parse(&out.stdout);
    let explicit =
        if marks.state == b"needs_you" && (!marks.perm_since.is_empty() || marks.asking == b"1") {
            option(p, "explicit_needs_you")?
        } else {
            String::new()
        };
    for step in ta_core::turn::tool_plan(tool, asking, &marks, &explicit) {
        run_step(p, step)?;
    }
    Ok(())
}

/// One tool hook step, failing as its lib.sh statement did under `set -e`.
fn run_step(p: &str, step: ToolStep) -> Result<()> {
    match step {
        ToolStep::BeginTurn => {
            let begin = Event::Start {
                kind: "message",
                source: "tool",
            };
            turn::event(p, &begin)?
        }
        ToolStep::ClearPerm => turn::work(p, "perm", "", "")?,
        ToolStep::SetWorking => turn::work(p, "state", "working", "")?,
        ToolStep::MarkAsking => tmux(&[
            &["set-option", "-p", "-t", p, "@asking", "1", ";"],
            &[
                "set-option",
                "-p",
                "-t",
                p,
                "@attention_since",
                &pane::now(),
            ],
        ])?,
        ToolStep::SetNeedsYou => turn::work(p, "state", "needs_you", "")?,
        ToolStep::UnsetAsking => tmux(&[&["set-option", "-pu", "-t", p, "@asking"]])?,
    }
    Ok(())
}

pub(super) fn live() -> bool {
    Command::new("tmux")
        .arg("list-sessions")
        .output()
        .is_ok_and(|out| out.status.success())
}

pub(super) fn route(o: &Options) -> Result<Option<(String, &'static str, bool)>> {
    if !live() {
        return Ok(None);
    }
    let Some(n) = ta_core::turn::notify_fields(o.json.as_bytes()) else {
        return Ok(None);
    };
    if n.kind != b"agent-turn-complete" || n.thread.is_empty() {
        return Ok(None);
    }
    target(o, n)
}

fn target(o: &Options, n: ta_core::turn::Notify) -> Result<Option<(String, &'static str, bool)>> {
    let thread = String::from_utf8_lossy(&n.thread);
    let to = String::from_utf8_lossy(&n.to);
    let mut rebound = "";
    let mut suffix = String::new();
    let mut pane = String::new();
    if !o.agent.is_empty() {
        if ta_core::ids::valid_agent_id(o.agent) {
            pane = pane::find(o.agent, "#{pane_id} #{@agent_id}")?;
        }
        if pane.is_empty() {
            return Ok(None);
        }
        let known = option(&pane, "codex_thread")?;
        let recorded = record(o.agent, "id")?;
        (rebound, suffix) = binding_change(&thread, &known, &recorded);
        bind(&pane, &thread)?;
    }
    log_notify(&thread, &to, &n.last_words, &suffix);
    if pane.is_empty() {
        pane = resolve(&thread, &to)?;
    }
    if pane.is_empty() {
        return Ok(None);
    }
    sync(&pane, &thread, false)?;
    Ok(Some((
        pane,
        rebound,
        n.user_input == b"1" && !o.agent.is_empty(),
    )))
}

/// Append one line to `/tmp/tmux-agents-UID/notify.log`; errors are ignored.
fn log_notify(thread: &str, to: &str, last_words: &[u8], suffix: &str) {
    let words = String::from_utf8_lossy(last_words);
    // SAFETY: getuid has no preconditions.
    let dir = format!("/tmp/tmux-agents-{}", unsafe { libc::getuid() });
    let to = if to.is_empty() { "-" } else { to };
    let line = format!("{} {thread} to={to} {words}{suffix}\n", pane::stamp());
    let _ = std::fs::create_dir_all(&dir).and_then(|()| {
        let mut log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(format!("{dir}/notify.log"))?;
        io::Write::write_all(&mut log, line.as_bytes())
    });
}

fn bind(p: &str, thread: &str) -> Result<()> {
    tmux(&[&["set-option", "-p", "-t", p, "@codex_thread", thread]])
}

fn lookup(thread: &str) -> Result<String> {
    pane::find(thread, "#{pane_id} #{@codex_thread}")
}

/// The first session record, in glob order, whose `id` is `thread`.
fn recorded(thread: &str) -> Result<String> {
    let mut names: Vec<String> = std::fs::read_dir(sessions_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| ta_core::ids::valid_agent_id(n))
        .collect();
    names.sort();
    for name in names {
        if record(&name, "id")? == thread {
            return Ok(name);
        }
    }
    Ok(String::new())
}

fn resolve(thread: &str, to: &str) -> Result<String> {
    if lookup(thread)?.is_empty() {
        // A closed record prevents rebinding to another agent with the same label.
        let id = recorded(thread)?;
        if !id.is_empty() {
            let p = pane::find(&id, "#{pane_id} #{@agent_id}")?;
            if p.is_empty() {
                return Ok(p);
            }
            bind(&p, thread)?;
        } else if !to.is_empty() {
            let p = pane::find(to, "#{pane_id} #{@agent}")?;
            if !p.is_empty() && option(&p, "codex_thread")?.is_empty() {
                let known = record(&pane::agent_id_quiet(&p), "id")?;
                if known.is_empty() || known == thread {
                    bind(&p, thread)?;
                }
            }
        }
    }
    lookup(thread)
}

fn sync(p: &str, session: &str, claude: bool) -> Result<()> {
    let id = agent_id(p)?;
    if id.is_empty() {
        return Ok(());
    }
    let eligible = if claude {
        record(&id, "kind")? == "claude"
    } else {
        sessions_dir().join(&id).is_file()
    };
    if eligible && record(&id, "id")? != session {
        record_set(&id, b"id", session.as_bytes())?;
        let _ = Command::new(bin_dir().join("tmux-agents-project-sync"))
            .args(["--pane", p, session])
            .status();
    }
    Ok(())
}

pub(super) fn start(p: &str) -> Result<()> {
    let (kind, session) = ta_core::turn::prompt_kind(&input()).ok_or(1)?;
    if !session.is_empty() {
        sync(p, &session, true)?;
    }
    let begin = Event::Start {
        kind: kind.as_str(),
        source: "prompt",
    };
    turn::event(p, &begin)?;
    let summary = notes_summary(p)?;
    if !summary.is_empty() {
        let context = json::dumps(&Value::String(summary), Style::Compact);
        println!(
            r#"{{"hookSpecificOutput":{{"hookEventName":"UserPromptSubmit","additionalContext":{context}}}}}"#
        );
    }
    Ok(())
}

pub(super) fn end(p: &str, o: &Options, rebound: &str, user_input: bool) -> Result<()> {
    if user_input {
        tmux(&[
            &["set-option", "-pu", "-t", p, "@notes_digest_at", ";"],
            &[
                "set-option",
                "-p",
                "-t",
                p,
                "@notes_idle_since",
                &pane::now(),
            ],
        ])?;
    }
    let end = Event::End {
        json: o.json,
        rebound,
    };
    turn::event(p, &end)?;
    let id = pane::agent_id_quiet(p);
    crate::cmd::notes::start_digest(&bin_dir(), &id);
    Ok(())
}

/// The prompt hook's `notes_summary` for a Claude receiver, else empty.
fn notes_summary(p: &str) -> Result<String> {
    let id = agent_id(p)?;
    let kind = identity::record_get(&sessions_dir(), &id, b"kind").unwrap_or_default();
    if kind != b"claude" {
        return Ok(String::new());
    }
    let name = Command::new("tmux")
        .args(["display-message", "-p", "-t", p, "#{@agent}"])
        .stderr(Stdio::null())
        .output()
        .map(|out| out.stdout)
        .unwrap_or_default();
    let name = String::from_utf8_lossy(&name);
    match notes::unread(&ta_store::paths::Paths::from_env(), &id, "0") {
        Ok(found) => Ok(notes::summary(&found, name.trim_end_matches('\n'))
            .trim_end_matches('\n')
            .to_owned()),
        Err(e) => {
            if let Some(message) = e.message() {
                eprintln!("{message}");
            }
            Err(e.status())
        }
    }
}

fn binding_change(thread: &str, known: &str, recorded: &str) -> (&'static str, String) {
    if known == thread && recorded == thread {
        return ("", String::new());
    }
    let previous = if !known.is_empty() && known != thread {
        known
    } else {
        recorded
    };
    let rebound = if !previous.is_empty() && previous != thread {
        "rebound"
    } else {
        ""
    };
    let source = if previous.is_empty() { "-" } else { previous };
    (rebound, format!(" rebound from {source}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_bindings_are_logged_without_marking_a_thread_switch() {
        assert_eq!(binding_change("t", "t", "t"), ("", String::new()));
        for (pane, record, source) in [("", "", "-"), ("t", "", "-"), ("", "t", "t")] {
            assert_eq!(
                binding_change("t", pane, record),
                ("", format!(" rebound from {source}"))
            );
        }
    }

    #[test]
    fn stale_pane_takes_priority_over_stale_record() {
        for (pane, record, source) in [
            ("old", "older", "old"),
            ("t", "old", "old"),
            ("", "old", "old"),
        ] {
            assert_eq!(
                binding_change("t", pane, record),
                ("rebound", format!(" rebound from {source}"))
            );
        }
    }
}
