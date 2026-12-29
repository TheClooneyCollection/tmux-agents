use super::cli::{valid, Args, Error, Result};
use std::collections::HashMap;
pub type Live = HashMap<String, String>;
pub fn registration(raw: &str) -> Live {
    raw.split('\n')
        .filter_map(|line| {
            let ["0", aid, name] = line.split('\t').collect::<Vec<_>>()[..] else {
                return None;
            };
            (!name.is_empty()
                && aid.len() == 13
                && aid.starts_with('a')
                && aid[1..]
                    .bytes()
                    .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f')))
            .then(|| (name.into(), aid.into()))
        })
        .collect()
}
// Keep argparse's command-specific usage and option order.
fn help(action: &str) -> &'static str {
    match action {
        "add" => {
            r#"usage: tmux-agents mission task add [-h] [--from AUTHOR] [--task TASK]
                                    [--needs NEEDS] [--size {S,M,L}]
                                    [--doc DOC]
                                    mid title

positional arguments:
  mid
  title

optional arguments:
  -h, --help      show this help message and exit
  --from AUTHOR
  --task TASK
  --needs NEEDS
  --size {S,M,L}
  --doc DOC"#
        }
        "import" => {
            r#"usage: tmux-agents mission task import [-h] [--from AUTHOR] mid directory

positional arguments:
  mid
  directory

optional arguments:
  -h, --help     show this help message and exit
  --from AUTHOR"#
        }
        "list" => {
            r#"usage: tmux-agents mission task list [-h] [--from AUTHOR]
                                     [--open | --claimed | --done | --mine]
                                     [--tsv]
                                     mid

positional arguments:
  mid

optional arguments:
  -h, --help     show this help message and exit
  --from AUTHOR
  --open
  --claimed
  --done
  --mine
  --tsv"#
        }
        "claim" => {
            r#"usage: tmux-agents mission task claim [-h] --from AUTHOR [--next] mid [tid]

positional arguments:
  mid
  tid

optional arguments:
  -h, --help     show this help message and exit
  --from AUTHOR
  --next"#
        }
        "done" => {
            r#"usage: tmux-agents mission task done [-h] [--from AUTHOR] mid tid [text]

positional arguments:
  mid
  tid
  text

optional arguments:
  -h, --help     show this help message and exit
  --from AUTHOR"#
        }
        "release" => {
            r#"usage: tmux-agents mission task release [-h] [--from AUTHOR] mid tid [text]

positional arguments:
  mid
  tid
  text

optional arguments:
  -h, --help     show this help message and exit
  --from AUTHOR"#
        }
        _ => {
            r#"usage: tmux-agents mission task [-h] {add,import,list,claim,done,release} ...

positional arguments:
  {add,import,list,claim,done,release}

optional arguments:
  -h, --help            show this help message and exit"#
        }
    }
}
pub fn diagnostic(action: &str, message: &str) -> String {
    let usage = help(if message.starts_with("unrecognized arguments:") {
        ""
    } else {
        action
    })
    .split("\n\n")
    .next()
    .unwrap();
    let program = usage
        .trim_start_matches("usage: ")
        .split(" [-h]")
        .next()
        .unwrap();
    format!("{usage}\n{program}: error: {message}")
}
pub fn parse(words: &[String]) -> Result<Args<'_>> {
    for w in words {
        valid(w, "argument")?
    }
    let mut it = words.iter().map(String::as_str);
    let command = it.next().unwrap_or("");
    let mut a = Args {
        command,
        ..Args::default()
    };
    let (required,max):(&[&str],usize)=match command{
 "add"=>(&["mid","title"],2),"import"=>(&["mid","directory"],2),
 "claim"=>(&["mid"],2),"list"=>(&["mid"],1),"done"|"release"=>(&["mid","tid"],3),
 "-h"|"--help"=>return Err(Error::Help(help("").into())),
 ""=>return Err(Error::Usage("the following arguments are required: action".into())),
 _=>return Err(Error::Usage(format!("argument action: invalid choice: '{command}' (choose from 'add', 'import', 'list', 'claim', 'done', 'release')")))
 };
    let mut literal = false;
    while let Some(word) = it.next() {
        if literal || !word.starts_with('-') || word == "-" {
            if a.has("--next") && a.args.len() == 1 {
                return Err(Error::Usage(
                    "argument tid: not allowed with argument --next".into(),
                ));
            }
            a.args.push(word);
            continue;
        }
        if word == "--" {
            literal = true;
            continue;
        }
        let (key, val) = word
            .split_once('=')
            .map_or((word, None), |(k, v)| (k, Some(v)));
        if let Some(v) = val.filter(|_| {
            matches!(
                key,
                "--next" | "--mine" | "--tsv" | "--open" | "--claimed" | "--done"
            )
        }) {
            return Err(Error::Usage(format!(
                "argument {key}: ignored explicit argument '{v}'"
            )));
        }
        let value = match key {
            "--help" | "-h" => return Err(Error::Help(help(command).into())),
            "--open" | "--claimed" | "--done" | "--mine" if command == "list" => {
                if a.has("filter") && a.get("filter") != &key[2..] {
                    return Err(Error::Usage(format!(
                        "argument {key}: not allowed with argument --{}",
                        a.get("filter")
                    )));
                }
                a.options.insert("filter", &key[2..]);
                "1"
            }
            "--tsv" if command == "list" => "1",
            "--next" if command == "claim" => "1",
            _ if key == "--from"
                || command == "add" && matches!(key, "--task" | "--needs" | "--size" | "--doc") =>
            {
                let v = val
                    .or_else(|| it.next().filter(|v| !v.starts_with("--")))
                    .ok_or_else(|| {
                        Error::Usage(format!("argument {key}: expected one argument"))
                    })?;
                if key == "--size" && !matches!(v, "S" | "M" | "L") {
                    return Err(Error::Usage(format!(
                        "argument --size: invalid choice: '{v}' (choose from 'S', 'M', 'L')"
                    )));
                }
                v
            }
            _ => return Err(Error::Usage(format!("unrecognized arguments: {word}"))),
        };
        a.options.insert(key, value);
    }
    let mut missing: Vec<_> = required.iter().copied().skip(a.args.len()).collect();
    if command == "claim" && !a.has("--from") {
        missing.push("--from")
    }
    if !missing.is_empty() {
        return Err(Error::Usage(format!(
            "the following arguments are required: {}",
            missing.join(", ")
        )));
    }
    if a.has("--next") && a.args.len() > 1 {
        return Err(Error::Usage(
            "argument --next: not allowed with argument tid".into(),
        ));
    }
    if a.args.len() > max {
        return Err(Error::Usage(format!(
            "unrecognized arguments: {}",
            a.args[max..].join(" ")
        )));
    }
    if a.options.get("--from") == Some(&"")
        || matches!(command, "done" | "release" | "claim") && a.args.get(1) == Some(&"")
    {
        return Err("empty agent or task ID".into());
    }
    Ok(a)
}

