//! The production [`PickerList`]: the environment, tmux, the session
//! records and the list builder.
use super::super::{here, tm, var, PROJECTION};
use std::{
    fs,
    io::{self, Write},
    process::ExitCode,
};
use ta_tmux::{
    panes::{Error, Result},
    ports::PickerList,
};

pub struct Live;

/// Give every agent pane and closed record an agent ID.
pub(in crate::cmd::agents::picker) fn ensure_ids() -> Result<()> {
    let sessions = crate::adapters::sessions_dir();
    ta_store::identity::ensure_agent_ids(&mut crate::adapters::Plain, &sessions, None).map_err(
        |e| {
            eprintln!("{e}");
            Error::Fail
        },
    )
}

impl PickerList for Live {
    fn var(&self, key: &str) -> String {
        var(key)
    }
    fn require(&self) -> Result<()> {
        crate::cmd::agents::chip::require_tmux()
    }
    fn ensure_ids(&mut self) -> Result<()> {
        ensure_ids()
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
    fn out(&mut self, bytes: &[u8]) {
        let _ = io::stdout().write_all(bytes);
    }
    fn tmux(&mut self, args: &[&str]) -> Result<String> {
        tm(args)
    }
    fn viewer(&self) -> String {
        here()
    }
}
