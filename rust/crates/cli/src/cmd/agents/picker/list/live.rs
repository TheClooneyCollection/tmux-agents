//! The production [`PickerList`] on the shared host: the environment, the
//! session records and the list builder.
use super::super::{var, PROJECTION};
use std::{fs, io, process::ExitCode};
use ta_tmux::ports::PickerList;

pub(in crate::cmd::agents) type Live<'a> = crate::adapters::live::Live<'a>;

impl PickerList for Live<'_> {
    fn var(&self, key: &str) -> String {
        var(key)
    }
    fn rows(&mut self, mode: &str, scope: &str, client: &str) -> (Vec<u8>, ExitCode) {
        let sessions = crate::adapters::sessions_dir();
        let built = crate::cmd::list_build::picker_rows(
            sessions.as_os_str(),
            PROJECTION,
            mode,
            scope,
            client.as_ref(),
        );
        built.unwrap_or_else(|code| (Vec::new(), code))
    }
    fn write(&mut self, path: &str, text: &str) -> io::Result<()> {
        fs::write(path, text)
    }
}
