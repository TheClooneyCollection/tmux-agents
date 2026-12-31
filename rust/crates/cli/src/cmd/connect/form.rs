use super::{display, fail, ok, pane_command, tm, Result, P};
use rustix::{
    event::{poll, PollFd, PollFlags, Timespec},
    termios::{self, LocalModes, OptionalActions, SpecialCodeIndex},
};
use std::{
    io::{self, IsTerminal},
    os::fd::BorrowedFd,
    time::{Duration, Instant},
};
use ta_core::names;
use ta_tmux::{
    lifecycle::RENAME_PROGRAM,
    panes::{Error, Host},
};

// A named pane is renamed, an unnamed one named.
fn assign(p: &mut P, id: &str, n: &str) -> Result<()> {
    if p.pane_name(id).is_empty() {
        return ok(p.set_name(id, n));
    }
    // Dies inside the rename lock print as bash's `rename` child.
    p.rename_agent(id, n).map_err(|e| {
        if let Error::Die(msg) = e {
            eprintln!("{RENAME_PROGRAM}: {msg}")
        }
        1
    })
}
// `suggest_name PANE TAKEN`.
fn suggest(p: &mut P, id: &str, taken: &str) -> String {
    let kind = p.host.name_kind(id);
    let path = display(id, "#{pane_current_path}");
    let names = tm(&["list-panes", "-a", "-F", "#{@agent}"]).unwrap_or_default();
    let mut names: Vec<&str> = names.lines().collect();
    names.push(taken);
    names::suggest_name(&kind, &path, &p.env.home, &names)
}
struct Field<'a> {
    id: &'a str,
    label: String,
    value: String,
}
pub(super) fn name(p: &mut P, me: &str, peer: &str, explicit: &str, agent: bool) -> Result<()> {
    if !explicit.is_empty() {
        assign(p, me, explicit)?
    }
    let mut fields = vec![];
    let mut taken = String::new();
    for (id, label) in [(me, "this "), (peer, "other")] {
        if !p.pane_name(id).is_empty() {
            continue;
        }
        let cmd = pane_command(p.tmux, id)?;
        let value = suggest(p, id, &taken);
        taken.clone_from(&value);
        fields.push(Field {
            id,
            label: format!("{label} {id} ({cmd})"),
            value,
        });
    }
    if fields.is_empty() {
        return Ok(());
    }
    if !agent {
        edit(&mut fields)?
    }
    for f in fields {
        if !agent {
            assign(p, f.id, &f.value)?;
            continue;
        }
        let n = ok(p.auto_name(f.id, true))
            .or_else(|_| fail(&format!("couldn't give pane {} a name", f.id)))?;
        if f.id == me {
            println!("this pane had no name, so it is now \"{n}\"; pass --from {n} from now on")
        } else {
            println!("named {} ({}) \"{n}\"", f.id, pane_command(p.tmux, f.id)?)
        }
    }
    Ok(())
}
fn draw(fields: &[Field], cur: usize, prev: usize) {
    if prev > 0 {
        eprint!("\x1b[{prev}A")
    }
    for (i, f) in fields.iter().enumerate() {
        if i > 0 {
            eprintln!()
        }
        eprint!("\r\x1b[K");
        if i == cur {
            eprint!("\x1b[1m> {}: {}\x1b[0m", f.label, f.value)
        } else {
            eprint!("  {}: {}", f.label, f.value)
        }
    }
    let up = fields.len() - 1 - cur;
    if up > 0 {
        eprint!("\x1b[{up}A")
    }
    eprint!(
        "\r\x1b[{}C",
        fields[cur].label.chars().count() + fields[cur].value.chars().count() + 4
    );
}
// Defer termination and suspension until the original tty mode is restored.
fn key(count: usize) -> String {
    let stdin = rustix::stdio::stdin();
    let Ok(saved) = termios::tcgetattr(stdin) else {
        return String::new();
    };
    let Some(previous) = block_interrupts() else {
        return String::new();
    };
    let mut mode = saved.clone();
    mode.local_modes -= LocalModes::ICANON | LocalModes::ECHO;
    mode.special_codes[SpecialCodeIndex::VMIN] = 1;
    mode.special_codes[SpecialCodeIndex::VTIME] = 0;
    let mut result = String::new();
    if termios::tcsetattr(stdin, OptionalActions::Now, &mode).is_ok() {
        result = read_key(stdin, count);
        let _ = termios::tcsetattr(stdin, OptionalActions::Now, &saved);
    }
    set_mask(&previous);
    result
}

const INTERRUPTS: [i32; 5] = [
    libc::SIGINT,
    libc::SIGHUP,
    libc::SIGTERM,
    libc::SIGQUIT,
    libc::SIGTSTP,
];

