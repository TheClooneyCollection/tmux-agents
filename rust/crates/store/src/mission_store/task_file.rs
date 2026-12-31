//! Mission task files: reading and changing `ROOT.tasks` under the lock.
use super::{existing, files, read, writer, Update};
use crate::atomic::replace;
use std::path::{Path, PathBuf};
use ta_core::mission::{
    cli::{Args, Result},
    record::{self, field},
    tasks::{self, Live, Task},
};

fn task_file(path: &Path) -> PathBuf {
    let name = path.file_stem().unwrap().to_string_lossy();
    path.with_file_name(format!("{}.tasks", name.split('-').next().unwrap()))
}
pub fn read_tasks(path: &Path) -> Result<Vec<Task>> {
    tasks::read(&record::decode(&read(&task_file(path))?))
}
pub fn change_tasks(
    dir: &Path,
    a: &Args,
    now: impl Fn() -> Result<String>,
    live: impl FnOnce() -> Live,
) -> Result<String> {
    transaction(dir, a, now, live, |p, data| {
        let data = super::on_disk(p, data);
        replace(p, &data, None, None).map_err(|_| "cannot publish mission tasks".into())
    })
}
pub(super) fn transaction(
    dir: &Path,
    a: &Args,
    now: impl Fn() -> Result<String>,
    live: impl FnOnce() -> Live,
    write: impl FnOnce(&Path, &[u8]) -> Result<()>,
) -> Result<String> {
    let _guard = writer(dir)?;
    let path = existing(dir, a.args[0])?;
    existing(dir, a.args[0].split('-').next().unwrap())?;
    let mut rows = read_tasks(&path)?;
    let time = now()?;
    let author = if a.has("--from") {
        a.get("--from")
    } else {
        "user"
    };
    let (result, body) = if a.command == "import" {
        let mut docs = vec![];
        for p in files(Path::new(a.args[1]), ".md")? {
            if p.file_name().unwrap() != "README.md" {
                docs.push((p.display().to_string(), record::decode(&read(&p)?)))
            }
        }
        let names = tasks::import(&mut rows, &time, docs)?;
        (
            String::new(),
            format!("tasks imported by {author}: {names}"),
        )
    } else {
        tasks::change(
            &mut rows,
            a,
            author,
            &record::decode(field(&read(&path)?, "owner")),
            &time,
            live,
        )?
    };
    write(&task_file(&path), &record::encode(&tasks::encode(&rows)))?;
    Update {
        author,
        now: &now()?,
        edits: vec![],
        docs: vec![],
        kind: "progress",
        body: &body,
    }
    .save(&path)?;
    Ok(result)
}
