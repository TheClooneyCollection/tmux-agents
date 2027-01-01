//! Startup prompt checks and launch-time pane inspection:
//! `chain_prompt_input`, `chain_claude_prompt`, `launch_startup_observer`,
//! the tmux and process half of `pane_agent_command` and
//! `process_codex_home`.

use crate::cmd::Tmux;
use std::ffi::{OsStr, OsString};
use std::os::unix::{ffi::OsStringExt, process::CommandExt};
use std::process::{Command, Stdio};
use ta_core::launch::{self, PaneSnapshot, ProcessHost};

/// `$(...)`: stdout without its trailing newlines.
fn trimmed(mut out: Vec<u8>) -> Vec<u8> {
    while out.last() == Some(&b'\n') {
        out.pop();
    }
    out
}

/// `$(tmux display-message -p -t PANE FORMAT)`, `None` when tmux fails.
fn display(tmux: &Tmux, pane: &OsStr, format: &str) -> Option<Vec<u8>> {
    let args: [&OsStr; 5] = [
        "display-message".as_ref(),
        "-p".as_ref(),
        "-t".as_ref(),
        pane,
        format.as_ref(),
    ];
    tmux.checked(&args).ok().map(trimmed)
}

/// `$(tmux capture-pane -p [-e] -t PANE)`.
fn capture(tmux: &Tmux, pane: &OsStr, escapes: bool) -> Option<Vec<u8>> {
    let mut args: Vec<&OsStr> = vec!["capture-pane".as_ref(), "-p".as_ref()];
    if escapes {
        args.push("-e".as_ref());
    }
    args.extend(["-t".as_ref(), pane]);
    tmux.checked(&args).ok().map(trimmed)
}

/// `pane_agent_id`.
pub fn pane_agent_id(tmux: &Tmux, pane: &OsStr) -> Option<OsString> {
    display(tmux, pane, "#{@agent_id}").map(OsString::from_vec)
}

/// Digits only, as Perl's `/\A[0-9]+\z/`; the value is compared numerically.
fn digits(value: &str) -> Option<u128> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let value = value.trim_start_matches('0');
    if value.is_empty() {
        return Some(0);
    }
    // Beyond any screen: never equal to a real row or column.
    Some(value.parse().unwrap_or(u128::MAX))
}

/// Perl's numeric value of an all-digit SGR code.
fn code_value(code: &str) -> u128 {
    digits(code).unwrap_or(0)
}

/// One `capture-pane -e` line: its characters and whether each is dim.
/// `None` is a Perl `exit 1`: a control character or a malformed colour.
fn scan_line(line: &str, dim: &mut bool, keep: bool, out: &mut Vec<(char, bool)>) -> Option<()> {
    let mut rest = line;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("\x1b[") {
            let n = after
                .bytes()
                .take_while(|b| b.is_ascii_digit() || *b == b';' || *b == b':')
                .count();
            if after[n..].starts_with('m') {
                sgr(&after[..n], dim)?;
                rest = &after[n + 1..];
                continue;
            }
        }
        let c = rest.chars().next()?;
        rest = &rest[c.len_utf8()..];
        if c < ' ' || c == '\x7f' {
            return None;
        }
        if keep {
            out.push((c, *dim));
        }
    }
    Some(())
}

/// The SGR parameters of one `\e[...m`, tracking only dim.
fn sgr(params: &str, dim: &mut bool) -> Option<()> {
    // Perl's `split /;/, $1, -1` of an empty string is empty: a reset.
    let mut params: Vec<&str> = if params.is_empty() {
        vec!["0"]
    } else {
        params.split(';').collect()
    };
    params.reverse();
    while let Some(param) = params.pop() {
        // Colon colour subparameters are one attribute, never dim or reset.
        let code = code_value(param.split(':').next().unwrap_or(""));
        if code == 38 || code == 48 || code == 58 {
            if !param.contains(':') {
                let mode = params.pop()?;
                let count = match mode {
                    "5" => 1,
                    "2" => 3,
                    _ => return None,
                };
                if params.len() < count {
                    return None;
                }
                params.truncate(params.len() - count);
            }
        } else if code == 0 || code == 22 {
            *dim = false;
        } else if code == 2 {
            *dim = true;
        }
    }
    Some(())
}

