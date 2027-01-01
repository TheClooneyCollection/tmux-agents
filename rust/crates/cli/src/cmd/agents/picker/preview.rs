use super::*;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    sync::{Condvar, Mutex, PoisonError},
    time::Duration,
};
static STOPPED: Mutex<bool> = Mutex::new(false);
static WAKE: Condvar = Condvar::new();

pub(super) fn refresh() -> Result<()> {
    let delay = options::get(
        &mut options::settings(None),
        "TMUX_AGENTS_PREVIEW_SECS",
        "@tmux_agents_preview_secs",
        "0.5",
    );
    let delay = ta_core::delay::seconds(&delay).ok_or(Error::Fail)?;
    let dir = PathBuf::from(var("TMUX_AGENTS_PREVIEW_DIR"));
    watch_signals();
    while dir.is_dir() {
        if !dir.join("paused").metadata().is_ok_and(|m| m.len() > 0) {
            let port = var("FZF_PORT");
            if port.is_empty() {
                return Err(Error::Fail);
            }
            if !post(&port, "trigger(f11)") {
                break;
            }
        }
        if pause(delay) {
            break;
        }
    }
    Ok(())
}

// TERM, HUP and INT go to one thread that ends the current pause at once.
fn watch_signals() {
    // SAFETY: the set is initialised by sigemptyset before any other use, and
    // blocking it here, before the thread starts, covers every thread.
    let set = unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        for sig in [libc::SIGTERM, libc::SIGHUP, libc::SIGINT] {
            libc::sigaddset(&mut set, sig);
        }
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        set
    };
    std::thread::spawn(move || {
        let mut sig = 0;
        // SAFETY: set is a valid signal set, blocked in every thread.
        unsafe { libc::sigwait(&set, &mut sig) };
        *STOPPED.lock().unwrap_or_else(PoisonError::into_inner) = true;
        WAKE.notify_all();
    });
}

/// Waits `delay`; true when a signal asked to stop.
fn pause(delay: Duration) -> bool {
    let stopped = STOPPED.lock().unwrap_or_else(PoisonError::into_inner);
    let (stopped, _) = WAKE
        .wait_timeout_while(stopped, delay, |stopped| !*stopped)
        .unwrap_or_else(PoisonError::into_inner);
    *stopped
}

