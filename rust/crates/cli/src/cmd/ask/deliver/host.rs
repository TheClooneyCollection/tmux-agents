//! The lib.sh helpers the ask unit calls, in Rust (M151 T97i): identity
//! setup and the shared identity lock, `require_tmux`, `agent_get`,
//! `find_pane`, `find_pane_by_id`, `store_message`, `notice_body` and
//! `mailbox_import`, and the mailbox and registry steps of `agents_core`.

use crate::adapters::native::Live;
use crate::adapters::{sessions_dir, Plain};
use std::{
    env,
    fs::File,
    io::{self, Write},
    os::unix::io::AsRawFd,
    path::{Path, PathBuf},
    process::{Command, ExitCode, ExitStatus, Stdio},
};
use ta_core::message::{message_body, Envelope, Formats, MESSAGES};
use ta_store::{identity, lock, mailbox, messages, paths::Paths, registry};
use ta_tmux::{cmd::Tmux, deliver as pane};

/// `Err` is the exit status, after any message was printed.
pub(crate) type R<T> = Result<T, ExitCode>;

pub(crate) fn die<T>(message: impl std::fmt::Display) -> R<T> {
    eprintln!("tmux-ask: {message}");
    Err(ExitCode::FAILURE)
}

/// A finished command's status as `$?`.
pub(crate) fn code(status: io::Result<ExitStatus>) -> ExitCode {
    let code = status.ok().and_then(|s| s.code()).unwrap_or(1);
    ExitCode::from(code as u8)
}

/// `$(command)` under `set -e`: stdout without trailing newlines.
pub(crate) fn capture(cmd: &mut Command) -> R<String> {
    let out = cmd.stderr(Stdio::inherit()).output();
    let out = out.map_err(|_| ExitCode::FAILURE)?;
    match out.status.success() {
        true => Ok(pane::trim(&out.stdout)),
        false => Err(code(Ok(out.status))),
    }
}

/// A mailbox step under the private umask; a failure prints its error.
pub(crate) fn mail<T>(step: impl FnOnce() -> io::Result<T>) -> R<T> {
    registry::private_umask(step).map_err(|error| {
        eprintln!("tmux-agents: {error}");
        ExitCode::FAILURE
    })
}

/// A registry result, its error printed as status 1.
pub(crate) fn listed<T>(result: registry::Result<T>) -> R<T> {
    result.map_err(|error| {
        crate::adapters::native::registry_error(error);
        ExitCode::FAILURE
    })
}

/// The ask snapshot of the registry.
pub(crate) fn ask_snapshot() -> R<String> {
    listed(registry::ask(&registry_root(), &mut Live::server()))
}

/// Acknowledge a delivered body; a request names its sender as the
/// peer's last requester.
pub(crate) fn delivered(
    file: &Path,
    registry: &Path,
    peer: &str,
    kind: &str,
    sender: &str,
) -> bool {
    let Ok(target) = mail(|| mailbox::acknowledge(file, kind, sender)) else {
        return false;
    };
    let Some(target) = target else {
        return true;
    };
    let changes = ["@last_requester".to_owned(), target.to_owned()];
    listed(registry::set(
        registry,
        &mut Live::server(),
        peer,
        &changes,
        false,
    ))
    .is_ok()
}

/// `"$here/tmux-ask" ARGS...` with the environment bash's lib call left it.
pub(crate) fn tmux_ask() -> Command {
    crate::self_exe::self_exe("tmux-ask")
}

/// `${sessions%/sessions}/registry`.
pub(crate) fn registry_root() -> PathBuf {
    let dir = sessions_dir();
    dir.parent()
        .map_or_else(|| dir.clone(), |p| p.join("registry"))
}

/// A failed identity step: its message, then Perl's `die` status.
fn failed(e: &io::Error) -> ExitCode {
    eprintln!("{e}");
    match e.kind() {
        io::ErrorKind::TimedOut => ExitCode::from(libc::EINTR as u8),
        _ => ExitCode::from(e.raw_os_error().map_or(255, |c| c as u8)),
    }
}

/// `ensure_agent_ids; migrate_turn_state` under `set -e`.
pub(crate) fn ensure_ids() -> R<()> {
    let dir = sessions_dir();
    identity::ensure_agent_ids(&mut Plain, &dir, None).map_err(|e| failed(&e))?;
    let mut set_state = |pane: &[u8], state: &str| {
        let pane = String::from_utf8_lossy(pane);
        let _ = crate::turn_state::work(&pane, "state", state, "");
    };
    identity::migrate_turn_state(&mut Plain, &dir, &mut set_state).map_err(|e| failed(&e))
}