/// The screen check of `chain_prompt_input`: the cursor's row holds
/// `glyph`, then a blank and exactly `expected` undimmed, with the cursor
/// right after it and only dim text or blanks beyond. `screen` is
/// `capture-pane -p -e` output; `row` and `column` come from tmux.
pub fn prompt_input_matches(
    screen: &[u8],
    row: &str,
    column: &str,
    glyph: &[u8],
    expected: &[u8],
) -> bool {
    let (Some(row), Some(column)) = (digits(row), digits(column)) else {
        return false;
    };
    let (Ok(glyph), Ok(expected)) = (std::str::from_utf8(glyph), std::str::from_utf8(expected))
    else {
        return false;
    };
    let Some(cells) = cursor_cells(screen, row) else {
        return false;
    };
    let chars: Vec<char> = cells.iter().map(|&(c, _)| c).collect();
    let blank = |c: char| c == ' ' || c == '\u{a0}';
    let lead_max = chars.iter().take_while(|&&c| blank(c)).count();
    let glyph: Vec<char> = glyph.chars().collect();
    // `\A([ \x{a0}]*)\Q$glyph\E`, with greedy backtracking.
    let Some(lead) = (0..=lead_max)
        .rev()
        .find(|&k| chars[k..].starts_with(&glyph))
    else {
        return false;
    };
    let start = lead + 2;
    if chars.get(start - 1).is_some_and(|&c| !blank(c)) {
        return false;
    }
    let expected: Vec<char> = expected.chars().collect();
    // capture-pane trims trailing blanks, so a bare glyph can be empty input.
    if column != (start + expected.len()) as u128 {
        return false;
    }
    let mut input = Vec::new();
    for (i, &(c, dimmed)) in cells.iter().enumerate().skip(start) {
        if i < start + expected.len() {
            if dimmed {
                return false;
            }
            input.push(c);
        } else if !(dimmed || blank(c)) {
            // Cursor cells and padding may have a background but no dim.
            return false;
        }
    }
    input == expected
}

/// The cells of the cursor's line, `row` counted from 0, with whether each
/// is dim; `None` when a line is not UTF-8 or does not scan.
fn cursor_cells(screen: &[u8], row: u128) -> Option<Vec<(char, bool)>> {
    // `printf '%s\n' "$screen"`: trailing newlines were already removed.
    let mut screen = screen;
    while screen.last() == Some(&b'\n') {
        screen = &screen[..screen.len() - 1];
    }
    let mut dim = false;
    let mut cells: Vec<(char, bool)> = Vec::new();
    for (number, line) in (1u128..).zip(screen.split(|&b| b == b'\n')) {
        let line = std::str::from_utf8(line).ok()?;
        scan_line(line, &mut dim, number == row + 1, &mut cells)?;
        if number == row + 1 {
            break;
        }
    }
    Some(cells)
}

/// `chain_prompt_input PANE IDENTITY GLYPH [EXPECTED]`. Checks the cursor's
/// input line, never old prompts in scrollback, a replacement pane or
/// copy mode.
pub fn chain_prompt_input(
    tmux: &Tmux,
    pane: &OsStr,
    identity: &OsStr,
    glyph: &[u8],
    expected: &[u8],
) -> bool {
    if identity.is_empty() || pane_agent_id(tmux, pane).as_deref() != Some(identity) {
        return false;
    }
    let Some(position) = display(tmux, pane, "#{pane_in_mode}:#{cursor_y}:#{cursor_x}") else {
        return false;
    };
    let position = String::from_utf8_lossy(&position).into_owned();
    // `case "$position" in 0:*:*)`.
    let Some(rest) = position.strip_prefix("0:") else {
        return false;
    };
    let Some((row, column)) = rest.split_once(':') else {
        return false;
    };
    let Some(screen) = capture(tmux, pane, true) else {
        return false;
    };
    prompt_input_matches(&screen, row, column, glyph, expected)
}

/// `chain_claude_prompt PANE IDENTITY`: an empty `❯` prompt that is not
/// Claude's trust selector.
pub fn chain_claude_prompt(tmux: &Tmux, pane: &OsStr, identity: &OsStr) -> bool {
    if !chain_prompt_input(tmux, pane, identity, "❯".as_bytes(), b"") {
        return false;
    }
    match capture(tmux, pane, false) {
        Some(screen) => !launch::claude_trust_dialog(&String::from_utf8_lossy(&screen)),
        None => false,
    }
}

/// `launch_startup_observer KIND PANE`: watch folder trust in the
/// background, detached from this process's terminal.
pub fn launch_startup_observer(
    tmux: &Tmux,
    kind: &OsStr,
    homes: &OsStr,
    pane: &OsStr,
) -> std::io::Result<()> {
    if !launch::full_agent_kind(kind, homes) {
        return Ok(());
    }
    let agent_id = pane_agent_id(tmux, pane).unwrap_or_default();
    let Some(args) =
        launch::startup_observer_args(kind, homes, pane, &agent_id, std::process::id())
    else {
        return Ok(());
    };
    detached(&args).spawn().map(drop)
}

/// ARGV with null stdio in a session of its own, so the pane's hangup never
/// reaches it: `nohup` without the program.
pub fn detached(argv: &[OsString]) -> Command {
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // SAFETY: setsid is async-signal-safe and touches no parent memory.
    unsafe {
        cmd.pre_exec(|| Ok(rustix::process::setsid().map(drop)?));
    }
    cmd
}

/// `process_codex_home PID`: the matched process's own `CODEX_HOME`, never
/// the caller's. Unreadable environments give `None`.
pub fn process_codex_home(pid: &str) -> Option<OsString> {
    let value = if cfg!(target_os = "linux") {
        launch::codex_home_from_environ(&std::fs::read(format!("/proc/{pid}/environ")).ok()?)
    } else if cfg!(target_os = "macos") {
        let output = Command::new("ps")
            .args(["-E", "-p", pid, "-o", "command="])
            .stderr(Stdio::null())
            .output()
            .ok()?;
        launch::codex_home_from_ps(&output.stdout)
    } else {
        None
    };
    value.map(OsString::from_vec)
}

