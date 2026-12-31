//! Mailbox actions of tmux_agents_core.py. Never decline after reading
//! stdin or moving a body, since fallback would replay the action.
use std::{
    io::{self, Write},
    path::Path,
};
use ta_core::message::{message_body, Envelope, Formats};

pub(crate) use ta_core::message::MESSAGES;
use ta_store::{
    mailbox,
    messages::{self, RetainError},
};

fn publish(out: &mut Vec<u8>, root: &str, args: &[&str], body: &[u8]) -> io::Result<()> {
    let mut fields = [""; 9];
    let n = args.len().min(fields.len());
    fields[..n].copy_from_slice(&args[..n]);
    let mut body = body.to_vec();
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
    writeln!(out, "{root}/{}", path.strip_prefix(root).unwrap().display())?;
    Ok(())
}

fn execute(out: &mut Vec<u8>, args: &[&str], body: &[u8]) -> io::Result<u8> {
    match args {
        ["publish", root, fields @ ..] => publish(out, root, fields, body)?,
        ["import", queue, root, held] => {
            for (pane, relative) in mailbox::migrate(Path::new(queue), Path::new(root), held)? {
                writeln!(out, "{pane}\t{}", relative.display())?;
            }
        }
        ["mail", action, path, peer @ ..] => {
            mailbox::transition(Path::new(path), action, peer.first().copied().unwrap_or(""))?
        }
        ["retain", dir, token] => {
            if let Err(error) = messages::retain(Path::new(dir), token, body) {
                match error {
                    RetainError::Io(e) => {
                        eprintln!("cannot save message: {}", messages::strerror(&e))
                    }
                    RetainError::InvalidId => eprintln!("invalid message id"),
                }
                return Ok(1);
            }
        }
        ["delivered", source, registry, peer, kind, sender] => {
            if let Some(target) = mailbox::acknowledge(Path::new(source), kind, sender)? {
                let set = ["set", registry, peer, "@last_requester", target];
                let (_, code) = super::registry::exec(&set).unwrap_or((Vec::new(), 1));
                return Ok(code);
            }
        }
        _ => unreachable!(),
    }
    Ok(0)
}

/// One mailbox action in process, `body` standing for its stdin: its stdout
/// and exit status, `None` when the arguments are not a valid call.
pub(crate) fn exec(args: &[&str], body: &[u8]) -> Option<(Vec<u8>, u8)> {
    match args {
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
    let mut out = Vec::new();
    let code = execute(&mut out, args, body).unwrap_or_else(|error| {
        eprintln!("tmux-agents: {error}");
        1
    });
    Some((out, code))
}
