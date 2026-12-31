//! Shell command records from `bin/lib.sh`: `shell_commands_dir`,
//! `clear_shell_command`, `clear_owned_shell_commands` and
//! `disown_shell_commands`.
//!
//! Records are `cID.record` files beside `cID.command` under `commands/`,
//! guarded by the directory's `.lock`. tmux lives in another crate, so the
//! pane query and kill come in through [`Panes`].
use crate::lock;
use std::{
    ffi::OsStr,
    fs::{self, OpenOptions},
    io::{self, Write},
    os::unix::{ffi::OsStrExt, fs::OpenOptionsExt},
    path::{Path, PathBuf},
};
use ta_core::{ids::valid_command_id, kv::old_lines};

#[derive(Debug)]
pub enum Error {
    /// `die 'invalid command ID'`.
    InvalidId,
    /// A Perl `die`; the helper exits non-zero.
    Io(io::Error),
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

/// The tmux side of `clear_shell_command`.
pub trait Panes {
    /// First line of `tmux display-message -p -t PANE '#{@shell_command_id}'`.
    fn command_id(&mut self, pane: &str) -> String;
    /// `tmux kill-pane -t PANE`, status ignored.
    fn kill(&mut self, pane: &str);
}

/// `shell_commands_dir`: `${sessions%/sessions}/commands`.
pub fn commands_dir(sessions: &Path) -> PathBuf {
    let raw = sessions.as_os_str().as_bytes();
    let base = raw.strip_suffix(b"/sessions").unwrap_or(raw);
    Path::new(OsStr::from_bytes(base)).join("commands")
}

fn file(dir: &Path, name: &[u8]) -> PathBuf {
    dir.join(OsStr::from_bytes(name))
}

fn lines(raw: &[u8]) -> impl Iterator<Item = &[u8]> {
    raw.split(|&b| b == b'\n')
}

/// The last `/^pane=(%[0-9]+)$/` line of a record, as the Perl loop keeps it.
fn record_pane(raw: &[u8]) -> Option<&[u8]> {
    let digits = |n: &[u8]| !n.is_empty() && n.iter().all(u8::is_ascii_digit);
    let line = raw
        .split(|&b| b == b'\n')
        .rfind(|l| l.strip_prefix(b"pane=%").is_some_and(digits))?;
    Some(&line[5..])
}

/// `clear_shell_command ID`: kill the pane still running this command, then
/// remove its record, command and any unrenamed `ID.record.*` temporaries.
pub fn clear(dir: &Path, id: &str, panes: &mut dyn Panes) -> Result<(), Error> {
    if !valid_command_id(id) {
        return Err(Error::InvalidId);
    }
    if !dir.is_dir() {
        return Ok(());
    }
    let _lock = lock::locked(&dir.join(".lock"), true)?;
    let record = file(dir, format!("{id}.record").as_bytes());
    let raw = old_lines(fs::read(&record).unwrap_or_default());
    if let Some(pane) = record_pane(&raw) {
        let pane = String::from_utf8_lossy(pane).into_owned();
        if panes.command_id(&pane) == id {
            panes.kill(&pane);
        }
    }
    let _ = fs::remove_file(&record);
    let _ = fs::remove_file(file(dir, format!("{id}.command").as_bytes()));
    let temporary = format!("{id}.record.");
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry
            .file_name()
            .as_bytes()
            .starts_with(temporary.as_bytes())
        {
            let _ = fs::remove_file(entry.path());
        }
    }
    Ok(())
}

/// `sed -n 's/^parent=//p'` inside `$(...)`: every value, newline joined.
fn parents(raw: &[u8]) -> Vec<u8> {
    let values: Vec<&[u8]> = lines(raw)
        .filter_map(|line| line.strip_prefix(b"parent="))
        .collect();
    let mut joined = values.join(&b'\n');
    while joined.last() == Some(&b'\n') {
        joined.pop();
    }
    joined
}

/// Bash's `"$dir"/*.record`: visible names, sorted.
fn records(dir: &Path) -> Vec<Vec<u8>> {
    let mut names: Vec<Vec<u8>> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().as_bytes().to_vec())
        .filter(|n| n.ends_with(b".record") && !n.starts_with(b"."))
        .collect();
    names.sort();
    names
}

/// `clear_owned_shell_commands OWNER`: clear each record whose parent is
/// `owner`, stopping at the first failure as `set -e` does.
pub fn clear_owned(dir: &Path, owner: &str, panes: &mut dyn Panes) -> Result<(), Error> {
    if owner.is_empty() {
        return Ok(());
    }
    for name in records(dir) {
        let path = file(dir, &name);
        if !path.is_file()
            || parents(&old_lines(fs::read(&path).unwrap_or_default())) != owner.as_bytes()
        {
            continue;
        }
        let id = String::from_utf8_lossy(&name[..name.len() - 7]).into_owned();
        clear(dir, &id, panes)?;
    }
    Ok(())
}

