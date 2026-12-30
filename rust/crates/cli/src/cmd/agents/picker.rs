use super::chip::{self, module};
use crate::{cmd::peers::Adapter, units::Outcome};
use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, Write},
    path::PathBuf,
    process::{Command, Stdio},
};
use ta_tmux::{
    options,
    panes::{Error, Result},
};

mod actions;
mod preview;
mod ui;

const HOST: Adapter = Adapter("tmux-agents");

fn var(k: &str) -> String {
    env::var(k).unwrap_or_default()
}

fn here() -> String {
    let path = crate::fallback::bin_dir();
    env::current_dir()
        .unwrap_or_default()
        .join(path)
        .display()
        .to_string()
}

fn tm(a: &[&str]) -> Result<String> {
    let o = Command::new("tmux")
        .args(a)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|_| Error::Fail)?;
    if !o.status.success() {
        return Err(Error::Fail);
    }
    Ok(String::from_utf8_lossy(&o.stdout)
        .trim_end_matches('\n')
        .into())
}

fn check(c: &mut Command) -> Result<()> {
    if c.status().is_ok_and(|s| s.success()) {
        Ok(())
    } else {
        Err(Error::Fail)
    }
}

#[derive(Default)]

struct View {
    all: bool,
    windows: bool,
}

impl View {
    fn parse(prompt: &str) -> Self {
        Self {
            all: prompt.starts_with("all"),
            windows: prompt.contains("all windows>"),
        }
    }
    fn mode(&self) -> &str {
        if self.all {
            "all"
        } else {
            "sub"
        }
    }
    fn scope(&self) -> &str {
        if self.windows {
            "all"
        } else {
            "window"
        }
    }
    fn prompt(&self) -> String {
        format!(
            "{} · {}> ",
            if self.all { "all" } else { "agents" },
            if self.windows {
                "all windows"
            } else {
                "this window"
            }
        )
    }
    fn toggle(mut self, mode: bool) -> Result<()> {
        if mode {
            self.all = !self.all;
            tm(&["set-option", "-g", "@tmux_agents_list_mode", self.mode()])?;
        } else {
            self.windows = !self.windows;
        }
        println!(
            "change-prompt({})+reload('{}/tmux-agents' --list)",
            self.prompt(),
            here()
        );
        Ok(())
    }
}

pub fn run(args: &[OsString]) -> Outcome {
    let a = args
        .iter()
        .map(|v| v.to_str())
        .collect::<Option<Vec<_>>>()?;
    let mode = a.first().copied().unwrap_or("");
    let arg = a.get(1).copied().unwrap_or("");
    if matches!(mode, "--preview-info" | "--closed-info") && !module::selected("render") {
        return None;
    }
    HOST.finish(match mode {
        "--list" | "--initial-list" => return list(mode == "--initial-list"),
        "--toggle" | "--toggle-scope" => View::parse(arg).toggle(mode == "--toggle"),
        "--preview-loop" => preview::refresh(),
        "--preview-info" => preview::live(a.get(1)?),
        "--command-info" => preview::command(a.get(1)?),
        "--closed-info" => preview::closed(a.get(1)?),
        "--dismiss" => actions::dismiss(a.get(1)?),
        "--view" => actions::attach(&a[1..]),
        _ => ui::open(&a),
    })
}

fn position(rows: &[u8], name: &[u8]) -> String {
    let needle = [name, b" "].concat();
    for (i, row) in rows.split(|&b| b == 30).enumerate().skip(1) {
        let matched = if row.contains(&31) {
            row.split(|&b| b == 31).nth(1) == Some(name)
        } else {
            let rest = row.splitn(2, |&b| b == b' ').nth(1).unwrap_or(row);
            rest.trim_ascii_start().starts_with(&needle)
                || row
                    .split(|&b| b == 10)
                    .skip(1)
                    .any(|line| line.starts_with(&needle))
        };
        if matched {
            return format!("{i}\n");
        }
    }
    String::new()
}

fn ensure_ids() -> Result<()> {
    ta_store::identity::ensure_agent_ids(
        &mut crate::adapters::Plain,
        &crate::adapters::sessions_dir(),
        None,
    )
    .map_err(|e| {
        eprintln!("{e}");
        Error::Fail
    })
}

