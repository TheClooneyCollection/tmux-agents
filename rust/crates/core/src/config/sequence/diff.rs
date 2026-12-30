//! Read-only comparison of the config with the live session group.
use super::super::projects::{short, Bytes, Error, Paths, Project};
use super::compare::{differences, Difference};
use super::{
    conversation, encode, error, fallback, number, object, representative, run, string, windows,
    Backend, Conversation, Pane, COMMAND,
};
use crate::json::Value;

pub(super) struct Window {
    pub(super) name: Bytes,
    pub(super) dir: Bytes,
    pub(super) index: usize,
    pub(super) position: usize,
    pub(super) mains: usize,
    pub(super) rec: Conversation,
    pub(super) command: Bytes,
}

/// The session group's base session, or its first member without one.
fn group_session(io: &mut impl Backend, group: &[u8]) -> Result<Bytes, Error> {
    let sessions = run(
        io,
        &[
            b"list-sessions",
            b"-F",
            b"#{session_id}|#{session_name}|#{session_group}",
        ],
        "main-sequence diff: cannot read sessions",
    )?;
    let mut base = b"".as_slice();
    let mut member = base;
    for line in sessions.split(|&b| b == b'\n') {
        let mut fields = line.split(|&b| b == b'|');
        let id = fields.next().unwrap();
        if fields.next().unwrap_or_default() == group {
            base = id;
        }
        if fields.next().unwrap_or_default() == group && member.is_empty() {
            member = id;
        }
    }
    let session = fallback(base, member);
    if session.is_empty() {
        return Err(error(
            &[
                b"main-sequence diff: no live session group '".as_slice(),
                group,
                b"'",
            ]
            .concat(),
        ));
    }
    Ok(session.to_vec())
}

fn live_windows(
    io: &mut impl Backend,
    paths: &Paths<'_>,
    group: &[u8],
) -> Result<Vec<Window>, Error> {
    let session = group_session(io, group)?;
    let mut live = vec![];
    let index = |p: &Pane| {
        std::str::from_utf8(&p["window_index"])
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .ok_or_else(|| error(b"main-sequence diff: invalid pane fields"))
    };
    for panes in windows(io, &session, true)? {
        let (p, mains) = representative(&panes, true);
        live.push(Window {
            name: p["window_name"].clone(),
            dir: paths.canonical(&p["pane_current_path"]),
            index: index(p)?,
            position: index(&panes[0])?,
            mains,
            rec: if mains > 0 {
                conversation(io, p, true)
            } else {
                Conversation::default()
            },
            command: p[COMMAND].clone(),
        });
    }
    live.sort_by_key(|w| w.position);
    for (i, w) in live.iter_mut().enumerate() {
        w.position = i + 1;
    }
    Ok(live)
}

/// Return exit status and stdout. Inspection never writes options or config.
pub fn diff(
    io: &mut impl Backend,
    paths: &Paths<'_>,
    rows: &[Project],
    source: &[u8],
    group: &[u8],
    json_output: bool,
) -> Result<(u8, Bytes), Error> {
    let windows = live_windows(io, paths, group)?;
    let results = differences(rows, &windows, paths.home);
    let matches = results.iter().filter(|d| d.issues.is_empty()).count();
    let different = results.len() - matches;
    let mut out = vec![];
    if json_output {
        out = encode(object([
            ("session", string(group)),
            ("config", string(source)),
            (
                "rows",
                Value::Array(results.iter().map(Difference::json).collect()),
            ),
            ("match", number(matches)),
            ("differ", number(different)),
        ]));
        out.push(b'\n');
    } else {
        let dirs: Vec<_> = results
            .iter()
            .map(|d| short(d.directory, paths.home))
            .collect();
        let nw = results
            .iter()
            .map(|d| d.name.len())
            .max()
            .unwrap_or_default();
        let dw = dirs.iter().map(Vec::len).max().unwrap_or_default();
        for (d, dir) in results.into_iter().zip(dirs) {
            let mark = if d.issues.is_empty() { "✓" } else { "✗" };
            let index = d
                .live
                .map_or_else(|| "-".to_owned(), |w| w.index.to_string());
            out.extend(format!("{mark} {index:>3} ").as_bytes());
            for (field, width) in [(d.name, nw), (&dir, dw)] {
                out.extend_from_slice(field);
                out.resize(out.len() + width - field.len() + 2, b' ');
            }
            let mut messages = d.issues;
            messages.extend(d.notes);
            if let Some(h) = d.hint {
                messages.push([b"fix: ".as_slice(), &h].concat());
            }
            out.extend(messages.join(b"; ".as_slice()));
            out.push(b'\n');
        }
        out.extend(format!("{matches} match, {different} differ\n").as_bytes());
    }
    Ok((u8::from(different != 0), out))
}