/// `curl -fs -XPOST http://localhost:PORT -d ACTION`: false when fzf is gone
/// or answers with an error status.
fn post(port: &str, action: &str) -> bool {
    let Ok(number) = port.parse::<u16>() else {
        return false;
    };
    let Ok(mut stream) = TcpStream::connect(("localhost", number)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let request = format!(
        "POST / HTTP/1.1\r\nHost: localhost:{port}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{action}",
        action.len()
    );
    let mut status = String::new();
    stream.write_all(request.as_bytes()).is_ok()
        && BufReader::new(stream.take(256))
            .read_line(&mut status)
            .is_ok()
        && status
            .split(' ')
            .nth(1)
            .and_then(|code| code.parse::<u16>().ok())
            .is_some_and(|code| (200..400).contains(&code))
}

fn header(line: &str) -> Result<()> {
    let columns = std::env::var_os("FZF_PREVIEW_COLUMNS").unwrap_or_default();
    let input = format!("{line}\n");
    let out = crate::cmd::render::small::preview(input.as_bytes(), chip::now() as i64, &columns);
    crate::out::write(&out).map_err(|_| Error::Fail)
}

pub(super) fn live(h: &mut dyn Host, p: &str) -> Result<()> {
    let projection =
        "V\t#{@agent}\t#{@started}\t#{@worked}\t#{@last_turn}\t#{@turns}\t#{@turn_start}\t#{@state}\t#{@perm_since}\t#{@msg_waiting_since}\t#{pane_dead}\t#{?@tracked,#{@tracked},0}\t#{@activity}";
    let line = h.tmux(&["display-message", "-p", "-t", p, projection])?;
    header(&line)?;
    check(ta_tmux::cmd::command().args(["capture-pane", "-ep", "-J", "-t", p, "-S", "-300"]))
}

pub(super) fn closed(h: &mut dyn Host, target: &str) -> Result<()> {
    let id = target.strip_prefix("closed:").unwrap_or(target);
    use ta_store::identity::{agent_name_by_id, record_get};
    h.ensure_ids().map_err(|_| Error::Fail)?;
    actions::valid(id)?;
    let root = crate::adapters::sessions_dir();
    let get = |key: &str| {
        String::from_utf8_lossy(&record_get(&root, id, key.as_bytes()).unwrap_or_default())
            .into_owned()
    };
    let parent = agent_name_by_id(&mut crate::adapters::Plain, &root, &get("parent"))
        .filter(|v| !v.is_empty())
        .map(|v| String::from_utf8_lossy(&v).into_owned())
        .unwrap_or_else(|| get("parent_name"));
    let [name, start, worked, last, turns, activity, kind, dir, session] = [
        "name",
        "started",
        "worked",
        "last_turn",
        "turns",
        "activity",
        "kind",
        "dir",
        "id",
    ]
    .map(get);
    header(&format!(
        "V\t{name}\t{start}\t{worked}\t{last}\t{turns}\t\t\t\t\t\t1\t{activity}"
    ))?;
    outln!("closed, can be reopened\n\n  ID       {id}\n  agent    {kind}\n  dir      {dir}\n  parent   {parent}\n  session  {session}\n\nenter: reopen it with its conversation, connected to {parent}\nctrl-o: reopen and jump there · ctrl-x: forget it");
    Ok(())
}

fn clean(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut input = bytes.iter().copied().peekable();
    while let Some(b) = input.next() {
        out.push(match b {
            0..=8 | 11..=31 | 127 => b'?',
            194 if input.next_if(|b| (128..=159).contains(b)).is_some() => b'?',
            _ => b,
        })
    }
    out
}

pub(super) fn command(target: &str) -> Result<()> {
    let id = target.strip_prefix("command:").unwrap_or(target);
    if !ta_core::ids::valid_command_id(id) {
        return Err(Error::Die(format!("invalid command id: {id}")));
    }
    let dir = ta_store::paths::Paths::from_env()
        .state_root()
        .join("commands");
    let record = dir.join(format!("{id}.record"));
    if !record.is_file() {
        return Ok(());
    }
    let data = fs::read(record).map_err(|_| Error::Fail)?;
    let data = ta_core::kv::old_lines(data);
    let get = |key: &str| {
        data.split(|&b| b == 10)
            .rev()
            .find_map(|l| l.strip_prefix(key.as_bytes())?.strip_prefix(b"="))
            .unwrap_or_default()
    };
    let owner = if get("parent").is_empty() {
        b"independent".as_slice()
    } else if get("parent_name").is_empty() {
        b"unavailable"
    } else {
        get("parent_name")
    };
    let mut out = [
        b"Command: ".as_slice(),
        get("name"),
        b"\nResult: ",
        get("status"),
        b"\nDirectory: ",
        get("dir"),
        b"\nOwner: ",
        owner,
        b"\n\nCommand text:\n",
    ]
    .concat();
    out.extend(fs::read(dir.join(format!("{id}.command"))).unwrap_or_default());
    out.extend(b"\n\nctrl-x: clear command; saved commands cannot be reopened\n");
    crate::out::write(&clean(&out)).map_err(|_| Error::Fail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    // One fzf-like answer per request; returns what the client sent.
    fn answer(status: &'static str) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port().to_string();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = vec![0; 4096];
            let n = stream.read(&mut request).unwrap();
            stream.write_all(status.as_bytes()).unwrap();
            String::from_utf8_lossy(&request[..n]).into_owned()
        });
        (port, server)
    }

    #[test]
    fn post_sends_the_action_and_reads_the_status() {
        let (port, server) = answer("HTTP/1.1 200 OK\r\n\r\n");
        assert!(post(&port, "trigger(f11)"));
        let request = server.join().unwrap();
        assert!(request.starts_with("POST / HTTP/1.1\r\n"), "{request}");
        assert!(request.ends_with("\r\n\r\ntrigger(f11)"), "{request}");
        let (port, server) = answer("HTTP/1.1 400 Bad Request\r\n\r\n");
        assert!(!post(&port, "trigger(f11)"));
        server.join().unwrap();
        assert!(!post("not-a-port", "trigger(f11)"));
    }

    #[test]
    fn pause_times_out_unless_stopped() {
        assert!(!pause(Duration::from_millis(1)));
    }
}