/// `ensure_agent_id PANE >/dev/null` under `set -e`.
pub(crate) fn ensure_id(pane: &str) -> R<()> {
    let dir = sessions_dir();
    match identity::ensure_agent_id(&mut Plain, &dir, pane.as_bytes(), "", false) {
        Ok(Some(_)) => Ok(()),
        Ok(None) => Err(ExitCode::FAILURE),
        Err(e) => Err(failed(&e)),
    }
}

/// The shared queue identity lock, which children inherit.
pub(crate) fn identity_lock() -> R<File> {
    identity::identity_lock(lock::Mode::Shared).map_err(|e| failed(&e))
}

/// The entry of the delivery and retry modes: `ensure_agent_ids;
/// migrate_turn_state`, then for `locked_mode` the same command again
/// under `agent_identity_lock shared env TMUX_ASK_IDENTITY_LOCKED=1`.
/// `Some` is the final status.
pub(crate) fn initialize(args: &[&str], locked_mode: &str) -> Option<ExitCode> {
    if env::var("TMUX_ASK_IDENTITY_LOCKED").as_deref() == Ok("1") {
        return None;
    }
    if let Err(code) = ensure_ids() {
        return Some(code);
    }
    if args.first() != Some(&locked_mode) {
        return None;
    }
    let lock = match identity_lock() {
        Ok(file) => file,
        Err(code) => return Some(code),
    };
    let ran = tmux_ask()
        .args(args)
        .env("TMUX_ASK_IDENTITY_LOCKED", "1")
        .status();
    drop(lock);
    Some(code(ran))
}

/// `require_tmux`, against the server in `TMUX` or the default one.
pub(crate) fn require_tmux() -> R<()> {
    Tmux::from_env_or_plain().require_tmux().or_else(die)
}

/// `tmux display-message -p -t PANE FORMAT 2>/dev/null` as `$(...)`.
pub(crate) fn display(pane: &str, format: &str) -> R<String> {
    let mut cmd = ta_tmux::cmd::command();
    cmd.args(["display-message", "-p", "-t", pane, format]);
    capture(cmd.stderr(Stdio::null()))
}

/// `agent_get PANE KEY` outside the ask snapshot.
pub(crate) fn agent_get(pane: &str, key: &str) -> R<String> {
    match key {
        "pane_in_mode" | "@shell" | "@agent_id" => display(pane, &format!("#{{{key}}}")),
        _ => {
            let values = registry::values(&registry_root(), &mut Live::server(), pane, &[key]);
            listed(values).map(|v| v.unwrap_or_default().concat())
        }
    }
}

/// The pane whose `@agent` or `@agent_id` is `value`, first in list order.
fn pane_where(format: &str, value: &str) -> R<String> {
    let mut cmd = ta_tmux::cmd::command();
    cmd.args(["list-panes", "-a", "-F", format]);
    let rows = capture(&mut cmd)?;
    let found = rows.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        let pane = words.next()?;
        (words.next() == Some(value)).then(|| pane.to_owned())
    });
    Ok(found.unwrap_or_default())
}

/// `find_pane NAME` without the ask snapshot.
pub(crate) fn find_pane(name: &str) -> R<String> {
    pane_where("#{pane_id} #{@agent}", name)
}

/// `find_pane_by_id ID`: `Err` for an invalid ID, as its `return 1`.
pub(crate) fn find_pane_by_id(id: &str) -> R<String> {
    if !ta_core::ids::valid_agent_id(id) {
        return Err(ExitCode::FAILURE);
    }
    pane_where("#{pane_id} #{@agent_id}", id)
}

/// `record_get ID KEY` as `$(...)`: empty for an invalid ID or no record.
pub(crate) fn record_get(id: &str, key: &str) -> String {
    let value = identity::record_get(&sessions_dir(), id, key.as_bytes());
    String::from_utf8_lossy(&value.unwrap_or_default()).into_owned()
}

/// `store_message TEXT ID`.
pub(crate) fn store_message(text: &[u8], id: &str) -> R<()> {
    match messages::store(&Paths::from_env(), id, text) {
        Ok(()) => Ok(()),
        Err(messages::RetainError::Io(e)) => {
            eprintln!("cannot save message: {}", messages::strerror(&e));
            Err(ExitCode::FAILURE)
        }
        Err(messages::RetainError::InvalidId) => {
            eprintln!("invalid message id");
            Err(ExitCode::FAILURE)
        }
    }
}

