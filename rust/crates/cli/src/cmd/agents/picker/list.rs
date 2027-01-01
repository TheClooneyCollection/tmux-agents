//! The picker's row listing (`--list`, `--initial-list`) and its view
//! toggles over [`PickerList`].
mod live;
#[cfg(test)]
mod tests;

use super::View;
use std::process::ExitCode;
use ta_tmux::{
    panes::{Error, Result},
    ports::PickerList,
};

/// The 1-based row (after the header) for the agent named NAME, as fzf's
/// `pos()` wants it, or nothing when no row is that agent.
pub(super) fn position(rows: &[u8], name: &[u8]) -> String {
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

/// The rows for the view in `FZF_PROMPT`. `Ok(None)` declines, leaving
/// mixed list/render selections to the original pipeline.
pub(super) fn list(p: &mut dyn PickerList, initial: bool) -> Result<Option<ExitCode>> {
    let view = View::parse(&p.var("FZF_PROMPT"));
    let render = ["LIST_PREVIEW", "LIST_BOARD", "LIST_CHIP"]
        .iter()
        .any(|k| p.var(k) == "1");
    if !p.var("BOARD_HINT").is_empty() || render {
        return Ok(None);
    }
    if !initial {
        p.require()?;
    }
    p.ensure_ids().map_err(|_| Error::Fail)?;
    let client = p.var("TMUX_AGENTS_LIST_CLIENT");
    let (rows, code) = p.rows(view.mode(), view.scope(), &client);
    write_rows(p, rows, code, initial)
}

/// Print the rows NUL separated; the first listing also records where the
/// selected agent sits, and prints nothing when building failed.
fn write_rows(
    p: &mut dyn PickerList,
    mut rows: Vec<u8>,
    code: ExitCode,
    initial: bool,
) -> Result<Option<ExitCode>> {
    let success = code == ExitCode::SUCCESS;
    if initial && success {
        while rows.last() == Some(&10) {
            rows.pop();
        }
        let file = p.var("TMUX_AGENTS_SELECT_FILE");
        let at = position(&rows, p.var("TMUX_AGENTS_SELECT").as_bytes());
        if !file.is_empty() && p.write(&file, &at).is_err() {
            return Err(Error::Fail);
        }
    }
    rows.iter_mut().filter(|b| **b == 30).for_each(|b| *b = 0);
    if !initial || success {
        let _ = p.out(&rows);
    }
    Ok(Some(code))
}

/// ctrl-a (MODE) or ctrl-t: flip one view dimension and reload. The sub
/// or all choice is remembered for the next picker.
pub(super) fn toggle(p: &mut dyn PickerList, mut view: View, mode: bool) -> Result<()> {
    if mode {
        view.all = !view.all;
        p.tmux(&["set-option", "-g", "@tmux_agents_list_mode", view.mode()])?;
    } else {
        view.windows = !view.windows;
    }
    let exe = crate::self_exe::shell_line(&p.viewer());
    let line = format!("change-prompt({})+reload({exe} --list)\n", view.prompt());
    p.print(&line);
    Ok(())
}
