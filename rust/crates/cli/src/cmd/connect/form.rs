use super::{display, fail, ok, pane_command, tm, Result, P};
use std::{
    io::{self, IsTerminal},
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
    // SAFETY: all signal sets and terminal settings are local, initialized
    // before use. The CLI is single threaded during interactive input.
    unsafe {
        let mut saved = std::mem::zeroed();
        if libc::tcgetattr(0, &mut saved) != 0 {
            return String::new();
        }
        let mut signals = std::mem::zeroed();
        let mut previous = std::mem::zeroed();
        libc::sigemptyset(&mut signals);
        for sig in INTERRUPTS {
            libc::sigaddset(&mut signals, sig);
        }
        if libc::pthread_sigmask(libc::SIG_BLOCK, &signals, &mut previous) != 0 {
            return String::new();
        }
        let mut mode = saved;
        mode.c_lflag &= !(libc::ICANON | libc::ECHO);
        mode.c_cc[libc::VMIN] = 1;
        mode.c_cc[libc::VTIME] = 0;
        let mut result = String::new();
        if libc::tcsetattr(0, libc::TCSANOW, &mode) == 0 {
            result = read_key(0, count);
            libc::tcsetattr(0, libc::TCSANOW, &saved);
        }
        libc::pthread_sigmask(libc::SIG_SETMASK, &previous, std::ptr::null_mut());
        result
    }
}

const INTERRUPTS: [i32; 5] = [
    libc::SIGINT,
    libc::SIGHUP,
    libc::SIGTERM,
    libc::SIGQUIT,
    libc::SIGTSTP,
];

fn read_key(fd: i32, count: usize) -> String {
    let mut input = Vec::new();
    // Escape sequences share one deadline. Check blocked signals between polls.
    let deadline = (count > 1).then(|| Instant::now() + Duration::from_secs(1));
    let mut poll = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    loop {
        let wait = match deadline {
            Some(end) if Instant::now() >= end => return String::new(),
            Some(end) => end
                .saturating_duration_since(Instant::now())
                .as_millis()
                .clamp(1, 100) as i32,
            None => 100,
        };
        let mut byte = 0u8;
        // SAFETY: poll and read each receive a single writable element.
        unsafe {
            let mut pending = std::mem::zeroed();
            libc::sigpending(&mut pending);
            if INTERRUPTS
                .iter()
                .any(|&sig| libc::sigismember(&pending, sig) == 1)
            {
                return String::new();
            }
            match libc::poll(&mut poll, 1, wait) {
                0 => continue,
                -1 => return String::new(),
                _ => {}
            }
            if libc::read(fd, (&mut byte as *mut u8).cast(), 1) != 1 {
                return String::new();
            }
        }
        if byte == b'\n' {
            return String::from_utf8_lossy(&input).into_owned();
        }
        input.push(byte);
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
        os::unix::{io::AsRawFd, net::UnixStream},
    };

    #[test]
    fn key_reads_one_character_or_an_arrow_suffix_without_reading_ahead() {
        let (input, mut writer) = UnixStream::pair().unwrap();
        writer.write_all("名\x1b[A\n".as_bytes()).unwrap();
        let fd = input.as_raw_fd();
        assert_eq!(read_key(fd, 1), "名");
        assert_eq!(read_key(fd, 1), "\x1b");
        assert_eq!(read_key(fd, 2), "[A");
        assert_eq!(read_key(fd, 1), "");
    }
}
