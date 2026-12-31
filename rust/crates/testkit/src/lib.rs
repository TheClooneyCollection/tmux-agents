//! In-memory command harness. No global environment, files or server.
mod ask;
mod notes;
mod report;
pub use notes::NotesWorld;
mod claim;
pub use claim::ClaimWorld;
mod closed;
pub use closed::ClosedWorld;
mod mission;
pub use mission::MissionWorld;
mod board;
mod chip;
mod keys;
mod open;
pub use board::{BoardWorld, FakeGit};
pub use keys::KeysWorld;
mod picker_list;
pub use chip::ChipWorld;
pub use picker_list::ListWorld;
mod picker;
pub use picker::PickerWorld;
mod projects;
pub use projects::ProjectsWorld;
mod session;
pub use open::OpenWorld;
mod spawn;
pub use ask::{AskPane, AskWorld};
pub use report::ReportWorld;
pub use session::{Pane, Session};
pub use spawn::{SpawnPane, SpawnWorld};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};
pub use ta_store::store::MemStore;
use ta_tmux::{panes::Result, ports::*};

#[derive(Default)]
pub struct Fake {
    pub tmux: Session,
    pub system: System,
}
impl Fake {
    pub fn ports(&mut self) -> Ports<'_> {
        Ports {
            tmux: &mut self.tmux,
            fs: &self.system,
            env: &self.system,
            proc: &self.system,
            git: &self.system,
            clock: &self.system,
        }
    }
}

#[derive(Default)]
pub struct System {
    pub vars: BTreeMap<String, OsString>,
    pub elapsed: Duration,
    pub files: RefCell<BTreeMap<PathBuf, Vec<u8>>>,
    pub modified: BTreeMap<PathBuf, SystemTime>,
    pub links: BTreeSet<PathBuf>,
    pub calls: RefCell<Vec<Vec<String>>>,
    pub inputs: RefCell<Vec<Vec<u8>>>,
    pub replies: BTreeMap<String, Output>,
}
impl System {
    fn invoke(&self, program: &str, args: &[&str], input: &[u8]) -> Output {
        let mut call = vec![program.to_owned()];
        call.extend(args.iter().map(|s| s.to_string()));
        self.calls.borrow_mut().push(call);
        self.inputs.borrow_mut().push(input.to_vec());
        self.replies
            .get(program)
            .cloned()
            .unwrap_or_else(|| Output {
                stdout: input.to_vec(),
                code: 0,
            })
    }
}
impl Environment for System {
    fn var(&self, name: &str) -> Option<OsString> {
        self.vars.get(name).cloned()
    }
}
impl Clock for System {
    fn now(&self) -> SystemTime {
        SystemTime::UNIX_EPOCH + self.elapsed
    }
}
impl Files for System {
    fn entries(&self, path: &Path) -> Vec<PathBuf> {
        self.files
            .borrow()
            .keys()
            .chain(self.links.iter())
            .filter_map(|file| {
                let name = file.strip_prefix(path).ok()?.components().next()?;
                Some(path.join(name))
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.files
            .borrow()
            .get(path)
            .cloned()
            .ok_or(io::ErrorKind::NotFound.into())
    }
    fn is_file(&self, path: &Path) -> bool {
        self.files.borrow().contains_key(path)
    }
    fn is_link(&self, path: &Path) -> bool {
        self.links.contains(path)
    }
    fn prune_messages(&self, dir: &Path, now: SystemTime) -> io::Result<()> {
        self.files.borrow_mut().retain(|file, _| {
            !file.starts_with(dir)
                || self.is_link(file)
                || !file.as_os_str().as_encoded_bytes().ends_with(b".txt")
                || !self.modified.get(file).is_some_and(|m| {
                    now.duration_since(*m)
                        .is_ok_and(|age| age > ta_store::messages::PRUNE_AGE)
                })
        });
        Ok(())
    }
}
impl Process for System {
    fn filter(&self, program: &str, args: &[&str], input: &[u8]) -> io::Result<Output> {
        Ok(self.invoke(program, args, input))
    }
    fn screen(&self, args: &[&str], pane: Option<&str>) -> Result<Output> {
        Ok(self.invoke("mcp", args, pane.unwrap_or_default().as_bytes()))
    }
}
impl Git for System {
    fn git(&self, dir: &Path, args: &[&str]) -> io::Result<Output> {
        Ok(self.invoke("git", args, dir.as_os_str().as_encoded_bytes()))
    }
}