/// Perl `s/^KEY=.*$/KEY=/m`: blank the first such line's value.
fn blank_first(text: &mut Vec<u8>, key: &[u8]) {
    let mut start = 0;
    while start <= text.len() {
        let end = text[start..]
            .iter()
            .position(|&b| b == b'\n')
            .map_or(text.len(), |at| start + at);
        if text[start..end].starts_with(key) {
            text.drain(start + key.len()..end);
            return;
        }
        start = end + 1;
    }
}

/// `/^c[0-9a-f]{12}\.record$/`, where `$` also matches before a final newline.
fn record_name(name: &[u8]) -> bool {
    let name = name.strip_suffix(b"\n").unwrap_or(name);
    name.strip_suffix(b".record")
        .and_then(|id| std::str::from_utf8(id).ok())
        .is_some_and(valid_command_id)
}

/// A command record's bytes on disk: the `key=value` lines as built, or one
/// JSON object in the format 2 layout (`json`). Every reader takes both.
pub fn layout(data: &[u8], json: bool) -> Vec<u8> {
    match json {
        true => crate::convert::kv_record_bytes(data).value,
        false => data.to_vec(),
    }
}

/// [`layout`] for this process's state format.
pub fn on_disk(data: &[u8]) -> Vec<u8> {
    layout(data, crate::state_version::writes_new())
}

/// A file opened under Perl's `umask 0077`.
fn private(path: &Path, truncate: bool) -> io::Result<fs::File> {
    let mut options = OpenOptions::new();
    options.create(true).mode(0o600);
    if truncate {
        options.write(true).truncate(true);
    } else {
        options.append(true);
    }
    options.open(path)
}

/// Rewrite one owned record without its owner, through `NAME.PID`.
fn disown_one(dir: &Path, name: &[u8], owner: &[u8]) -> io::Result<()> {
    let Ok(mut text) = fs::read(file(dir, name)).map(old_lines) else {
        return Ok(());
    };
    let wanted = [&b"parent="[..], owner].concat();
    if !lines(&text).any(|line| line == wanted) {
        return Ok(());
    }
    blank_first(&mut text, b"parent=");
    blank_first(&mut text, b"parent_name=");
    let pid = format!(".{}", std::process::id());
    let tmp = file(dir, &[name, pid.as_bytes()].concat());
    let mut out = private(&tmp, true)?;
    out.write_all(&on_disk(&text))?;
    drop(out);
    fs::rename(&tmp, file(dir, name))
}