/// Block `INTERRUPTS`; returns the previous mask. rustix has no safe
/// signal mask calls.
fn block_interrupts() -> Option<libc::sigset_t> {
    // SAFETY: both sets are local and initialized by sigemptyset or
    // pthread_sigmask before use. The CLI is single threaded here.
    unsafe {
        let (mut signals, mut previous) = (std::mem::zeroed(), std::mem::zeroed());
        libc::sigemptyset(&mut signals);
        for sig in INTERRUPTS {
            libc::sigaddset(&mut signals, sig);
        }
        (libc::pthread_sigmask(libc::SIG_BLOCK, &signals, &mut previous) == 0).then_some(previous)
    }
}

fn set_mask(mask: &libc::sigset_t) {
    // SAFETY: the mask came from pthread_sigmask.
    unsafe { libc::pthread_sigmask(libc::SIG_SETMASK, mask, std::ptr::null_mut()) };
}

fn interrupt_pending() -> bool {
    // SAFETY: sigpending fills the local set before sigismember reads it.
    unsafe {
        let mut pending = std::mem::zeroed();
        libc::sigpending(&mut pending);
        INTERRUPTS
            .iter()
            .any(|&sig| libc::sigismember(&pending, sig) == 1)
    }
}

fn read_key(fd: BorrowedFd, count: usize) -> String {
    let mut input = Vec::new();
    // Escape sequences share one deadline. Check blocked signals between polls.
    let deadline = (count > 1).then(|| Instant::now() + Duration::from_secs(1));
    loop {
        let wait = match deadline {
            Some(end) if Instant::now() >= end => return String::new(),
            Some(end) => end
                .saturating_duration_since(Instant::now())
                .clamp(Duration::from_millis(1), Duration::from_millis(100)),
            None => Duration::from_millis(100),
        };
        if interrupt_pending() {
            return String::new();
        }
        let wait = Timespec::try_from(wait).expect("at most 100 ms");
        match poll(&mut [PollFd::new(&fd, PollFlags::IN)], Some(&wait)) {
            Ok(0) => continue,
            Err(_) => return String::new(),
            Ok(_) => {}
        }
        let mut byte = [0u8];
        if rustix::io::read(fd, &mut byte) != Ok(1) {
            return String::new();
        }
        if byte[0] == b'\n' {
            return String::from_utf8_lossy(&input).into_owned();
        }
        input.push(byte[0]);
        match std::str::from_utf8(&input) {
            Ok(text) if text.chars().count() == count => return text.into(),
            Err(e) if e.error_len().is_some() => {
                return String::from_utf8_lossy(&input).into_owned()
            }
            _ => {}
        }
    }
}

fn edit(fields: &mut [Field]) -> Result<()> {
    if !io::stdin().is_terminal() {
        for f in fields {
            let mut s = String::new();
            io::stdin().read_line(&mut s).map_err(|_| 1)?;
            let value = s.trim_matches([' ', '\t', '\n']);
            if s.ends_with('\n') && !value.is_empty() {
                f.value = value.into()
            }
        }
        return Ok(());
    }
    eprintln!("Names (↑/↓ switch, type to edit, Enter to accept):");
    let mut cur = 0usize;
    draw(fields, cur, 0);
    loop {
        let prev = cur;
        match key(1).as_str() {
            "" => break,
            "\t" => cur = (cur + 1) % fields.len(),
            "\x7f" | "\x08" => {
                fields[cur].value.pop();
            }
            "\x15" => fields[cur].value.clear(),
            "\x1b" => match key(2).as_str() {
                "[A" | "OA" => cur = cur.saturating_sub(1),
                "[B" | "OB" => cur = (cur + 1).min(fields.len() - 1),
                _ => {}
            },
            s if !s.chars().any(char::is_control) => fields[cur].value.push_str(s),
            _ => {}
        }
        draw(fields, cur, prev)
    }
    let down = fields.len() - 1 - cur;
    if down > 0 {
        eprint!("\x1b[{down}B")
    }
    eprintln!();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::Write,
        os::{fd::AsFd, unix::net::UnixStream},
    };

    #[test]
    fn key_reads_one_character_or_an_arrow_suffix_without_reading_ahead() {
        let (input, mut writer) = UnixStream::pair().unwrap();
        writer.write_all("名\x1b[A\n".as_bytes()).unwrap();
        let fd = input.as_fd();
        assert_eq!(read_key(fd, 1), "名");
        assert_eq!(read_key(fd, 1), "\x1b");
        assert_eq!(read_key(fd, 2), "[A");
        assert_eq!(read_key(fd, 1), "");
    }
}
