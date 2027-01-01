//! `tmux-agents mission` commands over [`Mission`] and the mission store:
//! the author, the locked save, status lines and notifications.
use super::{check_signal, options};
use std::path::Path;
use ta_core::mission::{
    cli::{self, Error, Result},
    record, tasks,
};
use ta_store::mission_store::{self as store, Update};
use ta_tmux::{panes, ports::Mission};

fn directory(m: &dyn Mission) -> Result<std::path::PathBuf> {
    m.directory().map_err(|_| Error::Exit(1))
}

/// `--from`, else the name of the calling pane.
fn author(m: &mut dyn Mission, a: &cli::Args) -> Result<String> {
    if !a.get("--from").is_empty() {
        return Ok(a.get("--from").into());
    }
    caller(m).map_err(|e| match e {
        panes::Error::Die(s) => Error::Message(s),
        panes::Error::Fail => Error::Exit(1),
    })
}

/// `require_trusted_pane; require_tmux; pane_name "$(self_pane)"`. Without
/// TMUX the pane is never trusted, so bash stops before running tmux.
fn caller(m: &mut dyn Mission) -> panes::Result<String> {
    m.require_trusted()?;
    m.require()?;
    let pane = m.identify()?;
    let from = m.name(&pane);
    if from.is_empty() {
        let text = "this pane has no name; pass --from ME";
        return Err(panes::Error::Die(text.into()));
    }
    Ok(from)
}

fn task(m: &mut dyn Mission, a: cli::Args) -> Result<()> {
    let directory = directory(m)?;
    let dir = directory.as_path();
    if a.command == "list" {
        let rows = store::read_tasks(&store::existing(dir, a.args[0])?)?;
        let listing = tasks::list(&rows, &a, &m.registration(), &m.self_id())?;
        m.out(&record::encode(&listing))?;
        return Ok(());
    }
    let result = {
        let m: &dyn Mission = m;
        store::change_tasks(dir, &a, || Ok(m.now()), || m.registration())?
    };
    if !result.is_empty() {
        m.out(&record::encode(&format!("{result}\n")))?
    }
    Ok(())
}

/// Saves the change under the writer lock; `None` once `add` has printed
/// the new mission.
fn save(
    m: &mut dyn Mission,
    dir: &Path,
    a: &mut cli::Args,
    author: &str,
) -> Result<Option<(String, String)>> {
    let _guard = store::writer(dir)?;
    check_signal(m.pending())?;
    if a.command == "add" {
        let id = store::create(dir, author, a, &m.now())?;
        m.out(format!("{id}\n").as_bytes())?;
        return Ok(None);
    }
    let path = store::existing(dir, a.args[0])?;
    if a.command == "done" {
        a.edits.push(("status".into(), "done".into()))
    }
    let kind = match a.command {
        "log" => a.get("--kind").to_owned(),
        "done" => "done".into(),
        _ => String::new(),
    };
    let update = Update {
        author,
        now: &m.now(),
        kind: &kind,
        body: a.args.get(1).copied().unwrap_or(""),
        edits: std::mem::take(&mut a.edits),
        docs: std::mem::take(&mut a.docs),
    };
    Ok(Some(update.save(&path)?))
}

fn notify(m: &mut dyn Mission, a: &cli::Args, author: &str, text: &str) -> Result<()> {
    check_signal(m.pending())?;
    let mode = match a.has("--notice") {
        true => "--notice",
        false => "--note",
    };
    let peer = a.get("--notify");
    let sent = m.notify(author, mode, peer, text);
    check_signal(m.pending())?;
    if !sent? {
        return Err(format!(
            "mission saved, but notification to '{peer}' failed; retry the notification only"
        )
        .into());
    }
    Ok(())
}

/// `list`, `show` and `send`; `false` for the commands that save.
fn read(m: &mut dyn Mission, dir: &Path, a: &cli::Args, author: &str, text: &str) -> Result<bool> {
    match a.command {
        "list" => m.out(&store::listing(dir, a.has("--all"), a.has("--tsv"))?)?,
        "show" => {
            let path = store::existing(dir, a.args[0])?;
            let count = a.get("--log").parse().unwrap_or(usize::MAX);
            m.out(&store::show(&path, count, &m.limit())?)?
        }
        "send" => m.send(dir, a, author, text)?,
        _ => return Ok(false),
    }
    Ok(true)
}

pub fn execute(m: &mut dyn Mission, words: &[String]) -> Result<()> {
    let matches = options::parse(words)?;
    if let Some(sub) = matches.subcommand_matches("task") {
        return task(m, options::task(sub)?);
    }
    let mut a = options::mission(&matches)?;
    let text = match a.command {
        "send" => m.text(&a)?,
        _ => String::new(),
    };
    let author = author(m, &a)?;
    let directory = directory(m)?;
    let dir = directory.as_path();
    if read(m, dir, &a, &author, &text)? {
        return Ok(());
    }
    let Some((old, new)) = save(m, dir, &mut a, &author)? else {
        return Ok(());
    };
    let mid = a.args[0];
    let done = a.command == "done";
    let line = match done {
        true => format!("{mid} done: {}", a.args.get(1).copied().unwrap_or("")),
        false => format!("{mid} status: {old} -> {new}"),
    };
    if a.command == "log" && old != new {
        m.out(format!("{line}\n").as_bytes())?
    }
    if a.has("--notify") && (done || old != new) {
        notify(m, &a, &author, &line)?;
    }
    Ok(())
}
