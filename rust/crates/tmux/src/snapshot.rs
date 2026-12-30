use crate::cmd::Tmux;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read};

const OPTIONS: &[(&str, &str)] = &[
    ("name", "@agent"),
    ("perm_since", "@perm_since"),
    ("state", "@state"),
    ("parent", "@parent"),
    ("activity", "@activity"),
    ("attention_since", "@attention_since"),
    ("msg_waiting_since", "@msg_waiting_since"),
    ("state_since", "@state_since"),
    ("worked", "@worked"),
    ("last_turn", "@last_turn"),
    ("turns", "@turns"),
    ("turn_start", "@turn_start"),
    ("started", "@started"),
    ("member", "@member"),
    ("tracked", "@tracked"),
    ("role", "@role"),
    ("mission", "@mission"),
    ("peers", "@peers"),
    ("last_requester", "@last_requester"),
];

fn fields() -> impl Iterator<Item = (&'static str, &'static str)> {
    [
        ("agent_id", "@agent_id"),
        ("pid", "pane_pid"),
        ("kind", "pane_current_command"),
        ("cwd", "pane_current_path"),
        ("session", "session_name"),
    ]
    .into_iter()
    .chain(OPTIONS.iter().copied())
    .chain([
        ("dead", "pane_dead"),
        ("shell", "@shell"),
        ("pane_in_mode", "pane_in_mode"),
    ])
}

fn valid_id(id: &[u8]) -> bool {
    id.len() > 1 && id[0] == b'%' && id[1..].iter().all(u8::is_ascii_digit)
}

pub fn set_options(
    tmux: &Tmux,
    target: &str,
    changes: &[&str],
    unset: bool,
) -> io::Result<BTreeMap<&'static str, String>> {
    let stride = if unset { 1 } else { 2 };
    if !valid_id(target.as_bytes()) || changes.is_empty() || !changes.len().is_multiple_of(stride) {
        return Err(io::Error::other("invalid pane or option pairs"));
    }
    let mut args = Vec::new();
    let mut updated = BTreeMap::new();
    for pair in changes.chunks(stride) {
        let value = pair.get(1).copied().unwrap_or("");
        let &(key, option) = OPTIONS
            .iter()
            .find(|(_, opt)| *opt == pair[0] && !value.contains(['\t', '\r', '\n']))
            .ok_or_else(|| io::Error::other("invalid registry option"))?;
        if !args.is_empty() {
            args.push(";");
        }
        args.extend([
            "set-option",
            if unset { "-pu" } else { "-p" },
            "-t",
            target,
            option,
        ]);
        if !unset {
            args.push(value);
        }
        updated.insert(key, value.to_owned());
    }
    tmux.checked(&args)?;
    Ok(updated)
}

#[derive(Debug)]
pub struct PaneRow {
    pub id: String,
    pub live: BTreeMap<&'static str, Vec<u8>>,
    pub view: Vec<u8>,
}

fn clean(raw: &[u8]) -> Vec<u8> {
    raw.iter()
        .map(|&c| match c {
            b'\t' | b'\n' | b'\r' => b' ',
            _ => c,
        })
        .collect()
}

// Match the entire original value before consuming a column separator.
fn clean_projection(fmt: &str, mut view: &[u8], dirty: &BTreeMap<String, &[u8]>) -> Vec<u8> {
    let mut result = Vec::new();
    for (i, expr) in fmt.split('\t').enumerate() {
        if i > 0 {
            result.push(b'\t');
        }
        let len = dirty
            .get(expr)
            .filter(|raw| view.starts_with(raw))
            .map_or_else(
                || view.iter().position(|&b| b == b'\t').unwrap_or(view.len()),
                |raw| raw.len(),
            );
        result.extend(clean(&view[..len]));
        view = view.get(len + 1..).unwrap_or_default();
    }
    result
}

pub fn pane_rows(tmux: &Tmux, projection: &str, pane: &str) -> io::Result<Vec<PaneRow>> {
    let mut nonce = [0u8; 12];
    File::open("/dev/urandom")?.read_exact(&mut nonce)?;
    let sep: String = nonce.iter().map(|b| format!("{b:02x}")).collect();
    let mut fmt = String::from("#{pane_id}");
    for (_, field) in fields() {
        fmt.push_str(&format!("{sep}#{{{field}}}"));
    }
    if !projection.is_empty() {
        fmt.push_str(&sep);
        fmt.push_str(projection);
    }
    fmt.push_str(&format!("end-{sep}"));
    let raw = if pane.is_empty() {
        tmux.checked(&["list-panes", "-a", "-F", &fmt])?
    } else {
        tmux.checked(&["display-message", "-p", "-t", pane, "-F", &fmt])?
    };
    parse(&raw, &sep, projection)
}

