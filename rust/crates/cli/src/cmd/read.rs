use super::arguments::messaging as cli;
use crate::{
    adapters::{ports::with_ports, Native},
    units::Outcome,
};
use std::{
    ffi::OsString,
    io::{self, Write},
    process::ExitCode,
};
use ta_tmux::ports::Ports;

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
    match with_ports(Native("tmux-read"), "", |ports| read(ports, id)) {
        Ok(bytes) => Some(if io::stdout().lock().write_all(&bytes).is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        }),
        Err(message) => {
            eprintln!("{message}");
            Some(ExitCode::FAILURE)
        }
    }
}
fn read(ports: &Ports, id: &str) -> Result<Vec<u8>, String> {
    let valid = id.strip_prefix(['r', 'm']).is_some_and(|tail| {
        tail.len() == 12 && tail.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    });
    if !valid {
        return Err(format!("tmux-read: invalid message ID '{id}'"));
    }
    let root = ports.state_root();
    let fs = ports.fs;
    let mut files = Vec::new();
    for socket in fs.entries(root.parent().ok_or("missing state directory")?) {
        if socket
            .file_name()
            .is_none_or(|n| n.as_encoded_bytes().starts_with(b"."))
        {
            continue;
        }
        let dir = socket.join("messages");
        if !fs.is_link(&dir) {
            fs.prune_messages(&dir, ports.clock.now())
                .map_err(|e| format!("find: {}: {e}", dir.display()))?;
        }
        let path = dir.join(format!("{id}.txt"));
        if fs.is_file(&path) && !fs.is_link(&path) {
            files.push(path)
        }
    }
    match files.as_slice() {
        [] => Err(format!(
            "tmux-read: message '{id}' not found (missing or pruned after 7 days)"
        )),
        [file] => fs
            .read(file)
            .map_err(|e| format!("cat: {}: {e}", file.display())),
        _ => Err(format!(
            "tmux-read: message ID '{id}' is ambiguous across sockets"
        )),
    }
}
fn fail(message: &str) -> Outcome {
    eprintln!("tmux-read: {message}");
    Some(ExitCode::FAILURE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};
    use ta_testkit::Fake;
    const ID: &str = "m0123456789ab";

    #[test]
    fn offline_reads_exact_bytes_and_rejects_duplicate_ids() {
        let mut fake = Fake::default();
        fake.system
            .vars
            .insert("XDG_STATE_HOME".into(), "/state".into());
        let path = |socket: &str| {
            std::path::PathBuf::from(format!("/state/tmux-agents/{socket}/messages/{ID}.txt"))
        };
        for socket in ["one", ".hidden", "linked"] {
            fake.system
                .files
                .get_mut()
                .insert(path(socket), b"a\0\xff\n\n".to_vec());
        }
        fake.system.links.insert(path("linked"));
        assert_eq!(read(&fake.ports(), ID).unwrap(), b"a\0\xff\n\n");
        fake.system.files.get_mut().insert(path("two"), vec![]);
        assert!(read(&fake.ports(), ID).unwrap_err().contains("ambiguous"));
        assert!(fake.tmux.calls.borrow().is_empty());
    }

    #[test]
    fn invalid_ids_do_not_trigger_pruning_and_old_replies_expire() {
        let mut fake = Fake::default();
        let id = "r000000000001";
        let path = fake.ports().state_root().join(format!("messages/{id}.txt"));
        fake.system
            .files
            .get_mut()
            .insert(path.clone(), b"old".to_vec());
        fake.system.modified.insert(path, SystemTime::UNIX_EPOCH);
        fake.system.elapsed = Duration::from_secs(7 * 86400);
        for bad in ["../file", "m0123456789AF", "x0123456789ab"] {
            assert!(read(&fake.ports(), bad).unwrap_err().contains("invalid"));
        }
        assert_eq!(fake.system.files.borrow().len(), 1);
        assert!(read(&fake.ports(), id).unwrap_err().contains("not found"));
        assert!(fake.system.files.borrow().is_empty());
    }
}
