//! `chain_profile_pick` from `bin/tmux-agents-chain-profile.sh` (M151
//! T97e4): an fzf choice among saved profiles. Empty when the picker does
//! not apply. fzf draws on /dev/tty; our stdout stays untouched.
use super::shell::{is_tty, trimmed, Ctx, Res};
use std::{
    ffi::{OsStr, OsString},
    io::Write,
    os::unix::{
        ffi::{OsStrExt, OsStringExt},
        fs::PermissionsExt,
        process::ExitStatusExt,
    },
    path::PathBuf,
    process::Stdio,
};

const SCRIPT: &str = "tmux-agents-chain-profile";
const HEADER: &str = "--header=Enter: start chain with this profile, Esc: cancel";

/// `"$script" ARGS 2>/dev/null`, its raw stdout; `None` when it fails.
fn profile(cx: &Ctx, args: &[&OsStr]) -> Option<Vec<u8>> {
    let mut cmd = cx.command(cx.here.join(SCRIPT));
    cmd.args(args).stdin(Stdio::inherit()).stderr(Stdio::null());
    let out = cmd.output().ok()?;
    out.status.success().then_some(out.stdout)
}

/// `command -v fzf` on the launcher's `PATH`.
fn have_fzf(cx: &Ctx) -> bool {
    let path = cx.var("PATH").unwrap_or_default();
    std::env::split_paths(&path).any(|dir| {
        let dir = if dir.as_os_str().is_empty() {
            PathBuf::from(".")
        } else {
            dir
        };
        dir.join("fzf")
            .metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    })
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

/// Perl's `/--model\s+(\S+)/` capture.
fn model(args: &[u8]) -> Option<&[u8]> {
    (0..args.len()).find_map(|i| {
        let rest = args[i..].strip_prefix(b"--model")?;
        let gap = rest.iter().take_while(|&&b| is_space(b)).count();
        let word = rest[gap..].iter().take_while(|&&b| !is_space(b)).count();
        (gap > 0 && word > 0).then(|| &rest[gap..gap + word])
    })
}

/// The lines `perl -n` reads.
fn lines(text: &[u8]) -> impl Iterator<Item = &[u8]> {
    let empty = text.is_empty();
    let text = text.strip_suffix(b"\n").unwrap_or(text);
    text.split(|&b| b == b'\n').filter(move |_| !empty)
}

/// The Perl summary of `show NAME`: `role agent[ model]` joined by ` · `,
/// as `$(...)` keeps it.
fn summary(show: &[u8]) -> Vec<u8> {
    let mut parts = Vec::new();
    for line in lines(show) {
        let mut fields: Vec<&[u8]> = line.split(|&b| b == b'\t').collect();
        while fields.last().is_some_and(|f| f.is_empty()) {
            fields.pop();
        }
        let field = |i: usize| fields.get(i).copied().unwrap_or_default();
        let mut part = [field(0), b" ", field(1)].concat();
        if let Some(m) = model(field(2)) {
            part.extend([b" ", m].concat());
        }
        parts.push(part);
    }
    trimmed(parts.join(" · ".as_bytes())).into_vec()
}

/// The fzf rows and the 1-based row of the default profile.
fn rows(cx: &Ctx, names: &[u8], default: &[u8]) -> (Vec<u8>, usize) {
    let (mut rows, mut index, mut start) = (Vec::new(), 0, 1);
    for name in names.split(|&b| b == b'\n').filter(|n| !n.is_empty()) {
        index += 1;
        let show = profile(cx, &[OsStr::new("show"), OsStr::from_bytes(name)]);
        let mut text = show.map(|s| summary(&s)).unwrap_or_default();
        if name == default {
            start = index;
            text = [b"(default) ", &text[..]].concat();
        }
        rows.extend([name, b"\t", &text, b"\n"].concat());
    }
    (rows, start)
}

/// fzf's exit status and stdout.
fn fzf(cx: &Ctx, rows: &[u8], start: usize) -> Res<(i32, Vec<u8>)> {
    let mut preview = OsString::from("\"");
    preview.push(cx.here.join(SCRIPT));
    preview.push("\" show {1} | column -t -s \"$(printf '\\t')\"");
    let mut cmd = cx.command("fzf");
    cmd.args(["--delimiter=\t", "--with-nth=1,2", "--no-multi"])
        .args(["--prompt=chain profile> ", HEADER, "--bind"])
        .arg(format!("load:pos({start})"))
        .arg("--preview")
        .arg(preview)
        .arg("--preview-window=right,60%,wrap")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    let Ok(mut child) = cmd.spawn() else {
        eprintln!("start chain: fzf failed (exit 127), nothing created");
        return Err(1);
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(rows);
    }
    let out = child.wait_with_output().map_err(|_| 1u8)?;
    let rc = match (out.status.code(), out.status.signal()) {
        (Some(code), _) => code,
        (None, Some(signal)) => 128 + signal,
        _ => 1,
    };
    Ok((rc, out.stdout))
}

/// `chain_profile_pick [force]`; `force` also picks over a saved default.
pub fn pick(cx: &Ctx, force: bool) -> Res<OsString> {
    if !is_tty(0) || !is_tty(1) || !have_fzf(cx) {
        return Ok(OsString::new());
    }
    let Some(names) = profile(cx, &[OsStr::new("list")]) else {
        return Ok(OsString::new());
    };
    let names = trimmed(names).into_vec();
    if names
        .split(|&b| b == b'\n')
        .filter(|n| !n.is_empty())
        .count()
        < 2
    {
        return Ok(OsString::new());
    }
    let default = profile(cx, &[OsStr::new("default")]).unwrap_or_default();
    let default = trimmed(default).into_vec();
    if !force && !default.is_empty() {
        return Ok(OsString::new());
    }
    let (rows, start) = rows(cx, &names, &default);
    let (rc, choice) = fzf(cx, &rows, start)?;
    let message = match rc {
        0 => {
            let choice = trimmed(choice).into_vec();
            let name = choice.split(|&b| b == b'\t').next().unwrap_or_default();
            if !name.is_empty() {
                return Ok(OsStr::from_bytes(name).to_owned());
            }
            "no profile chosen".to_owned()
        }
        1 | 130 => "cancelled, nothing created".to_owned(),
        _ => format!("fzf failed (exit {rc}), nothing created"),
    };
    eprintln!("start chain: {message}");
    Err(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summaries_match_the_perl_one_liner() {
        let show =
            b"main\tclaude\t\nworker\tcodex\t--model gpt-6.3-astra -c x\nrunner\tclaude\t--model\n";
        let want = "main claude · worker codex gpt-6.3-astra · runner claude";
        assert_eq!(summary(show), want.as_bytes());
        assert_eq!(summary(b""), b"");
        assert_eq!(summary(b"\n"), b" ");
        assert_eq!(model(b"x--modelz --model  m"), Some(&b"m"[..]));
        assert_eq!(model(b"--model "), None);
    }
}
