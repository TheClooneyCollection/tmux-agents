//! `bin/tmux-agents-chain`: pick a project directory, start a chain in a
//! new window through `tmux-agents start chain` (or the custom
//! main-sequence command), then save the directory.
use crate::units::Outcome;
use launcher::Launcher;
use paths::{canonical, pwd};
use picker::pick;
use std::{
    env,
    ffi::{CString, OsStr, OsString},
    io::Write,
    os::unix::ffi::{OsStrExt, OsStringExt},
    os::unix::process::ExitStatusExt,
    path::Path,
    process::{Command, ExitCode, ExitStatus, Stdio},
};

mod launcher;
mod paths;
mod picker;
mod start;
#[cfg(test)]
mod start_tests;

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
        Err(e) => return Some(super::chain_args::report(&e, 2)),
        Ok(opts) => chain(opts).err().unwrap_or(0),
    };
    Some(ExitCode::from(code))
}

fn parse(args: &[OsString]) -> Result<Opts, clap::Error> {
    use super::chain_args::{self, projects};
    let m = chain_args::matches(projects::chain().bin_name("tmux-agents chain"), args)?;
    let value = |key: &str| m.get_one::<OsString>(key).cloned().unwrap_or_default();
    Ok(Opts {
        dir: m.get_one::<OsString>("DIR").cloned(),
        save: !m.get_flag("no-save"),
        worktrees: m.get_flag("include-worktrees"),
        target: value("target"),
        name: value("name"),
        resume: value("main-resume"),
        filter: value("filter"),
    })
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
    let (program, socket, agent) = (l.program.clone(), l.socket.clone(), l.agent.clone());
    let mut l = l;
    let server = start::Server {
        program: &program,
        socket: &socket,
        agent: &agent,
    };
    let pane = start::launch(&mut l, &server, &dir, &o)?;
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

    fn invalid(list: &[&str]) -> clap::error::ErrorKind {
        parse(&args(list)).err().unwrap().kind()
    }

    #[test]
    fn parse_matches_the_bash_loop() {
        use clap::error::ErrorKind::*;
        let o = parse(&args(&[
            "--no-save",
            "d",
            "--target",
            "s:1",
            "--filter",
            "q",
        ]));
        let o = o.unwrap();
        assert_eq!(
            (o.save, o.dir.unwrap(), o.target, o.filter),
            (false, "d".into(), "s:1".into(), "q".into())
        );
        assert_eq!(invalid(&["x", "-h"]), DisplayHelp);
        assert_eq!(invalid(&["--name", "--x"]), ValueValidation);
        assert_eq!(invalid(&["--name", ""]), ValueValidation);
        assert_eq!(invalid(&["--filter"]), InvalidValue);
        assert_eq!(invalid(&["-x"]), UnknownArgument);
        assert_eq!(invalid(&["a", "--", "b"]), UnknownArgument);
        assert_eq!(invalid(&["a", "b"]), UnknownArgument);
        let o = parse(&args(&["--save", "--no-save", "--save", "--", "-h"]));
        let o = o.unwrap();
        assert_eq!((o.save, o.dir.unwrap()), (true, "-h".into()));
        let o = parse(&args(&["--name", "a", "--name", "-b", "--no-save"])).unwrap();
        assert_eq!((o.save, o.name), (false, "-b".into()));
    }
}
