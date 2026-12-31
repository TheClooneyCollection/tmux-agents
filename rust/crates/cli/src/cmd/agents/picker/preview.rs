use super::*;
use std::sync::atomic::{AtomicI32, Ordering::SeqCst};
static SLEEP: AtomicI32 = AtomicI32::new(0);

extern "C" fn stop(_: i32) {
    let pid = SLEEP.swap(-1, SeqCst);
    if pid > 1 {
        // SAFETY: kill is async signal safe, and targets only our current sleep.
        unsafe {
            libc::kill(pid, libc::SIGTERM);
        }
    }
}

pub(super) fn refresh() -> Result<()> {
    let delay = options::get(
        &mut options::settings(None),
        "TMUX_AGENTS_PREVIEW_SECS",
        "@tmux_agents_preview_secs",
        "0.5",
    );
    let dir = PathBuf::from(var("TMUX_AGENTS_PREVIEW_DIR"));
    for sig in [libc::SIGTERM, libc::SIGHUP, libc::SIGINT] {
        // SAFETY: this single-purpose process only uses atomic state and kill in stop.
        unsafe {
            libc::signal(sig, stop as *const () as libc::sighandler_t);
        }
    }
    while SLEEP.load(SeqCst) >= 0 && dir.is_dir() {
        if !dir.join("paused").metadata().is_ok_and(|m| m.len() > 0) {
            let port = var("FZF_PORT");
            if port.is_empty() {
                return Err(Error::Fail);
            }
            if check(
                Command::new("curl")
                    .args([
                        "-fs",
                        "-XPOST",
                        &format!("http://localhost:{port}"),
                        "-d",
                        "trigger(f11)",
                    ])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null()),
            )
            .is_err()
            {
                break;
            }
        }
        sleep_once(&delay)?;
    }
    Ok(())
}
// Publish the sleep PID only if a shutdown signal has not already arrived.
fn sleep_once(delay: &std::ffi::OsStr) -> Result<()> {
    let mut child = Command::new("sleep")
        .arg(delay)
        .spawn()
        .map_err(|_| Error::Fail)?;
    if SLEEP
        .compare_exchange(0, child.id() as i32, SeqCst, SeqCst)
        .is_err()
    {
        let _ = child.kill();
    }
    let _ = child.wait();
    let _ = SLEEP.compare_exchange(child.id() as i32, 0, SeqCst, SeqCst);
    Ok(())
}

fn header(line: &str) -> Result<()> {
    let mut child = module::command("render")
        .env("LIST_NOW", chip::now().to_string())
        .env("LIST_PREVIEW", "1")
        .env("LC_ALL", "C")
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|_| Error::Fail)?;
    if let Some(mut input) = child.stdin.take() {
        let _ = writeln!(input, "{line}");
    }
    if child.wait().is_ok_and(|s| s.success()) {
        Ok(())
    } else {
        Err(Error::Fail)
    }
}

pub(super) fn live(p: &str) -> Result<()> {
    let projection =
        "V\t#{@agent}\t#{@started}\t#{@worked}\t#{@last_turn}\t#{@turns}\t#{@turn_start}\t#{@state}\t#{@perm_since}\t#{@msg_waiting_since}\t#{pane_dead}\t#{?@tracked,#{@tracked},0}\t#{@activity}";
    let line = tm(&["display-message", "-p", "-t", p, projection])?;
    header(&line)?;
    check(ta_tmux::cmd::command().args(["capture-pane", "-ep", "-J", "-t", p, "-S", "-300"]))
}

pub(super) fn closed(target: &str) -> Result<()> {
    let id = target.strip_prefix("closed:").unwrap_or(target);
    use ta_store::identity::{agent_name_by_id, record_get};
    ensure_ids()?;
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
    println!("closed, can be reopened\n\n  ID       {id}\n  agent    {kind}\n  dir      {dir}\n  parent   {parent}\n  session  {session}\n\nenter: reopen it with its conversation, connected to {parent}\nctrl-o: reopen and jump there · ctrl-x: forget it");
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
    io::stdout()
        .write_all(&clean(&out))
        .map_err(|_| Error::Fail)
}