/// The live half of [`ProcessHost`]: `ps` and `process_codex_home`.
/// Records and Codex homes come from the caller.
pub struct LiveProcesses<K, H> {
    pub record_kind: K,
    pub codex_homes: H,
}

impl<K: FnMut(&str) -> String, H: FnMut() -> OsString> ProcessHost for LiveProcesses<K, H> {
    fn record_kind(&mut self, id: &str) -> String {
        (self.record_kind)(id)
    }

    fn codex_homes(&mut self) -> OsString {
        (self.codex_homes)()
    }

    fn processes(&mut self) -> Option<String> {
        let output = Command::new("ps")
            .args(["-axo", "pid=,ppid=,comm="])
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    }

    fn process_codex_home(&mut self, pid: &str) -> Option<OsString> {
        process_codex_home(pid)
    }
}

/// `pane_agent_command PANE [--detect]`: the agent kind, `kind (exited)`,
/// or the raw foreground command; with `detect`, `kind|pid`. `Err` is the
/// exit status: 1 no match, 2 inspection failed.
pub fn pane_agent_command(
    tmux: &Tmux,
    pane: &OsStr,
    detect: bool,
    host: &mut impl ProcessHost,
) -> Result<String, i32> {
    let snapshot = display(tmux, pane, launch::PANE_SNAPSHOT_FORMAT).ok_or(2)?;
    let snapshot = PaneSnapshot::parse(&String::from_utf8_lossy(&snapshot));
    launch::pane_agent_command(&snapshot, detect, host)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each fixture's result is the original Perl check's exit status.
    fn check(screen: &[u8], row: &str, column: &str, glyph: &str, expected: &str) -> bool {
        prompt_input_matches(screen, row, column, glyph.as_bytes(), expected.as_bytes())
    }

    // codex-startup.sh

    #[test]
    fn codex_startup_claude_choice_resembles_prompt() {
        let dialog =
            " Accessing workspace:\n\n ❯ \x1b[2mNo, exit\x1b[0m\n   Yes, I trust this folder";
        assert!(check(dialog.as_bytes(), "2", "3", "❯", ""));
    }

    #[test]
    fn codex_startup_manual_choice_reaches_prompt() {
        assert!(check("›".as_bytes(), "0", "2", "›", ""));
        assert!(check(
            "› \x1b[2mType here\x1b[0m".as_bytes(),
            "0",
            "2",
            "›",
            ""
        ));
        assert!(check(
            "› x \x1b[48;5;4m \x1b[0m".as_bytes(),
            "0",
            "3",
            "›",
            "x"
        ));
        assert!(check("\x1b[m›".as_bytes(), "00", "02", "›", ""));
        assert!(check("\u{a0} ›\u{a0}x".as_bytes(), "0", "5", "›", "x"));
    }

    #[test]
    fn codex_startup_typed_input_is_not_an_empty_prompt() {
        assert!(check("› hi".as_bytes(), "0", "4", "›", "hi"));
        assert!(!check("› hi".as_bytes(), "0", "4", "›", ""));
        assert!(!check("› later".as_bytes(), "0", "2", "›", ""));
        assert!(!check("› \x1b[2mx".as_bytes(), "0", "3", "›", "x"));
        assert!(!check("›x".as_bytes(), "0", "3", "›", "x"));
        assert!(!check("›".as_bytes(), "5", "2", "›", ""));
        assert!(!check("›".as_bytes(), "x", "2", "›", ""));
    }

    #[test]
    fn codex_startup_dim_state_follows_sgr_parameters() {
        assert!(check("\x1b[2m› \x1b[22mx".as_bytes(), "0", "3", "›", "x"));
        assert!(!check("\x1b[2m\n› x".as_bytes(), "1", "3", "›", "x"));
        assert!(!check("\x1b[0;2;38;5;1m› x".as_bytes(), "0", "3", "›", "x"));
        let colours = "\x1b[38:5:2m› \x1b[38;2;1;2;3;2mdim";
        assert!(check(colours.as_bytes(), "0", "2", "›", ""));
        assert!(!check("\x1b[38;5m›".as_bytes(), "0", "2", "›", ""));
        assert!(!check("\x1b[38m›".as_bytes(), "0", "2", "›", ""));
    }

    #[test]
    fn codex_startup_never_submits_into_unreadable_screens() {
        assert!(!check("\x1b[1A›".as_bytes(), "0", "2", "›", ""));
        assert!(!check("x\ty\n›".as_bytes(), "1", "2", "›", ""));
        assert!(!check(b"\xff\n\xe2\x80\xba", "1", "2", "›", ""));
        // Lines after the cursor row are never read.
        assert!(check(b"\xe2\x80\xba\n\xff", "0", "2", "›", ""));
        assert!(check("›".as_bytes(), "0", "2", "", ""));
        assert!(!prompt_input_matches(
            b"\xe2\x80\xba",
            "0",
            "2",
            b"\xff",
            b""
        ));
    }
}
