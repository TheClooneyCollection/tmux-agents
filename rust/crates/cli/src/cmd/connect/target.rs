use super::{display, fail, lib, tm, Result};
use std::collections::HashSet;

pub(super) fn details(id: &str, session: &str, path: &str) -> Result<(String, String, bool)> {
    let data = lib(
        r#"pane_agent_command "$1"
 if is_agents_session "$2"; then echo 1; p=$2; else echo 0; p=$(agents_session_for "$3"); fi
 echo "${p#"$AGENTS_PREFIX"-}""#,
        &[id, session, path],
    )?;
    let mut fields = data.split('\n');
    let cmd = fields.next().unwrap_or_default();
    let hidden = fields.next() == Some("1");
    Ok((cmd.into(), fields.next().unwrap_or_default().into(), hidden))
}

struct Pane {
    id: String,
    cmd: String,
    name: String,
    sub: bool,
    shell: bool,
    project: String,
}
fn candidates(scope: &[&str], project: bool) -> Result<Vec<Pane>> {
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
        let out = super::Tmux::from_env()
            .map_err(|_| 1)?
            .checked(&args)
            .map_err(|_| 1)?;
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
            details(id, session, path)?
        } else {
            (
                lib("pane_agent_command \"$1\"", &[id])?,
                String::new(),
                false,
            )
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
fn elsewhere(me: &str, q: &str) -> Result<Vec<Pane>> {
    if q.bytes().all(|b| b.is_ascii_digit()) {
        let w = format!("{}:{q}", display(me, "#{session_name}"));
        return candidates(&["-t", &w], false)
            .or_else(|_| fail(&format!("no window {q} in this session")));
    }
    if q.contains(':') {
        return candidates(&["-t", q], false).or_else(|_| fail(&format!("no window '{q}'")));
    }
    let mut panes = candidates(&["-a"], true)?;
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
fn filter(panes: &mut Vec<Pane>, me: &str, kind: &str) -> Result<()> {
    let homes = lib("resolve_codex_homes homes; echo \"$homes\"", &[])?.to_ascii_lowercase();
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
    Ok(())
}
pub(super) fn resolve(me: &str, t: &str) -> Result<String> {
    if !t.contains('@') && (t.starts_with('%') || t.contains(['.', ':'])) {
        return lib("resolve_pane \"$1\"", &[t]);
    }
    let (base, q) = t.split_once('@').unwrap_or((t, ""));
    let base = base.to_ascii_lowercase();
    let mut panes = candidates(&["-t", me], false)?;
    panes.retain(|p| p.id != me);
    let here = describe(&panes);
    let mut place = "this window".to_string();
    if matches!(base.as_str(), "codex" | "claude") {
        if !q.is_empty() {
            panes = elsewhere(me, q)?;
            place = format!("'{q}'")
        }
        filter(&mut panes, me, &base)?;
    } else {
        if !q.is_empty() {
            return fail("'@' only goes after codex or claude (codex@project, claude@2); for a name, pass it on its own");
        }
        panes.retain(|p| p.name == t);
        if panes.is_empty() {
            let id = lib("find_pane \"$1\"", &[t])?;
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
