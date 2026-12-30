use super::{
    open::query,
    peers::{shell, Adapter},
};
use crate::units::Outcome;
use std::{
    ffi::OsString,
    io::{self, BufRead, Write},
    process::ExitCode,
};
use ta_tmux::{
    cmd::Tmux,
    lifecycle::Hooks,
    panes::{Env, Error, Panes, Result},
};

const HOST: Adapter = Adapter("tmux-dismiss");
type Agents<'a> = Panes<'a, Adapter>;

fn usage() {
    println!("usage: tmux-dismiss [--from ME] [--keep-children] <name> | --done");
    println!("Closes the whole subtree deepest first; session records are kept for --resume.");
    println!("A relaunched parent may also close orphans left by its earlier same-named instance.");
}

pub fn run(args: &[OsString]) -> Outcome {
    let mut args = args.iter();
    let (mut from, mut target, mut keep, mut done) = ("", "", false, false);
    let die = |s: &str| HOST.finish(Err(Error::Die(s.into())));
    while let Some(arg) = args.next() {
        match arg.to_str()? {
            "--from" => {
                let Some(v) = args.next().filter(|v| !v.is_empty()) else {
                    return die("--from needs an agent");
                };
                from = v.to_str()?;
            }
            "--keep-children" => keep = true,
            "--done" => done = true,
            "-h" | "--help" => {
                usage();
                return Some(ExitCode::SUCCESS);
            }
            s if s.starts_with('-') => return die(&format!("unknown option '{s}'")),
            s if target.is_empty() => target = s,
            _ => return die("only one agent name is allowed"),
        }
    }
    if done && !target.is_empty() {
        return die("--done cannot take an agent name");
    }
    if !done && target.is_empty() {
        usage();
        return Some(ExitCode::FAILURE);
    }
    let t = Tmux::from_env_or_plain();
    let mut p = Panes::new(&t, HOST, Env::from_env(HOST.0, from));
    HOST.finish(dismiss(&mut p, target, keep))
}

fn dismiss(p: &mut Agents, target: &str, keep: bool) -> Result<()> {
    p.tmux.require_tmux().map_err(Error::Die)?;
    crate::adapters::native::ensure_ids(p.tmux).map_err(|()| Error::Fail)?;
    let closer = if p.env.from_pane.is_empty() {
        String::new()
    } else {
        p.self_pane("")?
    };
    let owner = if closer.is_empty() {
        String::new()
    } else {
        p.pane_name(&closer)
    };
    let allowed = |id: &str| closer.is_empty() || p.pane_is_descendant(id, &closer, &owner);
    let panes = if target.is_empty() {
        let ordered = finished(p, allowed, keep)?;
        if ordered.is_empty() {
            println!("No done or exited sub agents eligible to close.");
            return Ok(());
        }
        if !confirm(p, &ordered) {
            println!("Nothing closed.");
            return Ok(());
        }
        ordered
    } else {
        let id = p.find_pane(target);
        if id.is_empty() || !p.pane_alive(&id) {
            return Err(Error::Die(format!("no agent named '{target}'")));
        }
        if !allowed(&id) {
            return Err(Error::Die(format!("'{target}' is not your descendant; you can only close your sub agents and their descendants")));
        }
        if keep {
            vec![id]
        } else {
            p.pane_subtree(&id).ok_or(Error::Fail)?
        }
    };
    for id in panes {
        close(p, &id, &closer, keep)?
    }
    p.host.registry_sync()?;
    p.refresh_labels(true)
}

fn close(p: &mut Agents, id: &str, closer: &str, keep: bool) -> Result<()> {
    if !p.pane_alive(id) {
        return Ok(());
    }
    let name = p.pane_name(id);
    if keep {
        let rows = query(p.tmux, &["list-panes", "-a", "-F", "#{pane_id} #{@parent}"])?;
        for row in rows.lines() {
            let mut fields = row.split_whitespace();
            let Some(child) = fields.next() else { continue };
            if fields.next() == Some(id) && p.pane_alive(child) {
                for key in ["@parent", "@orphan_of"] {
                    query(p.tmux, &["set-option", "-pu", "-t", child, key])?;
                }
            }
        }
    }
    if !shell(p.tmux, id) {
        let aid = p.pane_agent_id(id);
        if keep {
            p.disown_shell_commands(&aid).map_err(|_| Error::Fail)?
        } else {
            p.clear_owned_shell_commands(&aid)
                .map_err(|_| Error::Fail)?
        }
        crate::adapters::note_closed(p.tmux, HOST.0, id, closer);
        crate::adapters::record_closed(p.tmux, id).map_err(|_| Error::Fail)?;
    }
    query(p.tmux, &["kill-pane", "-t", id])?;
    println!(
        "dismissed {} ({id})",
        if name.is_empty() { "unnamed" } else { &name }
    );
    Ok(())
}

fn member(p: &Agents, id: &str) -> bool {
    query(p.tmux, &["show-option", "-pqv", "-t", id, "@member"]).is_ok_and(|v| v == "1")
}

fn label(p: &Agents, id: &str) -> String {
    format!("{} ({id})", p.pane_name(id))
}

fn eligible(p: &Agents, id: &str) -> Option<Vec<String>> {
    if member(p, id) {
        println!("skipped {}: member", label(p, id));
        return None;
    }
    if !p.pane_finished(id) {
        return None;
    }
    let tree = p.pane_subtree(id)?;
    let mut members = Vec::new();
    let mut blocked = Vec::new();
    for child in &tree {
        if member(p, child) {
            members.push(label(p, child))
        }
        if !p.pane_finished(child) {
            blocked.push(label(p, child))
        }
    }
    for (reason, list) in [
        ("contains members", members),
        ("has unfinished agents", blocked),
    ] {
        if !list.is_empty() {
            println!(
                "skipped {}: subtree {reason}: {}",
                label(p, id),
                list.join(", ")
            );
            return None;
        }
    }
    Some(tree)
}

fn finished(p: &Agents, allowed: impl Fn(&str) -> bool, keep: bool) -> Result<Vec<String>> {
    let rows = query(
        p.tmux,
        &[
            "list-panes",
            "-a",
            "-F",
            "#{pane_id} #{@parent} #{@orphan_of}",
        ],
    )?;
    let mut selected = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for row in rows.lines() {
        let mut fields = row.split_whitespace();
        let Some(id) = fields.next() else { continue };
        if fields.next().is_none() || !seen.insert(id) || !allowed(id) {
            continue;
        }
        let Some(tree) = eligible(p, id) else {
            continue;
        };
        for child in if keep { vec![id.into()] } else { tree } {
            if !selected.contains(&child) {
                selected.push(child)
            }
        }
    }
    // Overlapping roots must still close deepest first, including --keep-children.
    let mut ordered = Vec::new();
    for root in &selected {
        for child in p.pane_subtree(root).unwrap_or_default() {
            if selected.contains(&child) && !ordered.contains(&child) {
                ordered.push(child)
            }
        }
    }
    Ok(ordered)
}

fn confirm(p: &Agents, ordered: &[String]) -> bool {
    println!("Dismiss these agents and their transcripts? (Session records are kept.)");
    for id in ordered {
        println!("  {}", label(p, id))
    }
    print!("Close {} pane(s)? [y/N] ", ordered.len());
    let _ = io::stdout().flush();
    let Ok(tty) = std::fs::File::open("/dev/tty") else {
        return false;
    };
    let mut answer = String::new();
    io::BufReader::new(tty).read_line(&mut answer).is_ok()
        && answer.ends_with('\n')
        && matches!(answer.trim_matches([' ', '\t', '\n']), "y" | "Y" | "yes")
}
