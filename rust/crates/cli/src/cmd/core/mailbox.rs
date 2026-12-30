//! Mailbox actions of tmux_agents_core.py. Never decline after reading
//! stdin or moving a body, since fallback would replay the action.
use crate::units::Outcome;
use std::{
    ffi::OsString,
    io::{self, Read},
    path::Path,
    process::ExitCode,
};
use ta_core::message::{message_body, Envelope, Formats};

/// The printf formats `bin/tmux_agents_messages.txt` installs, built in.
pub(crate) const MESSAGES: &str = include_str!("../../../../../../bin/tmux_agents_messages.txt");
use ta_store::{
    mailbox,
    messages::{self, RetainError},
};

fn stdin() -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    io::stdin().read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn publish(root: &str, args: &[&str]) -> io::Result<()> {
    let mut fields = [""; 9];
    let n = args.len().min(fields.len());
    fields[..n].copy_from_slice(&args[..n]);
    let mut body = stdin()?;
    if let Some(flags) = args.get(9) {
        let formats = Formats::parse(MESSAGES.as_bytes());
        body = message_body(
            &formats,
            &body,
            &Envelope {
                kind: fields[6],
                sender: fields[3].as_bytes(),
                receiver: fields[5].as_bytes(),
                token: fields[8],
                flags: flags.as_bytes(),
                adapter: args.get(10).copied().unwrap_or(""),
            },
        )
        .map_err(io::Error::other)?;
    }
    let path = mailbox::publish(Path::new(root), &fields, &body)?;
    println!("{root}/{}", path.strip_prefix(root).unwrap().display());
    Ok(())
}

fn execute(args: &[&str]) -> io::Result<ExitCode> {
    match args {
        ["publish", root, fields @ ..] => publish(root, fields)?,
        ["import", queue, root, held] => {
            for (pane, relative) in mailbox::migrate(Path::new(queue), Path::new(root), held)? {
                println!("{pane}\t{}", relative.display());
            }
        }
        ["mail", action, path, peer @ ..] => {
            mailbox::transition(Path::new(path), action, peer.first().copied().unwrap_or(""))?
        }
        ["retain", dir, token] => {
            if let Err(error) = messages::retain(Path::new(dir), token, &stdin()?) {
                match error {
                    RetainError::Io(e) => {
                        eprintln!("cannot save message: {}", messages::strerror(&e))
                    }
                    RetainError::InvalidId => eprintln!("invalid message id"),
                }
                return Ok(ExitCode::FAILURE);
            }
        }
        ["delivered", source, registry, peer, kind, sender] => {
            if let Some(target) = mailbox::acknowledge(Path::new(source), kind, sender)? {
                let set = ["set", registry, peer, "@last_requester", target].map(OsString::from);
                return Ok(super::registry::run(&set).unwrap_or(ExitCode::FAILURE));
            }
        }
        _ => unreachable!(),
    }
    Ok(ExitCode::SUCCESS)
}

pub fn run(args: &[OsString]) -> Outcome {
    let args = args
        .iter()
        .map(|v| v.to_str())
        .collect::<Option<Vec<_>>>()?;
    match args.as_slice() {
        ["publish", _, fields @ ..] if (5..=11).contains(&fields.len()) => (),
        ["import", _, _, _] | ["delivered", _, _, _, _, _] => (),
        ["mail", action, _, rest @ ..]
            if rest.len() <= 1
                && matches!(
                    *action,
                    "claim" | "release" | "recover" | "bounce" | "retire" | "ack" | "ack-unclaimed"
                ) => {}
        ["retain", _, token] if ta_core::ids::valid_message_id(token) => (),
        _ => return None,
    }
    // SAFETY: core runs as a standalone command, matching Python main.
    unsafe {
        libc::umask(0o077);
    }
    Some(execute(&args).unwrap_or_else(|error| {
        eprintln!("tmux-agents: {error}");
        ExitCode::FAILURE
    }))
}
