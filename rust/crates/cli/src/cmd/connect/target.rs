use super::{display, fail, ok, tm, Result, Tmux, P};
use std::{collections::HashSet, ffi::OsStr};
use ta_store::identity;
use ta_tmux::{options, prompt};

// `pane_agent_command PANE`; its exit status fails the caller.
pub(super) fn agent_command(tmux: &Tmux, id: &str) -> Result<String> {
    let dir = crate::adapters::sessions_dir();
    let kind = |aid: &str| identity::record_get(&dir, aid, b"kind").unwrap_or_default();
    let mut host = prompt::LiveProcesses {
        record_kind: |aid: &str| String::from_utf8_lossy(&kind(aid)).into_owned(),
        codex_homes: || codex_homes(tmux),
    };
    prompt::pane_agent_command(tmux, OsStr::new(id), false, &mut host).map_err(|c| c as u8)
}
fn codex_homes(tmux: &Tmux) -> std::ffi::OsString {
    options::codex_homes(Some(tmux), &mut options::settings(Some(tmux)))
}
// The project of a pane in `session` at `path`, and whether it is hidden.
fn project(tmux: &Tmux, session: &str, path: &str) -> (String, bool) {
    let prefix = crate::adapters::project::prefix(tmux);
    crate::adapters::project::project(&prefix, session.to_owned(), || path.to_owned())
}
// `pane_project PANE`, empty where bash's `set -e` stops.
pub(super) fn pane_project(tmux: &Tmux, pane: &str) -> String {
    let Ok(session) = tm(&["display-message", "-p", "-t", pane, "#{session_name}"]) else {
        return String::new();
    };
    project(tmux, &session, &display(pane, "#{pane_current_path}")).0
}
pub(super) fn details(
    tmux: &Tmux,
    id: &str,
    session: &str,
    path: &str,
) -> Result<(String, String, bool)> {
    let cmd = agent_command(tmux, id)?;
    let (project, hidden) = project(tmux, session, path);
    Ok((cmd, project, hidden))
}

struct Pane {
    id: String,
    cmd: String,
    name: String,
    sub: bool,
    shell: bool,
    project: String,
}
fn candidates(tmux: &Tmux, scope: &[&str], project: bool) -> Result<Vec<Pane>> {
    let mut args = vec!["list-panes"];
    args.extend(scope);
    args.extend([
        "-F",
        "#{pane_id}\t#{pane_current_command}\t#{?@agent,#{@agent},-}\t#{session_name}\t#{pane_current_path}\t#{?@parent,1,0}\t#{?@shell,#{@shell},0}",
    ]);
    let mut seen = HashSet::new();
    let mut panes = vec![];
    let raw = if project {
        tm(&args)?
    } else {
        let out = tmux.checked(&args).map_err(|_| 1)?;
        String::from_utf8_lossy(&out).into_owned()
    };
    for row in raw.lines() {
        let f: Vec<_> = row.split('\t').collect();
        let [id, _, name, session, path, sub, shell] = f[..] else {
            continue;
        };
        if project && (shell == "1" || !seen.insert(id)) {
            continue;
        }
        let (cmd, p, _) = if project {
            details(tmux, id, session, path)?
        } else {
            (agent_command(tmux, id)?, String::new(), false)
        };
        panes.push(Pane {
            id: id.into(),
            cmd,
            name: name.into(),
            sub: sub == "1",
            shell: shell == "1",
            project: p.to_ascii_lowercase(),
        });
    }
    Ok(panes)
}
fn elsewhere(tmux: &Tmux, me: &str, q: &str) -> Result<Vec<Pane>> {
    if q.bytes().all(|b| b.is_ascii_digit()) {
        let w = format!("{}:{q}", display(me, "#{session_name}"));
        return candidates(tmux, &["-t", &w], false)
            .or_else(|_| fail(&format!("no window {q} in this session")));
    }
    if q.contains(':') {
        return candidates(tmux, &["-t", q], false).or_else(|_| fail(&format!("no window '{q}'")));
    }
    let mut panes = candidates(tmux, &["-a"], true)?;
    let q = q.to_ascii_lowercase();
    let exact = panes.iter().any(|p| p.project == q);
    panes.retain(|p| {
        if exact {
            p.project == q
        } else {
            p.project.contains(&q)
        }
    });
    Ok(panes)
}
fn describe(panes: &[Pane]) -> String {
    panes
        .iter()
        .map(|p| format!("  {}  {}  {}", p.id, p.cmd, p.name))
        .collect::<Vec<_>>()
        .join("\n")
}
fn filter(tmux: &Tmux, panes: &mut Vec<Pane>, me: &str, kind: &str) {
    let homes = codex_homes(tmux).to_string_lossy().to_ascii_lowercase();
    let mut seen = HashSet::new();
    panes.retain(|p| {
        let cmd = p.cmd.to_ascii_lowercase();
        let cmd = cmd.trim_end_matches(" (exited)");
        let name = p.name.to_ascii_lowercase();
        !p.shell
            && p.id != me
            && seen.insert(p.id.clone())
            && (cmd == kind
                || name == kind
                || name.starts_with(&format!("{kind}-"))
                || (kind == "codex"
                    && homes
                        .split_whitespace()
                        .any(|h| h.split('=').next() == Some(cmd))))
    });
    if panes.iter().any(|p| !p.sub) {
        panes.retain(|p| !p.sub)
    }
}
pub(super) fn resolve(p: &P, me: &str, t: &str) -> Result<String> {
    if !t.contains('@') && (t.starts_with('%') || t.contains(['.', ':'])) {
        return ok(p.resolve_pane(t));
    }
    let tmux = p.tmux;
    let (base, q) = t.split_once('@').unwrap_or((t, ""));
    let base = base.to_ascii_lowercase();
    let mut panes = candidates(tmux, &["-t", me], false)?;
    panes.retain(|p| p.id != me);
    let here = describe(&panes);
    let mut place = "this window".to_string();
    if matches!(base.as_str(), "codex" | "claude") {
        if !q.is_empty() {
            panes = elsewhere(tmux, me, q)?;
            place = format!("'{q}'")
        }
        filter(tmux, &mut panes, me, &base);
    } else {
        if !q.is_empty() {
            return fail("'@' only goes after codex or claude (codex@project, claude@2); for a name, pass it on its own");
        }
        panes.retain(|p| p.name == t);
        if panes.is_empty() {
            let id = p.find_pane(t);
            if !id.is_empty() {
                return Ok(id);
            }
            return fail(&format!("no agent named '{t}'. Panes in this window:\n{here}\nAgents in other windows: tmux-connect --from <you> --list"));
        }
    }
    match panes.as_slice() {
        [p] => Ok(p.id.clone()),
        [] if !q.is_empty() => fail(&format!(
            "no {base} in {place}. See every window with: tmux-connect --from <you> --list"
        )),
        [] => fail(&format!(
            "no '{t}' in this window. Other panes here:\n{here}\nFor another window: \
             {base}@<project or window number>, or see every window with \
             tmux-connect --from <you> --list"
        )),
        _ => fail(&format!(
            "several panes in {place} match '{t}'; ask the user which, \
             then pass its name or pane id:\n{}",
            describe(&panes)
        )),
    }
}