/// `disown_shell_commands OWNER`: `--keep-children` keeps live command panes
/// and finished rows, but clears their `parent` and `parent_name`.
pub fn disown(dir: &Path, owner: &str) -> io::Result<()> {
    if owner.is_empty() || !dir.is_dir() {
        return Ok(());
    }
    let path = dir.join(".lock");
    drop(private(&path, false)?);
    let _lock = lock::locked(&path, true)?;
    for entry in fs::read_dir(dir)? {
        let name = entry?.file_name();
        if record_name(name.as_bytes()) {
            disown_one(dir, name.as_bytes(), owner.as_bytes())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    const OWNER: &str = "a0000000000a1";
    const ID: &str = "c00000000000a";
    const OTHER: &str = "c00000000000b";

    struct Live {
        ids: Vec<(String, String)>,
        killed: Vec<String>,
    }

    impl Panes for Live {
        fn command_id(&mut self, pane: &str) -> String {
            let hit = self.ids.iter().find(|(p, _)| p == pane);
            hit.map(|(_, id)| id.clone()).unwrap_or_default()
        }
        fn kill(&mut self, pane: &str) {
            self.killed.push(pane.into());
        }
    }

    fn live(ids: &[(&str, &str)]) -> Live {
        let ids = ids
            .iter()
            .map(|(p, i)| ((*p).into(), (*i).into()))
            .collect();
        Live {
            ids,
            killed: vec![],
        }
    }

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ta-shellcmd-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn put(dir: &Path, name: &str, text: &str) {
        fs::write(dir.join(name), text).unwrap();
    }

    #[test]
    fn shell_commands_dir_strips_sessions() {
        let dir = commands_dir(Path::new("/s/tmux-agents/sessions"));
        assert_eq!(dir, Path::new("/s/tmux-agents/commands"));
        assert_eq!(commands_dir(Path::new("/s/x")), Path::new("/s/x/commands"));
    }

    #[test]
    fn command_panes_clear_kills_live_pane_and_removes_files() -> Result<(), Error> {
        let dir = scratch("clear");
        put(
            &dir,
            &format!("{ID}.record"),
            "pane=%9\npane=bad\nstatus=running\n",
        );
        put(&dir, &format!("{ID}.command"), "true");
        put(&dir, &format!("{ID}.record.123"), "partial");
        put(&dir, &format!("{OTHER}.record"), "pane=%9\n");
        let mut panes = live(&[("%9", ID)]);
        clear(&dir, ID, &mut panes)?;
        assert_eq!(panes.killed, ["%9"]);
        for gone in [".record", ".command", ".record.123"] {
            assert!(!dir.join(format!("{ID}{gone}")).exists(), "{gone}");
        }
        assert!(dir.join(format!("{OTHER}.record")).exists());
        // A reused pane running another command survives.
        let mut panes = live(&[("%9", ID)]);
        clear(&dir, OTHER, &mut panes)?;
        assert!(panes.killed.is_empty());
        Ok(())
    }

    #[test]
    fn command_panes_clear_rejects_invalid_and_missing_dir() {
        let dir = scratch("invalid");
        let mut panes = live(&[]);
        assert!(matches!(
            clear(&dir, "c123", &mut panes),
            Err(Error::InvalidId)
        ));
        assert!(clear(&dir.join("absent"), ID, &mut panes).is_ok());
        assert!(!dir.join("absent").exists());
    }

    #[test]
    fn command_panes_finished_records_removed_with_stable_owner() -> Result<(), Error> {
        let dir = scratch("owned");
        put(
            &dir,
            &format!("{ID}.record"),
            &format!("parent={OWNER}\nstatus=0\n"),
        );
        put(&dir, &format!("{OTHER}.record"), "parent=a0000000000b2\n");
        // Two parent lines never equal one owner, as `sed -n p` prints both.
        put(
            &dir,
            "c00000000000c.record",
            &format!("parent={OWNER}\nparent=x\n"),
        );
        let mut panes = live(&[]);
        clear_owned(&dir, OWNER, &mut panes)?;
        assert!(!dir.join(format!("{ID}.record")).exists());
        assert!(dir.join(format!("{OTHER}.record")).exists());
        assert!(dir.join("c00000000000c.record").exists());
        put(&dir, "bad.record", &format!("parent={OWNER}\n"));
        let err = clear_owned(&dir, OWNER, &mut panes);
        assert!(matches!(err, Err(Error::InvalidId)));
        Ok(())
    }

    #[test]
    fn command_panes_keep_children_disowns_records() -> io::Result<()> {
        let dir = scratch("disown");
        let owned = format!("status=0\nparent={OWNER}\nparent_name=keeper\nparent=again\n");
        put(&dir, &format!("{ID}.record"), &owned);
        put(&dir, &format!("{OTHER}.record"), "parent=a0000000000b2\n");
        disown(&dir, OWNER)?;
        let text = fs::read_to_string(dir.join(format!("{ID}.record")))?;
        assert_eq!(text, "status=0\nparent=\nparent_name=\nparent=again\n");
        let mode = fs::metadata(dir.join(format!("{ID}.record")))?
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(
            fs::metadata(dir.join(".lock"))?.permissions().mode() & 0o777,
            0o600
        );
        let other = fs::read_to_string(dir.join(format!("{OTHER}.record")))?;
        assert_eq!(other, "parent=a0000000000b2\n");
        assert!(disown(&dir.join("absent"), OWNER).is_ok());
        Ok(())
    }

    #[test]
    fn command_records_in_the_new_format_read_and_disown_as_the_old() -> io::Result<()> {
        let dir = scratch("json");
        let old = b"pane=%7\nparent=a000000000001\nparent_name=boss\nstatus=done\n";
        let new = crate::convert::kv_record_bytes(old).value;
        put(
            &dir,
            "c00000000000b.record",
            std::str::from_utf8(&new).unwrap(),
        );
        assert_eq!(parents(&old_lines(new)), b"a000000000001");
        disown(&dir, "a000000000001")?;
        let text = fs::read(dir.join("c00000000000b.record"))?;
        assert_eq!(text, b"pane=%7\nparent=\nparent_name=\nstatus=done\n");
        fs::remove_dir_all(dir)
    }

    #[test]
    fn format_two_command_records_are_json_and_disown_back() -> io::Result<()> {
        let dir = scratch("v2");
        let old = b"command_id=c0123456789ab\nparent=%1\nparent_name=me\nstatus=ok\n";
        let json = layout(old, true);
        assert!(json.starts_with(b"{"));
        assert_eq!(layout(old, false), old);
        fs::write(dir.join("c0123456789ab.record"), &json)?;
        disown(&dir, "%1")?;
        let text = old_lines(fs::read(dir.join("c0123456789ab.record"))?);
        assert!(lines(&text).any(|l| l == b"parent="));
        fs::remove_dir_all(dir)
    }

    #[test]
    fn command_panes_blank_first_matches_perl_substitution() {
        let mut text = b"parent_name=x\nparent=y".to_vec();
        blank_first(&mut text, b"parent=");
        assert_eq!(text, b"parent_name=x\nparent=");
        assert!(record_name(b"c00000000000a.record"));
        assert!(!record_name(b"c00000000000a.record.1"));
    }
}
