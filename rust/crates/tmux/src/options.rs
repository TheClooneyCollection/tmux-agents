//! The tmux side of settings: one lazy `tmux show-options -g` per process
//! and the `show-environment -g` fallback for Codex homes.
//!
//! `None` runs plain `tmux`, which finds its server through `TMUX` exactly
//! as the shell code does; `Some` targets an explicit client.

use crate::cmd::Tmux;
use std::ffi::OsString;
use std::process::{Command, Stdio};
use ta_core::codex_homes::{self, Inputs};
use ta_core::settings::Settings;

fn command(tmux: Option<&Tmux>) -> Command {
    tmux.map_or_else(|| Command::new("tmux"), Tmux::command)
}

/// Stdout of a tmux query with stderr discarded. A failed or missing tmux
/// yields what it printed, usually nothing, as `$(... 2>/dev/null)` does.
fn query(tmux: Option<&Tmux>, args: &[&str]) -> Vec<u8> {
    command(tmux)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|out| out.stdout)
        .unwrap_or_default()
}

/// Raw `tmux show-options -g` output.
pub fn show_options(tmux: Option<&Tmux>) -> Vec<u8> {
    query(tmux, &["show-options", "-g"])
}

/// The per-process settings cache, loading on first read.
pub fn settings(tmux: Option<&Tmux>) -> Settings<impl FnMut() -> Vec<u8> + '_> {
    Settings::new(move || show_options(tmux))
}

/// `resolve_codex_homes` against the process environment.
pub fn codex_homes<L: FnMut() -> Vec<u8>>(
    tmux: Option<&Tmux>,
    settings: &mut Settings<L>,
) -> OsString {
    let var = |name: &str| std::env::var_os(name);
    let (install, env, tmux_env) = (
        var("TMUX_AGENTS_INSTALL_NO_TMUX"),
        var(codex_homes::ENV),
        var("TMUX"),
    );
    let inputs = Inputs {
        install_no_tmux: install.as_deref(),
        env: env.as_deref(),
        tmux: tmux_env.as_deref(),
    };
    codex_homes::resolve(&inputs, settings, || {
        query(tmux, &["show-environment", "-g", codex_homes::ENV])
    })
}

/// `settings_get` against the process environment.
pub fn get<L: FnMut() -> Vec<u8>>(
    settings: &mut Settings<L>,
    env: &str,
    key: &str,
    default: &str,
) -> OsString {
    let value = (!env.is_empty()).then(|| std::env::var_os(env)).flatten();
    settings.get(value.as_deref(), key, default)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::io;

    struct Server(Tmux);
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.run(&["kill-server"]);
        }
    }

    // settings.sh: "quoted values decoded as data" and "multiple reads use
    // one option snapshot", against a private tmux server.
    #[test]
    fn settings_quoted_values_decoded_from_private_server() -> io::Result<()> {
        let name = format!(
            "ta-options-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let client = Tmux::named(&name)?;
        match client.run(&["-V"]) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                eprintln!("skipping private options: tmux not found");
                return Ok(());
            }
            result => assert!(result?.status.success()),
        }
        let server = Server(client);
        let tmux = &server.0;
        let tricky = "one=\"two words\" literal=$(touch NEVER) slash=\\\nnext\tline 'q' é";
        let out = tmux
            .command()
            .env("SHELL", "/bin/sh")
            .args(["-f", "/dev/null", "new-session", "-d", "/bin/cat", ";"])
            .args(["set", "-g", "@tmux_agents_codex_homes", tricky, ";"])
            .args(["set", "-g", "@tmux_agents_blink_secs", "", ";"])
            .args(["set", "-g", "@tmux_agents_plain", "a b"])
            .output()?;
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let calls = Cell::new(0);
        let mut settings = Settings::new(|| {
            calls.set(calls.get() + 1);
            show_options(Some(tmux))
        });
        let first = settings.option("@tmux_agents_codex_homes", "");
        let second = get(&mut settings, "", "@tmux_agents_codex_homes", "");
        assert_eq!(first, tricky);
        assert_eq!(first, second);
        assert_eq!(settings.option("@tmux_agents_blink_secs", "60"), "60");
        assert_eq!(settings.option("@tmux_agents_plain", ""), "a b");
        assert_eq!(settings.option("@tmux_agents_unset", "d"), "d");
        assert_eq!(calls.get(), 1);
        Ok(())
    }

    #[test]
    fn tests_run_off_the_user_tmux_server() {
        // ci/rust-test-runner.sh (rust/.cargo/config.toml) clears these.
        for name in ["TMUX", "TMUX_PANE"] {
            assert!(std::env::var_os(name).is_none(), "{name} is set in a test");
        }
        let private = std::env::var_os("TMUX_AGENTS_TEST_TMUX");
        assert!(
            private.is_some(),
            "tests must run through ci/rust-test-runner.sh"
        );
        assert_eq!(std::env::var_os("TMUX_TMPDIR"), private);
    }
}
