//! The fzf project picker: saved and scanned directories.
use super::launcher::Launcher;
use super::*;

fn tty(fd: i32) -> bool {
    // SAFETY: isatty takes no pointers.
    unsafe { libc::isatty(fd) == 1 }
}

/// `command -v fzf`.
fn on_path(program: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    env::split_paths(&env::var_os("PATH").unwrap_or_default()).any(|dir| {
        let dir = if dir.as_os_str().is_empty() {
            ".".into()
        } else {
            dir
        };
        let meta = dir.join(program).metadata();
        meta.is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    })
}

/// The picker. `Ok(None)` is a cancel, which exits 0 without launching.
pub(super) fn pick(l: &Launcher, dir: Bytes, o: &Opts) -> Res<Option<Bytes>> {
    if o.filter.is_empty() && (!tty(0) || !tty(2)) {
        eprintln!("tmux-agents chain: no terminal; using current directory");
        return Ok(Some(dir));
    }
    if !on_path("fzf") {
        eprintln!("tmux-agents chain: fzf is not on PATH; using current directory");
        return Ok(Some(dir));
    }
    // `HOME_DIR=$(...)` under set -e: a failure exits 1 silently.
    let home = canonical(&var("HOME")).ok_or(1u8)?;
    let mut choices = vec![dir];
    let mut text = saved(l);
    text.extend(scanned(l, o.worktrees));
    for line in lines(&text) {
        let Some(entry) = canonical(line) else {
            continue;
        };
        if !entry.contains(&b'\n') && !choices.contains(&entry) {
            choices.push(entry);
        }
    }
    let labels: Vec<Bytes> = choices.iter().map(|c| label(c, &home)).collect();
    let (status, selected) = fzf(l, &labels, &o.filter);
    match status {
        0 if selected.is_empty() => return Ok(None),
        0 => {}
        1 | 130 => return Ok(None),
        s => return fail(&format!("fzf failed (exit {s})")),
    }
    match labels.iter().position(|label| *label == selected) {
        Some(index) => Ok(Some(choices.swap_remove(index))),
        None => fail("fzf returned an unknown project"),
    }
}

/// `while IFS= read -r LINE`: newline-terminated lines only.
fn lines(text: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut parts: Vec<&[u8]> = text.split(|&b| b == b'\n').collect();
    parts.pop();
    parts.into_iter()
}

fn label(entry: &[u8], home: &[u8]) -> Bytes {
    if entry == home {
        return b"~".to_vec();
    }
    match entry.strip_prefix(&[home, b"/"].concat()[..]) {
        Some(rest) => [b"~/", rest].concat(),
        None => entry.to_vec(),
    }
}

/// `saved_dirs`: each complete six-field record's directory, canonical.
fn saved(l: &Launcher) -> Bytes {
    let mut records = l.config("records");
    let out = records
        .stdin(Stdio::inherit())
        .stderr(Stdio::inherit())
        .output();
    let out = out.map(|o| o.stdout).unwrap_or_default();
    let mut fields: Vec<&[u8]> = out.split(|&b| b == 0).collect();
    fields.pop();
    let mut text = Bytes::new();
    for record in fields.as_chunks::<6>().0 {
        if let Some(dir) = canonical(record[0]) {
            text.extend([&dir[..], b"\n"].concat());
        }
    }
    text
}

/// `scanned_dirs`: Git repos at depths 1 and 2, never inside a repo.
fn scanned(l: &Launcher, worktrees: bool) -> Bytes {
    let mut text = Bytes::new();
    let root = Some(&l.scan).filter(|s| !s.is_empty());
    let Some(root) = root.and_then(|s| canonical(s)) else {
        return text;
    };
    let mut push = |dir: &[u8]| text.extend([dir, b"\n"].concat());
    for first in entries(&root) {
        if !Path::new(os(&first)).is_dir() {
            continue;
        }
        let git = Path::new(os(&first)).join(".git");
        if git.is_dir() || git.is_file() {
            if git.is_dir() || worktrees {
                push(&first);
            }
            continue;
        }
        for second in entries(&first) {
            let git = Path::new(os(&second)).join(".git");
            let repo = git.is_dir() || worktrees && git.is_file();
            if Path::new(os(&second)).is_dir() && repo {
                push(&second);
            }
        }
    }
    text
}

/// `"$dir"/*` with nullglob and dotglob, in the locale's collation order.
fn entries(dir: &[u8]) -> Vec<Bytes> {
    let found = Path::new(os(dir))
        .read_dir()
        .into_iter()
        .flatten()
        .flatten();
    let mut names: Vec<CString> = found
        .filter_map(|e| CString::new(e.file_name().into_vec()).ok())
        .collect();
    // SAFETY: setlocale gets a NUL-terminated string and no thread is running yet.
    unsafe { libc::setlocale(libc::LC_COLLATE, c"".as_ptr()) };
    // SAFETY: strcoll reads two NUL-terminated strings and keeps no pointer.
    names.sort_by(|a, b| unsafe { libc::strcoll(a.as_ptr(), b.as_ptr()) }.cmp(&0));
    let paths = names
        .into_iter()
        .map(|n| [dir, b"/", n.as_bytes()].concat());
    paths.collect()
}

/// `$(printf '%s\n' LABELS | fzf ...)` under pipefail: `(status, output)`.
fn fzf(l: &Launcher, labels: &[Bytes], filter: &OsStr) -> (u8, Bytes) {
    let mut cmd = l.command("fzf");
    cmd.args(["--no-sort", "--no-multi", "--layout=reverse", "--query="]);
    cmd.arg("--prompt=Project> ");
    if !filter.is_empty() {
        cmd.arg("--filter").arg(filter);
    }
    let child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn();
    let Ok(mut child) = child else {
        return (127, Bytes::new());
    };
    let input: Bytes = labels
        .iter()
        .flat_map(|l| [&l[..], b"\n"].concat())
        .collect();
    let mut stdin = child.stdin.take();
    let writer =
        std::thread::spawn(move || stdin.as_mut().is_some_and(|s| s.write_all(&input).is_ok()));
    let out = child.wait_with_output();
    let wrote = writer.join().unwrap_or(false);
    match out {
        Ok(out) if out.status.success() && !wrote => (141, trimmed(out.stdout)),
        Ok(out) => (code(out.status), trimmed(out.stdout)),
        Err(_) => (127, Bytes::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_abbreviate_home() {
        assert_eq!(label(b"/h", b"/h"), b"~");
        assert_eq!(label(b"/h/a", b"/h"), b"~/a");
        assert_eq!(label(b"/hx", b"/h"), b"/hx");
    }

    #[test]
    fn lines_drop_an_unterminated_tail() {
        let got: Vec<_> = lines(b"a\n\nb\nc").collect();
        assert_eq!(got, [b"a".as_slice(), b"", b"b"]);
    }
}
