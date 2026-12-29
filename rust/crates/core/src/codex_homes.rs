//! Codex profile homes: `resolve_codex_homes`, `codex_home_for` and
//! `codex_profile_for_home`.
//!
//! The mapping is a whitespace-separated list of `profile=CODEX_HOME`
//! entries. An entry without `=` is both its own profile and home, as the
//! shell parameter expansions treat it.

use crate::settings::{self, Settings};
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;

pub const ENV: &str = "TMUX_AGENTS_CODEX_HOMES";
pub const OPTION: &str = "@tmux_agents_codex_homes";

/// Unquoted `for e in $codex_homes`: split on the default IFS.
fn entries(homes: &OsStr) -> impl Iterator<Item = (&[u8], &[u8])> {
    homes
        .as_bytes()
        .split(|b| matches!(b, b' ' | b'\t' | b'\n'))
        .filter(|e| !e.is_empty())
        .map(|e| match e.iter().position(|&b| b == b'=') {
            Some(i) => (&e[..i], &e[i + 1..]),
            None => (e, e),
        })
}

/// `codex_home_for`: the first home mapped to `profile`.
pub fn home_for<'a>(homes: &'a OsStr, profile: &OsStr) -> Option<&'a OsStr> {
    entries(homes)
        .find(|(p, _)| *p == profile.as_bytes())
        .map(|(_, home)| OsStr::from_bytes(home))
}

/// `codex_profile_for_home`: the first profile mapped to `home`.
pub fn profile_for_home<'a>(homes: &'a OsStr, home: &OsStr) -> Option<&'a OsStr> {
    entries(homes)
        .find(|(_, h)| *h == home.as_bytes())
        .map(|(profile, _)| OsStr::from_bytes(profile))
}

/// What `resolve_codex_homes` reads besides the option snapshot.
pub struct Inputs<'a> {
    /// `TMUX_AGENTS_INSTALL_NO_TMUX`.
    pub install_no_tmux: Option<&'a OsStr>,
    /// `TMUX_AGENTS_CODEX_HOMES`.
    pub env: Option<&'a OsStr>,
    /// `TMUX`.
    pub tmux: Option<&'a OsStr>,
}

/// `resolve_codex_homes`: environment, option, then the tmux global
/// environment. Install without tmux reads the environment only.
/// `global` returns raw `tmux show-environment -g TMUX_AGENTS_CODEX_HOMES`
/// output and runs only when the first two are empty inside tmux.
pub fn resolve<L: FnMut() -> Vec<u8>>(
    inputs: &Inputs,
    settings: &mut Settings<L>,
    global: impl FnOnce() -> Vec<u8>,
) -> OsString {
    if inputs.install_no_tmux == Some(OsStr::new("1")) {
        return inputs.env.unwrap_or_default().to_owned();
    }
    let value = settings.get(inputs.env, OPTION, "");
    if !value.is_empty() || inputs.tmux.unwrap_or_default().is_empty() {
        return value;
    }
    settings::global_environment(&global(), ENV).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(s: &str) -> &OsStr {
        OsStr::new(s)
    }

    fn settings(raw: &'static str) -> Settings<impl FnMut() -> Vec<u8>> {
        Settings::new(move || raw.as_bytes().to_vec())
    }

    // spawn-profile.sh: "<name> launches on <home>" for inherited, explicit
    // and resumed profiles, and "home-fallback" for a mapped CODEX_HOME.

    #[test]
    fn spawn_profile_launches_on_mapped_home() {
        let homes = os("second=/t/second other=/t/other");
        assert_eq!(home_for(homes, os("second")), Some(os("/t/second")));
        assert_eq!(home_for(homes, os("other")), Some(os("/t/other")));
        assert_eq!(home_for(homes, os("codex")), None);
    }

    #[test]
    fn spawn_profile_home_fallback() {
        let homes = os("second=/t/second other=/t/other");
        assert_eq!(profile_for_home(homes, os("/t/other")), Some(os("other")));
        assert_eq!(profile_for_home(homes, os("/t/none")), None);
    }

    // role-kind.sh: "Normal profile launches ... identify it by CODEX_HOME"
    // and "Unknown and unavailable environments keep ordinary Codex identity".

    #[test]
    fn role_kind_profile_identified_by_codex_home() {
        let homes = os("account=/t/account");
        assert_eq!(
            profile_for_home(homes, os("/t/account")),
            Some(os("account"))
        );
        assert_eq!(profile_for_home(homes, os("/unconfigured")), None);
        assert_eq!(profile_for_home(homes, os("")), None);
    }

    #[test]
    fn codex_homes_split_like_the_shell() {
        let homes = os("\t a=/x=y \n\nbare  b=\n");
        assert_eq!(home_for(homes, os("a")), Some(os("/x=y")));
        assert_eq!(home_for(homes, os("bare")), Some(os("bare")));
        assert_eq!(profile_for_home(homes, os("bare")), Some(os("bare")));
        assert_eq!(home_for(homes, os("b")), Some(os("")));
        assert_eq!(profile_for_home(homes, os("")), Some(os("b")));
        assert_eq!(home_for(os(""), os("")), None);
        // The first match wins in both directions.
        let homes = os("p=/one p=/two q=/one");
        assert_eq!(home_for(homes, os("p")), Some(os("/one")));
        assert_eq!(profile_for_home(homes, os("/one")), Some(os("p")));
    }

    #[test]
    fn codex_homes_resolve_order() {
        let tmux = Some(os("/tmp/s,1,0"));
        let global = || b"TMUX_AGENTS_CODEX_HOMES=g=/g\n".to_vec();
        let none = || -> Vec<u8> { unreachable!() };
        let mut empty = settings("");
        let inputs = |env, tmux| Inputs {
            install_no_tmux: None,
            env,
            tmux,
        };
        let env = Some(os("e=/e"));
        let option = "@tmux_agents_codex_homes o=/o\n";
        assert_eq!(
            resolve(&inputs(env, tmux), &mut settings(option), none),
            "e=/e"
        );
        assert_eq!(
            resolve(&inputs(None, tmux), &mut settings(option), none),
            "o=/o"
        );
        assert_eq!(resolve(&inputs(None, tmux), &mut empty, global), "g=/g");
        assert_eq!(
            resolve(&inputs(Some(os("")), tmux), &mut empty, global),
            "g=/g"
        );
        assert_eq!(resolve(&inputs(None, None), &mut empty, none), "");
        assert_eq!(resolve(&inputs(None, Some(os(""))), &mut empty, none), "");
        let unset = || b"-TMUX_AGENTS_CODEX_HOMES\n".to_vec();
        assert_eq!(resolve(&inputs(None, tmux), &mut empty, unset), "");
    }

    #[test]
    fn codex_homes_install_reads_environment_only() {
        let none = || -> Vec<u8> { unreachable!() };
        let mut unread = Settings::new(|| -> Vec<u8> { unreachable!() });
        let inputs = Inputs {
            install_no_tmux: Some(os("1")),
            env: Some(os("e=/e")),
            tmux: Some(os("/tmp/s,1,0")),
        };
        assert_eq!(resolve(&inputs, &mut unread, none), "e=/e");
        let inputs = Inputs {
            env: None,
            ..inputs
        };
        assert_eq!(resolve(&inputs, &mut unread, none), "");
    }
}
