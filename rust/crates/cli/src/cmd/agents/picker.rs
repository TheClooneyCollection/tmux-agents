use super::chip;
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
mod list;
mod preview;
mod ui;

const HOST: Adapter = Adapter("tmux-agents");

fn var(k: &str) -> String {
    env::var(k).unwrap_or_default()
}

/// `tmux-agents` (this binary or its test stub) as a quoted shell line.
fn here() -> String {
    crate::self_exe::self_line("tmux-agents")
}

fn tm(a: &[&str]) -> Result<String> {
    let o = ta_tmux::cmd::command()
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
}

pub fn run(args: &[OsString]) -> Outcome {
    let a = args
        .iter()
        .map(|v| v.to_str())
        .collect::<Option<Vec<_>>>()?;
    let mode = a.first().copied().unwrap_or("");
    let arg = a.get(1).copied().unwrap_or("");
    HOST.finish(match mode {
        "--list" | "--initial-list" => {
            return match list::list(&mut list::Live, mode == "--initial-list") {
                Ok(code) => code,
                Err(e) => HOST.finish(Err(e)),
            }
        }
        "--toggle" | "--toggle-scope" => {
            list::toggle(&mut list::Live, View::parse(arg), mode == "--toggle")
        }
        "--preview-loop" => preview::refresh(),
        "--preview-info" => preview::live(a.get(1)?),
        "--command-info" => preview::command(a.get(1)?),
        "--closed-info" => preview::closed(a.get(1)?),
        "--dismiss" => actions::dismiss(&mut actions::Live, a.get(1)?),
        "--view" => actions::attach(&mut actions::Live, &a[1..]),
        _ => ui::open(&a),
    })
}

pub(super) const PROJECTION: &str = "P\t#{pane_id}\t#{?@agent,#{@agent},-}\t#{pane_dead}\t#{?@perm_since,#{@perm_since},-}\t#{?@state,#{@state},-}\t#{?@parent,#{@parent},-}\t#{session_name}\t#{?@activity,#{@activity},-}\t#{pane_current_path}\t#{session_name}:#{window_index}\t#{?@attention_since,#{@attention_since},-}\t#{?@msg_waiting_since,#{@msg_waiting_since},-}\t#{window_id}\t#{?@agent_id,#{@agent_id},-}\t#{@state_since}\t#{@worked}\t#{@last_turn}\t#{@turns}\t#{@turn_start}\t#{@started}\t#{?@member,#{@member},0}\t#{?@tracked,#{@tracked},0}\t#{?@shell,#{@shell},0}\t#{?@shell_origin_window,#{@shell_origin_window},-}\t#{?@shell_command_id,#{@shell_command_id},-}\t#{?@shell_command,#{@shell_command},-}\t#{?@shell_status,#{@shell_status},-}\t#{?@codex_startup_wait,1,0}";

#[cfg(test)]
mod tests {
    use super::*;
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