fn list(initial: bool) -> Outcome {
    // Outside tmux the launcher's `require_python3` comes first, and
    // fzf-required.sh asserts its message.
    if !initial && var("TMUX").is_empty() && !crate::adapters::python3_on_path() {
        let die = Error::Die("Python 3.9+ is required (python3 not found on PATH)".into());
        return HOST.finish(Err(die));
    }
    // Leave mixed list/render selections to the original pipeline.
    let view = View::parse(&var("FZF_PROMPT"));
    if !var("BOARD_HINT").is_empty()
        || ["LIST_PREVIEW", "LIST_BOARD", "LIST_CHIP"]
            .iter()
            .any(|k| var(k) == "1")
        || !module::selected("list")
        || !module::selected("render")
    {
        return None;
    }
    if !initial {
        if let Err(e) = chip::require_tmux() {
            return HOST.finish(Err(e));
        }
    }
    if let Err(e) = ensure_ids() {
        return HOST.finish(Err(e));
    }
    let out = module::command("list-build")
        .arg(crate::adapters::sessions_dir())
        .args([
            PROJECTION,
            view.mode(),
            view.scope(),
            &var("TMUX_AGENTS_LIST_CLIENT"),
        ])
        .stderr(Stdio::inherit())
        .output()
        .ok()?;
    write_rows(out, initial)
}

fn write_rows(out: std::process::Output, initial: bool) -> Outcome {
    let mut rows = out.stdout;
    if initial && out.status.success() {
        while rows.last() == Some(&10) {
            rows.pop();
        }
        let file = var("TMUX_AGENTS_SELECT_FILE");
        if !file.is_empty()
            && fs::write(file, position(&rows, var("TMUX_AGENTS_SELECT").as_bytes())).is_err()
        {
            return HOST.finish(Err(Error::Fail));
        }
    }
    rows.iter_mut().filter(|b| **b == 30).for_each(|b| *b = 0);
    if !initial || out.status.success() {
        let _ = io::stdout().write_all(&rows);
    }
    Some(std::process::ExitCode::from(
        out.status.code().unwrap_or(1) as u8
    ))
}

const PROJECTION: &str = "P\t#{pane_id}\t#{?@agent,#{@agent},-}\t#{pane_dead}\t#{?@perm_since,#{@perm_since},-}\t#{?@state,#{@state},-}\t#{?@parent,#{@parent},-}\t#{session_name}\t#{?@activity,#{@activity},-}\t#{pane_current_path}\t#{session_name}:#{window_index}\t#{?@attention_since,#{@attention_since},-}\t#{?@msg_waiting_since,#{@msg_waiting_since},-}\t#{window_id}\t#{?@agent_id,#{@agent_id},-}\t#{@state_since}\t#{@worked}\t#{@last_turn}\t#{@turns}\t#{@turn_start}\t#{@started}\t#{?@member,#{@member},0}\t#{?@tracked,#{@tracked},0}\t#{?@shell,#{@shell},0}\t#{?@shell_origin_window,#{@shell_origin_window},-}\t#{?@shell_command_id,#{@shell_command_id},-}\t#{?@shell_command,#{@shell_command},-}\t#{?@shell_status,#{@shell_status},-}\t#{?@codex_startup_wait,1,0}";

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn returns_to_exact_full_name_after_header() {
        assert_eq!(
            position(
                b"H\x1e%1\x1fworker-2\x1fworker\x1e%2\x1fworker\x1fother\x1e",
                b"worker"
            ),
            "2\n"
        );
        assert_eq!(position(b"H\x1e%1 worker-2 info\x1e", b"worker"), "");
        assert_eq!(position(b"H\x1e%1\nworker info\x1e", b"worker"), "1\n");
    }
    #[test]
    fn prompt_preserves_both_dimensions() {
        for all in [true, false] {
            for windows in [true, false] {
                let parsed = View::parse(&View { all, windows }.prompt());
                assert_eq!((parsed.all, parsed.windows), (all, windows));
            }
        }
    }
}
