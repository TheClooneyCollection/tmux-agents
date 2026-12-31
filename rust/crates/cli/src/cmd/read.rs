use super::arguments::messaging as cli;
use crate::units::Outcome;
use std::{ffi::OsString, fs, io, process::ExitCode};
use ta_store::{messages, paths::Paths};

pub fn run(args: &[OsString]) -> Outcome {
    if args.len() > 1 && !matches!(args[0].to_str(), Some("-h" | "--help")) {
        return fail("usage: tmux-read <id>");
    }
    if args.first().is_some_and(|a| a.to_str().is_none()) {
        return None;
    }
    let m = match cli::parse(cli::read().override_help("Usage: tmux-read <id>"), args) {
        Ok(m) => m,
        Err(code) => return Some(code),
    };
    let id = cli::last(&m, "ID");
    let valid = id.strip_prefix(['r', 'm']).is_some_and(|tail| {
        tail.len() == 12 && tail.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    });
    if !valid {
        return fail(&format!("invalid message ID '{id}'"));
    }
    let root = Paths::from_env().state_root();
    let mut files = Vec::new();
    for socket in fs::read_dir(root.parent()?).into_iter().flatten().flatten() {
        if socket.file_name().as_encoded_bytes().starts_with(b".") {
            continue;
        }
        let dir = socket.path().join("messages");
        // find does not descend through a symlink, but the file test follows its parents.
        if !dir.is_symlink() {
            if let Err(e) = messages::prune(&dir) {
                eprintln!("find: {}: {e}", dir.display());
                return Some(ExitCode::FAILURE);
            }
        }
        let path = dir.join(format!("{id}.txt"));
        if path.is_file() && !path.is_symlink() {
            files.push(path)
        }
    }
    match files.as_slice() {
        [] => fail(&format!(
            "message '{id}' not found (missing or pruned after 7 days)"
        )),
        [file] => match fs::File::open(file)
            .and_then(|mut f| io::copy(&mut f, &mut io::stdout().lock()))
        {
            Ok(_) => Some(ExitCode::SUCCESS),
            Err(e) => {
                eprintln!("cat: {}: {e}", file.display());
                Some(ExitCode::FAILURE)
            }
        },
        _ => fail(&format!("message ID '{id}' is ambiguous across sockets")),
    }
}
fn fail(message: &str) -> Outcome {
    eprintln!("tmux-read: {message}");
    Some(ExitCode::FAILURE)
}
