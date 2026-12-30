//! The one shared pane host (M151 T97m): option writes through the Rust
//! registry helpers and lookups through [`super::native`].

use super::native;
use crate::units::Outcome;
use std::process::ExitCode;
use ta_tmux::panes::{Error, Host, Result};

/// The pane host of the program named in `.0`, such as `tmux-peers`.
pub struct Native(pub &'static str);

impl Native {
    /// The unit's exit: a `die` prints `PROGRAM: MESSAGE`, failures exit 1.
    pub(crate) fn finish(&self, result: Result<()>) -> Outcome {
        match result {
            Ok(()) => Some(ExitCode::SUCCESS),
            Err(e) => {
                if let Error::Die(s) = e {
                    eprintln!("{}: {s}", self.0)
                }
                Some(ExitCode::FAILURE)
            }
        }
    }
}

fn registry_value(out: Option<std::result::Result<String, ()>>) -> String {
    out.and_then(|r| r.ok()).unwrap_or_default()
}

impl Host for Native {
    fn set(&mut self, p: &str, k: &str, v: Option<&str>) -> Result<()> {
        match v {
            Some(v) => super::agent_set(p, &[k, v]),
            None => super::agent_unset_quiet(p, &[k]),
        }
        .map_err(|_| Error::Fail)
    }
    fn get(&mut self, p: &str, k: &str) -> String {
        registry_value(native::registry_get(p, k))
    }
    fn ensure_id(&mut self, p: &str) -> Result<()> {
        native::ensure_id(&native::tmux(), p).map_err(|()| Error::Fail)
    }
    fn name_kind(&mut self, p: &str) -> String {
        native::name_kind(&native::tmux(), p)
    }
    fn name_by_id(&mut self, id: &str) -> String {
        native::name_by_id(&native::tmux(), id)
    }
    fn pause(&mut self) {
        native::pause()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unreadable_option_is_empty() {
        assert_eq!(registry_value(None), "");
        assert_eq!(registry_value(Some(Err(()))), "");
        assert_eq!(registry_value(Some(Ok("a".into()))), "a");
    }
}
