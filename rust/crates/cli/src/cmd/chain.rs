//! `bin/tmux-agents-chain`: pick a project directory, start a chain in a
//! new window through `tmux-agents start chain` (or the custom
//! main-sequence command), then save the directory.
use crate::units::Outcome;
use launcher::{launch, Launcher};
use paths::{canonical, pwd};
use picker::pick;
use std::{
    env,
    ffi::{CString, OsStr, OsString},
    io::Write,
    os::unix::ffi::{OsStrExt, OsStringExt},
    os::unix::process::ExitStatusExt,
    path::{Path, PathBuf},
    process::{Command, ExitCode, ExitStatus, Stdio},
};

const USAGE: &str = r"Usage: tmux-agents chain [dir] [--no-save] [--target session[:index]] [--name name]

Start a chain in a new tmux window. With no dir, pick from $PWD (default)
then configured projects and optionally scanned Git repos using fzf.
An explicit dir skips the picker. Paths under HOME are displayed with ~.
Without a terminal or fzf, warn and use $PWD. Esc cancels without saving.
Print the new pane ID to stdout. Without --target, run inside tmux and
focus the new window. With --target, leave the new window detached.
Successful launches save the directory unless --no-save is given.

Options:
  --include-worktrees  include scanned repos whose .git is a file
  --no-save       do not add the directory to the projects file
  --save          save the canonical directory (default; compatibility option)
  --filter QUERY  choose with fzf noninteractively
  --main-resume ID resume only the selected main
  --target        destination session, optionally with a window index
  --name          window name (default: directory basename)
  -h, --help      show this help
  --              treat remaining arguments as the directory

Environment:
  TMUX_MAIN_SEQUENCE_AGENT   when set, custom shell command sent to a new window
                             when unset, delegate to tmux-agents start chain --new-window
  TMUX_MAIN_SEQUENCE_CONFIG  projects file (default: tmux-agents projects config; legacy fallback)
  TMUX_MAIN_SEQUENCE_SOCKET  named tmux socket, passed with -L
  TMUX_CHAIN_SCAN_ROOT       scan Git repos at depths 1 and 2 (unset: no scan)
                             skip worktrees by default; stop at any repo

Saved paths use ~ for HOME. Existing paths are resolved relative to the
current directory for deduplication; blank lines and comments are ignored.
";

mod launcher;
mod paths;
mod picker;

type Bytes = Vec<u8>;
/// A failure exit status, its message already printed.
type Res<T> = Result<T, u8>;

#[derive(Default)]
struct Opts {
    dir: Option<OsString>,
    save: bool,
    worktrees: bool,
    target: OsString,
    name: OsString,
    resume: OsString,
    filter: OsString,
}

pub fn run(args: &[OsString]) -> Outcome {
    let code = match parse(args) {
        Ok(None) => {
            print!("{USAGE}");
            0
        }
        Err(message) => {
            err(&[
                b"tmux-agents chain: ",
                &message[..],
                b"\n",
                USAGE.as_bytes(),
            ]
            .concat());
            2
        }
        Ok(Some(opts)) => chain(opts).err().unwrap_or(0),
    };
    Some(ExitCode::from(code))
}

/// The argument loop; `Ok(None)` is help.
fn parse(args: &[OsString]) -> Result<Option<Opts>, Bytes> {
    let mut o = Opts {
        save: true,
        ..Opts::default()
    };
    let mut it = args.iter();
    let only = || b"only one directory is allowed".to_vec();
    while let Some(arg) = it.next() {
        let flag = arg.as_bytes();
        match flag {
            b"-h" | b"--help" => return Ok(None),
            b"--include-worktrees" => o.worktrees = true,
            b"--save" => o.save = true,
            b"--no-save" => o.save = false,
            b"--target" | b"--name" | b"--main-resume" | b"--filter" => {
                let value = it
                    .next()
                    .filter(|v| !v.is_empty() && !v.as_bytes().starts_with(b"--"));
                let value = value.ok_or_else(|| [flag, b" requires a value"].concat())?;
                *match flag {
                    b"--target" => &mut o.target,
                    b"--name" => &mut o.name,
                    b"--main-resume" => &mut o.resume,
                    _ => &mut o.filter,
                } = value.clone();
            }
            b"--" => break,
            _ if flag.starts_with(b"-") => return Err([b"unknown option: ", flag].concat()),
            _ if o.dir.is_some() => return Err(only()),
            _ => o.dir = Some(arg.clone()),
        }
    }
    for arg in it {
        if o.dir.is_some() {
            return Err(only());
        }
        o.dir = Some(arg.clone());
    }
    Ok(Some(o))
}