#[derive(Default, Debug)]
pub struct Task {
    pub tid: String,
    pub state: String,
    pub aid: String,
    pub holder: String,
    pub needs: String,
    pub size: String,
    pub doc: String,
    pub title: String,
    pub claimed: String,
    pub updated: String,
}
pub fn read(raw: &str) -> Result<Vec<Task>> {
    let mut rows = Vec::new();
    for line in raw.split_terminator('\n') {
        let [tid, state, aid, holder, needs, size, doc, title, claimed, updated] =
            line.split('\t').collect::<Vec<_>>()[..]
        else {
            return Err("invalid mission task record".into());
        };
        if !matches!(state, "open" | "claimed" | "done") || rows.iter().any(|t: &Task| t.tid == tid)
        {
            return Err("invalid mission task record".into());
        }
        rows.push(Task {
            tid: tid.into(),
            state: state.into(),
            aid: aid.into(),
            holder: holder.into(),
            needs: needs.into(),
            size: size.into(),
            doc: doc.into(),
            title: title.into(),
            claimed: claimed.into(),
            updated: updated.into(),
        });
    }
    Ok(rows)
}
pub fn encode(tasks: &[Task]) -> String {
    let mut out = String::new();
    for t in tasks {
        out.push_str(
            &[
                &t.tid[..],
                &t.state,
                &t.aid,
                &t.holder,
                &t.needs,
                &t.size,
                &t.doc,
                &t.title,
                &t.claimed,
                &t.updated,
            ]
            .join("\t"),
        );
        out.push('\n')
    }
    out
}
pub fn list(tasks: &[Task], a: &Args, live: &Live, env_id: &str) -> Result<String> {
    let mine = if a.has("--from") {
        live.get(a.get("--from")).map_or("", String::as_str)
    } else {
        env_id
    };
    let filter = a.get("filter");
    if filter == "mine" && mine.is_empty() {
        return Err("--mine needs a registered agent".into());
    }
    let mut out = String::new();
    for t in tasks {
        if match filter {
            "mine" => t.state != "claimed" || t.aid != mine,
            "" => false,
            _ => filter != t.state,
        } {
            continue;
        }
        let mut holder = t.holder.clone();
        if t.state == "claimed" && !live.values().any(|id| id == &t.aid) {
            holder.push_str(" (holder gone)")
        }
        let row = [&t.tid[..], &t.state, &holder, &t.needs, &t.size, &t.title];
        out.push_str(&if a.has("--tsv") {
            row.join("\t")
        } else {
            row.map(|s| if s.is_empty() { "-" } else { s }).join("  ")
        });
        out.push('\n')
    }
    Ok(out)
}
fn key(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(['.', '-'])
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
}
fn define(
    rows: &mut Vec<Task>,
    now: &str,
    tid: &str,
    title: &str,
    needs: &str,
    size: &str,
    doc: &str,
) -> Result<()> {
    let deps: Vec<_> = if needs.is_empty() {
        vec![]
    } else {
        needs.split(',').map(str::trim).collect()
    };
    if !key(tid)
        || title.trim().is_empty()
        || !matches!(size, "" | "S" | "M" | "L")
        || deps.iter().any(|x| !key(x))
    {
        return Err(format!("invalid task definition for {tid}").into());
    }
    valid(title, "title")?;
    valid(doc, "doc")?;
    let i = rows.iter().position(|t| t.tid == tid).unwrap_or_else(|| {
        rows.push(Task {
            tid: tid.into(),
            state: "open".into(),
            ..Task::default()
        });
        rows.len() - 1
    });
    let t = &mut rows[i];
    t.title = title.into();
    t.needs = deps.join(",");
    t.size = size.into();
    t.doc = doc.into();
    t.updated = now.into();
    Ok(())
}
pub fn import(rows: &mut Vec<Task>, now: &str, files: Vec<(String, String)>) -> Result<String> {
    let mut names = vec![];
    for (doc, raw) in files {
        let raw = raw.replace("\r\n", "\n");
        let heading = raw
            .split('\n')
            .filter_map(|l| l.strip_prefix("# ")?.split_once(": "))
            .find(|(id, title)| !id.is_empty() && !id.contains(':') && !title.is_empty());
        let needs = raw
            .split('\n')
            .find_map(|l| l.strip_prefix("- Depends on: "));
        let size = raw
            .split('\n')
            .filter_map(|l| l.strip_prefix("- Size: "))
            .find(|s| matches!(*s, "S" | "M" | "L"));
        let err = || format!("invalid or duplicate task in {doc}");
        let (Some((id, title)), Some(needs), Some(size)) = (heading, needs, size) else {
            return Err(err().into());
        };
        if names.iter().any(|v| v == id) {
            return Err(err().into());
        }
        let deps = match needs.trim() {
            "nothing" | "none" => "",
            v => v,
        };
        define(rows, now, id, title, deps, size, &doc)?;
        names.push(id.to_string());
    }
    if names.is_empty() {
        return Err("no task files found".into());
    }
    Ok(names.join(", "))
}
fn claim(
    rows: &mut [Task],
    target: Option<&str>,
    author: &str,
    aid: &str,
    now: &str,
) -> Result<(String, String)> {
    if aid.is_empty() {
        return Err(format!("no live registration for {author}").into());
    }
    if let Some(id) = target {
        let t = rows
            .iter()
            .find(|t| t.tid == id)
            .ok_or_else(|| format!("unknown task {id}"))?;
        if t.state != "open" {
            return Err(format!("task {id} {} by {}", t.state, t.holder).into());
        }
    }
    let mut claimed = 0;
    for t in rows.iter().filter(|t| t.state == "claimed") {
        claimed += 1;
        if t.aid == aid {
            return Err(format!("already holding task {}", t.tid).into());
        }
    }
    let done: Vec<_> = rows
        .iter()
        .filter(|t| t.state == "done")
        .map(|t| t.tid.clone())
        .collect();
    let mut blocked = 0;
    for t in rows {
        if t.state != "open" || target.is_some_and(|id| id != t.tid) {
            continue;
        }
        let missing: Vec<_> = t
            .needs
            .split(',')
            .filter(|d| !d.is_empty() && !done.iter().any(|v| v == d))
            .collect();
        if missing.is_empty() {
            t.state = "claimed".into();
            t.aid = aid.into();
            t.holder = author.into();
            t.claimed = now.into();
            t.updated = now.into();
            return Ok((
                format!("{}\t{}\t{}", t.tid, t.doc, t.title),
                format!("task {} claimed by {author}", t.tid),
            ));
        }
        if target.is_some() {
            return Err(format!("unfinished tasks: {}", missing.join(", ")).into());
        }
        blocked += 1;
    }
    Err(format!("no open task is ready ({claimed} claimed, {blocked} blocked)").into())
}
pub fn change(
    rows: &mut Vec<Task>,
    a: &Args,
    author: &str,
    owner: &str,
    now: &str,
    live: impl FnOnce() -> Live,
) -> Result<(String, String)> {
    match a.command {
        "add" => {
            let id = if a.has("--task") {
                a.get("--task").to_string()
            } else {
                let mut ids = super::record::Sequence::default();
                for n in rows.iter().filter_map(|t| t.tid.strip_prefix('T')) {
                    ids.reserve(n)
                }
                format!("T{}", ids.successor())
            };
            if rows.iter().any(|t| t.tid == id) {
                return Err(format!("task {id} already exists").into());
            }
            define(
                rows,
                now,
                &id,
                a.args[1],
                a.get("--needs"),
                a.get("--size"),
                a.get("--doc"),
            )?;
            Ok((id.clone(), format!("task {id} added by {author}")))
        }
        "claim" => claim(
            rows,
            a.args.get(1).copied(),
            author,
            live().get(author).map_or("", String::as_str),
            now,
        ),
        _ => {
            let id = a.args[1];
            let t = rows
                .iter_mut()
                .find(|t| t.tid == id && t.state == "claimed")
                .ok_or_else(|| format!("task {id} is not claimed"))?;
            if a.has("--from") && author != owner && live().get(author) != Some(&t.aid) {
                return Err(format!("task {id} held by {}", t.holder).into());
            }
            t.updated = now.into();
            let verb = if a.command == "done" {
                t.state = "done".into();
                "done"
            } else {
                t.state = "open".into();
                t.holder.clear();
                t.aid.clear();
                t.claimed.clear();
                "released"
            };
            let mut body = format!("task {id} {verb} by {author}");
            if let Some(text) = a.args.get(2).filter(|v| !v.is_empty()) {
                body.push_str(": ");
                body.push_str(text)
            }
            Ok((String::new(), body))
        }
    }
}
