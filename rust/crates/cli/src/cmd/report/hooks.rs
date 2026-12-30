use super::*;
use ta_core::json::{self, Style, Value};
use ta_store::notes;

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
    let asking = tool == Tool::Start && turn::asks_question(&input());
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
    let marks = turn::Marks::parse(&out.stdout);
    let explicit =
        if marks.state == b"needs_you" && (!marks.perm_since.is_empty() || marks.asking == b"1") {
            get(p, "explicit_needs_you")?
        } else {
            String::new()
        };
    for step in turn::tool_plan(tool, asking, &marks, &explicit) {
        let body = match step {
            ToolStep::BeginTurn => r#"turn_begin "$1" message tool"#,
            ToolStep::ClearPerm => r#"agent_set_wait "$1" perm """#,
            ToolStep::SetWorking => r#"agent_set_state "$1" working"#,
            ToolStep::MarkAsking => {
                r#"tmux set-option -p -t "$1" @asking 1 \; set-option -p -t "$1" @attention_since "$(date +%s)""#
            }
            ToolStep::SetNeedsYou => r#"agent_set_state "$1" needs_you"#,
            ToolStep::UnsetAsking => r#"tmux set-option -pu -t "$1" @asking"#,
        };
        lib(body, &[p])?;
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
    let Some(n) = turn::notify_fields(o.json.as_bytes()) else {
        return Ok(None);
    };
    if n.kind != b"agent-turn-complete" || n.thread.is_empty() {
        return Ok(None);
    }
    target(o, n)
}

fn target(o: &Options, n: turn::Notify) -> Result<Option<(String, &'static str, bool)>> {
    let thread = String::from_utf8_lossy(&n.thread);
    let to = String::from_utf8_lossy(&n.to);
    let mut rebound = "";
    let mut suffix = String::new();
    let mut pane = String::new();
    if !o.agent.is_empty() {
        pane = lib(
            r#"valid_agent_id "$1" || exit 0; find_pane_by_id "$1""#,
            &[o.agent],
        )?;
        if pane.is_empty() {
            return Ok(None);
        }
        let known = get(&pane, "codex_thread")?;
        let recorded = lib(r#"record_get "$1" id"#, &[o.agent])?;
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

fn log_notify(thread: &str, to: &str, last_words: &[u8], suffix: &str) {
    let words = String::from_utf8_lossy(last_words);
    let _ = lib(
        r#"dir="/tmp/tmux-agents-$(id -u)"; { mkdir -p "$dir" && printf '%s %s to=%s %s%s\n' "$(date '+%F %T')" "$1" "${2:--}" "$3" "$4" >> "$dir/notify.log"; } 2>/dev/null || true"#,
        &[thread, to, &words, suffix],
    );
}

fn bind(p: &str, thread: &str) -> Result<()> {
    lib(
        r#"tmux set-option -p -t "$1" @codex_thread "$2""#,
        &[p, thread],
    )
    .map(drop)
}

fn lookup(thread: &str) -> Result<String> {
    let rows = lib("tmux list-panes -a -F '#{pane_id} #{@codex_thread}'", &[])?;
    Ok(rows
        .lines()
        .find_map(|line| {
            let mut fields = line.split_ascii_whitespace();
            let p = fields.next()?;
            (fields.next()? == thread).then(|| p.to_owned())
        })
        .unwrap_or_default())
}

fn resolve(thread: &str, to: &str) -> Result<String> {
    if lookup(thread)?.is_empty() {
        // A closed record prevents rebinding to another agent with the same label.
        let id = lib(
            r#"for rec in "$(sessions_dir)"/*; do
[[ -f $rec ]] && valid_agent_id "${rec##*/}" || continue
[[ $(record_get "${rec##*/}" id) == "$1" ]] || continue
echo "${rec##*/}"; break
done"#,
            &[thread],
        )?;
        if !id.is_empty() {
            let p = lib(r#"find_pane_by_id "$1""#, &[&id])?;
            if p.is_empty() {
                return Ok(p);
            }
            bind(&p, thread)?;
        } else if !to.is_empty() {
            let p = lib(r#"find_pane "$1""#, &[to])?;
            if !p.is_empty() && get(&p, "codex_thread")?.is_empty() {
                let known = lib(r#"record_get "$(pane_agent_id "$1")" id"#, &[&p])?;
                if known.is_empty() || known == thread {
                    bind(&p, thread)?;
                }
            }
        }
    }
    lookup(thread)
}

fn sync(p: &str, session: &str, claude: bool) -> Result<()> {
    let id = lib(r#"pane_agent_id "$1""#, &[p])?;
    if id.is_empty() {
        return Ok(());
    }
    let eligible = if claude {
        lib(r#"record_get "$1" kind"#, &[&id])? == "claude"
    } else {
        std::path::Path::new(&lib("sessions_dir", &[])?)
            .join(&id)
            .is_file()
    };
    if eligible && lib(r#"record_get "$1" id"#, &[&id])? != session {
        lib(r#"record_set "$1" id "$2""#, &[&id, session])?;
        let _ = Command::new(bin_dir().join("tmux-agents-project-sync"))
            .args(["--pane", p, session])
            .status();
    }
    Ok(())
}

pub(super) fn start(p: &str) -> Result<()> {
    let (kind, session) = turn::prompt_kind(&input()).ok_or(1)?;
    if !session.is_empty() {
        sync(p, &session, true)?;
    }
    lib(r#"turn_begin "$1" "$2" prompt"#, &[p, kind.as_str()])?;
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
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            .to_string();
        let reset = Command::new("tmux")
            .args(["set-option", "-pu", "-t", p, "@notes_digest_at", ";"])
            .args(["set-option", "-p", "-t", p, "@notes_idle_since", &now])
            .status()
            .map_err(|_| 127u8)?;
        if !reset.success() {
            return Err(reset.code().unwrap_or(1) as u8);
        }
    }
    lib(r#"turn_end "$1" "$2" "$3""#, &[p, o.json, rebound])?;
    let id = pane_agent_id(p).unwrap_or_default();
    crate::cmd::notes::start_digest(&bin_dir(), &id);
    Ok(())
}

/// `pane_agent_id`: `None` when tmux fails, as `$(...)` under `set -e`.
fn pane_agent_id(p: &str) -> Option<String> {
    let out = Command::new("tmux")
        .args(["display-message", "-p", "-t", p, "#{@agent_id}"])
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|out| out.status.success())?;
    Some(
        String::from_utf8_lossy(&out.stdout)
            .trim_end_matches('\n')
            .to_owned(),
    )
}

/// The prompt hook's `notes_summary` for a Claude receiver, else empty.
fn notes_summary(p: &str) -> Result<String> {
    let id = pane_agent_id(p).ok_or(1u8)?;
    let dir = crate::adapters::sessions_dir();
    let kind = ta_store::identity::record_get(&dir, &id, b"kind").unwrap_or_default();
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
    let paths = ta_store::paths::Paths::from_env();
    match notes::unread(&paths, &id, "0") {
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