fn parse(raw: &[u8], sep: &str, projection: &str) -> io::Result<Vec<PaneRow>> {
    if !projection.is_empty() && raw.starts_with(b"P\t") {
        return Ok(view_rows(raw));
    }
    let invalid = || io::Error::other("invalid pane snapshot");
    let mut rows = Vec::new();
    let mut rest = raw;
    let end = format!("end-{sep}\n");
    while !rest.trim_ascii().is_empty() {
        let (line, next) = split_once(rest, end.as_bytes());
        rest = next.unwrap_or_default();
        let (id, values) = split_once(line, sep.as_bytes());
        if !valid_id(id) {
            return Err(invalid());
        }
        let mut values = values;
        let mut live = BTreeMap::new();
        let mut dirty = BTreeMap::new();
        for (key, field) in fields() {
            let (value, next) = split_once(values.ok_or_else(invalid)?, sep.as_bytes());
            values = next;
            let cleaned = clean(value);
            if !projection.is_empty() && cleaned != value {
                let token = format!("#{{{field}}}");
                dirty.insert(format!("#{{?{field},{token},-}}"), value);
                dirty.insert(token, value);
            }
            live.insert(key, cleaned);
        }
        let view = match (projection.is_empty(), values) {
            (true, None) => Vec::new(),
            (false, Some(view)) if split_once(view, sep.as_bytes()).1.is_none() => {
                if dirty.is_empty() || view.is_empty() {
                    view.to_vec()
                } else {
                    clean_projection(projection, view, &dirty)
                }
            }
            _ => return Err(invalid()),
        };
        rows.push(PaneRow {
            id: String::from_utf8(id.to_vec()).unwrap(),
            live,
            view,
        });
    }
    Ok(rows)
}

/// Rows of a projection-only snapshot: one view per line, no id or fields.
fn view_rows(raw: &[u8]) -> Vec<PaneRow> {
    raw.split_inclusive(|&b| b == b'\n')
        .map(|line| {
            let line = line.strip_suffix(b"\n").unwrap_or(line);
            PaneRow {
                id: String::new(),
                live: BTreeMap::new(),
                view: line.strip_suffix(b"\r").unwrap_or(line).to_vec(),
            }
        })
        .collect()
}

fn split_once<'a>(bytes: &'a [u8], sep: &[u8]) -> (&'a [u8], Option<&'a [u8]>) {
    match bytes.windows(sep.len()).position(|s| s == sep) {
        Some(i) => (&bytes[..i], Some(&bytes[i + sep.len()..])),
        None => (bytes, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projected_board_and_bad_frames() {
        assert_eq!(clean(b"a\rb\tc\nd"), b"a b c d");
        let rows = parse(b"P\tone\r\nP\ttwo\n", "sep", "fmt").unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].view, b"P\tone");
        assert!(rows[1].live.is_empty());
        assert!(parse(b"%1sepbadend-sep\n", "sep", "").is_err());
    }

    struct Server(Tmux);
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.run(&["kill-server"]);
        }
    }

    #[test]
    fn private_snapshot_and_options() -> io::Result<()> {
        let name = format!(
            "ta-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let client = Tmux::named(&name)?;
        match client.run(&["-V"]) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                eprintln!("skipping private snapshot: tmux not found");
                return Ok(());
            }
            result => assert!(result?.status.success()),
        }
        assert_eq!(client.require_tmux().unwrap_err(),"the tmux server socket is missing or inactive; check TMUX and start or reconnect to the intended server");
        let server = Server(client);
        let tmux = &server.0;
        let out = tmux
            .command()
            .env("SHELL", "/bin/sh")
            .args([
                "-f",
                "/dev/null",
                "new-session",
                "-d",
                "/bin/cat",
                ";",
                "set",
                "-g",
                "default-shell",
                "/bin/sh",
                ";",
                "split-window",
                "-d",
                "/bin/cat",
            ])
            .output()?;
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        tmux.require_tmux().unwrap();
        let rows = pane_rows(tmux, "", "")?;
        assert_eq!(rows.len(), 2);
        let id = &rows[0].id;
        assert!(set_options(tmux, id, &["@agent", "bad\tvalue"], false).is_err());
        let updated = set_options(
            tmux,
            id,
            &["@agent", "$(echo literal)", "@role", "worker"],
            false,
        )?;
        assert_eq!(updated["name"], "$(echo literal)");
        tmux.checked(&["set-option", "-p", "-t", id, "@activity", "a\tb\nc"])?;
        let rows = pane_rows(
            tmux,
            "#{@agent}\t#{?@activity,#{@activity},-}\t#{@role}\t#{@activity}",
            "",
        )?;
        assert_eq!(rows.len(), 2);
        let row = rows.iter().find(|r| r.id == *id).unwrap();
        assert_eq!(row.live["activity"], b"a b c");
        assert_eq!(row.view, b"$(echo literal)\ta b c\tworker\ta b c");
        set_options(tmux, id, &["@agent", "@role"], true)?;
        let rows = pane_rows(tmux, "", id)?;
        assert_eq!(rows.len(), 1);
        assert!(rows[0].live["name"].is_empty() && rows[0].live["role"].is_empty());
        Ok(())
    }
}