fn err(bytes: &[u8]) {
    let _ = std::io::stderr().write_all(bytes);
}

fn fail<T>(message: &str) -> Res<T> {
    eprintln!("tmux-agents chain: {message}");
    Err(1)
}

fn code(status: ExitStatus) -> u8 {
    match (status.code(), status.signal()) {
        (Some(code), _) => code as u8,
        (None, Some(signal)) => 128 + signal as u8,
        _ => 1,
    }
}

/// `$(...)`: stdout without trailing newlines.
fn trimmed(mut out: Bytes) -> Bytes {
    while out.last() == Some(&b'\n') {
        out.pop();
    }
    out
}

fn var(key: &str) -> Bytes {
    env::var_os(key).unwrap_or_default().into_vec()
}

fn os(bytes: &[u8]) -> &OsStr {
    OsStr::from_bytes(bytes)
}

fn chain(o: Opts) -> Res<()> {
    let l = Launcher::new()?;
    let dir = o.dir.clone().map_or_else(pwd, OsString::into_vec);
    if dir.is_empty() {
        return fail("directory must not be empty");
    }
    let Some(dir) = canonical(&dir) else {
        return fail("directory does not exist or is inaccessible");
    };
    if dir.contains(&b'\n') {
        return fail("directory names containing newlines are not supported");
    }
    let dir = match o.dir {
        Some(_) => dir,
        None => match pick(&l, dir, &o)? {
            Some(dir) => dir,
            None => return Ok(()),
        },
    };
    let in_tmux = l.tmux_env.clone().unwrap_or_else(|| var("TMUX"));
    if o.target.is_empty() && in_tmux.is_empty() {
        return fail("run inside tmux or specify --target session[:index]");
    }
    let pane = launch(&l, &dir, &o)?;
    if o.save {
        let status = l.config("save").arg(os(&dir)).status().map_or(127, code);
        if status != 0 {
            return Err(status);
        }
    }
    let _ = std::io::stdout().write_all(&[&pane[..], b"\n"].concat());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    fn invalid(list: &[&str]) -> Bytes {
        parse(&args(list)).err().unwrap()
    }

    #[test]
    fn parse_matches_the_bash_loop() {
        let o = parse(&args(&[
            "--no-save",
            "d",
            "--target",
            "s:1",
            "--filter",
            "q",
        ]));
        let o = o.unwrap().unwrap();
        assert_eq!(
            (o.save, o.dir.unwrap(), o.target, o.filter),
            (false, "d".into(), "s:1".into(), "q".into())
        );
        assert!(parse(&args(&["x", "-h"])).unwrap().is_none());
        assert_eq!(invalid(&["--name", "--x"]), b"--name requires a value");
        assert_eq!(invalid(&["--name", ""]), b"--name requires a value");
        assert_eq!(invalid(&["--filter"]), b"--filter requires a value");
        assert_eq!(invalid(&["-x"]), b"unknown option: -x");
        assert_eq!(invalid(&["a", "--", "b"]), b"only one directory is allowed");
        assert_eq!(invalid(&["a", "b"]), b"only one directory is allowed");
        let o = parse(&args(&["--save", "--no-save", "--save", "--", "-h"]));
        let o = o.unwrap().unwrap();
        assert_eq!((o.save, o.dir.unwrap()), (true, "-h".into()));
    }
}