/// `$(notice_body SENDER TEXT RECEIVER TOKEN)`.
pub(crate) fn notice_body(sender: &str, text: &str, receiver: &str, token: &str) -> R<String> {
    let formats = Formats::parse(MESSAGES.as_bytes());
    let envelope = Envelope {
        kind: "notice",
        sender: sender.as_bytes(),
        receiver: receiver.as_bytes(),
        token,
        flags: b"",
        adapter: "",
    };
    let body = message_body(&formats, text.as_bytes(), &envelope);
    Ok(pane::trim(&body.map_err(|_| ExitCode::FAILURE)?))
}

/// Publish `body` with its metadata `fields`: the new body's path. With
/// `envelope` (flags, adapter) the body is wrapped in its message template.
pub(crate) fn publish(
    root: &str,
    fields: &[&str; 9],
    body: &[u8],
    envelope: Option<(&str, &str)>,
) -> R<String> {
    let mut body = body.to_vec();
    if let Some((flags, adapter)) = envelope {
        let envelope = Envelope {
            kind: fields[6],
            sender: fields[3].as_bytes(),
            receiver: fields[5].as_bytes(),
            token: fields[8],
            flags: flags.as_bytes(),
            adapter,
        };
        let formats = Formats::parse(MESSAGES.as_bytes());
        body = mail(|| message_body(&formats, &body, &envelope).map_err(io::Error::other))?;
    }
    let path = mail(|| mailbox::publish(Path::new(root), fields, &body))?;
    Ok(path.to_string_lossy().into_owned())
}

/// `mailbox_import QUEUE ROOT restart HELD`: each imported body is handed
/// to a delivery worker; `skip` names a body the caller delivers itself.
pub(crate) fn import(queue: &str, root: &str, held: &str, skip: &str) {
    let legacy = |f: &std::fs::DirEntry| {
        let name = f.file_name();
        let name = name.to_string_lossy();
        !name.starts_with('.')
            && [".msg", ".sending", ".undelivered"]
                .iter()
                .any(|s| name.ends_with(s))
            && f.path().is_file()
    };
    let found = std::fs::read_dir(queue)
        .into_iter()
        .flatten()
        .flatten()
        .any(|f| legacy(&f));
    if !found {
        return;
    }
    let imported = mail(|| mailbox::migrate(Path::new(queue), Path::new(root), held));
    for (peer, relative) in imported.as_deref().unwrap_or_default() {
        let file = format!("{root}/{}", relative.display());
        let skipped = !skip.is_empty() && file.rsplit('/').next() == skip.rsplit('/').next();
        if !skipped && !pane::start(peer, Path::new(&file)) {
            eprintln!("notice retained at {file}");
        }
    }
    if imported.is_err() {
        eprintln!("tmux-ask: could not finish importing {queue}");
    }
}

/// Run `f` with fd 2 on `/dev/null`, as `2>/dev/null` does.
pub(crate) fn quiet<T>(f: impl FnOnce() -> T) -> T {
    let _ = io::stderr().flush();
    let null = File::options().write(true).open("/dev/null");
    // SAFETY: dup has no preconditions; a failure leaves stderr as it is.
    let saved = unsafe { libc::dup(2) };
    let redirected = match (&null, saved >= 0) {
        // SAFETY: both descriptors stay open for the call.
        (Ok(file), true) => (unsafe { libc::dup2(file.as_raw_fd(), 2) }) >= 0,
        _ => false,
    };
    let out = f();
    if redirected {
        // SAFETY: saved is the original stderr, still open.
        unsafe { libc::dup2(saved, 2) };
    }
    if saved >= 0 {
        // SAFETY: saved is ours and closed exactly once.
        unsafe { libc::close(saved) };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_failures_keep_perl_statuses() {
        let timeout = io::Error::new(io::ErrorKind::TimedOut, "lock timeout");
        assert_eq!(failed(&timeout), ExitCode::from(libc::EINTR as u8));
        let missing = io::Error::from_raw_os_error(libc::ENOENT);
        assert_eq!(failed(&missing), ExitCode::from(libc::ENOENT as u8));
        assert_eq!(failed(&io::Error::other("x")), ExitCode::from(255));
    }

    #[test]
    fn invalid_ids_have_no_pane_or_record() {
        assert_eq!(find_pane_by_id("../x"), Err(ExitCode::FAILURE));
        assert_eq!(record_get("../x", "id"), "");
    }

    #[test]
    fn registry_sits_beside_sessions() {
        assert_eq!(registry_root().parent(), sessions_dir().parent());
    }
}
