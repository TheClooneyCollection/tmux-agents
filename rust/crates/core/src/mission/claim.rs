//! `mission task claim`: pick and hold one open task.
use super::cli::Result;
use super::tasks::Task;
fn check_claim(rows: &[Task], target: Option<&str>, author: &str, aid: &str) -> Result<()> {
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
    match rows.iter().find(|t| t.state == "claimed" && t.aid == aid) {
        Some(t) => Err(format!("already holding task {}", t.tid).into()),
        None => Ok(()),
    }
}
/// Automatic claims (no `target`) skip `Gate:` tasks and leave them out of
/// the claimed count.
pub fn claim(
    rows: &mut [Task],
    target: Option<&str>,
    author: &str,
    aid: &str,
    now: &str,
) -> Result<(String, String)> {
    check_claim(rows, target, author, aid)?;
    let done: Vec<_> = rows
        .iter()
        .filter(|t| t.state == "done")
        .map(|t| t.tid.clone())
        .collect();
    let (mut claimed, mut blocked) = (0, 0);
    for t in rows {
        if target.is_none() && t.title.starts_with("Gate:") {
            continue;
        }
        claimed += usize::from(t.state == "claimed");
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
