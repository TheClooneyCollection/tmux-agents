//! The launch a chain makes: the `TMUX_START_CHAIN_*` hand-off read at
//! lines 29 to 55, the frozen profile's main arguments (lines 364 to 373)
//! and the clean-terminal check both chain launches make (lines 181 to 203).
use super::super::plan::{self, Agent};
use super::shell::{argv, die, is_tty, tty, Ctx, Res};
use std::{
    ffi::{OsStr, OsString},
    io::{self, Write},
    os::unix::ffi::{OsStrExt, OsStringExt},
};
use ta_core::config::active;

/// A frozen profile: its blob, name, revision and main arguments.
pub struct Frozen {
    pub blob: OsString,
    pub name: OsString,
    pub revision: OsString,
    main_args: OsString,
}

/// What the outer chain launcher handed over, and the bootstrap state.
#[derive(Default)]
pub struct Inner {
    pub work: bool,
    pub resume: OsString,
    pub frozen: Option<Frozen>,
    /// `chain_bootstrap_pending`: the frozen launch has not reached its agent.
    pub pending: bool,
    pub status: OsString,
    pub current: bool,
    pub caller_dir: OsString,
    pub attempt_id: OsString,
    pub brief: OsString,
    /// `$identity_format` from the terminal check.
    pub format: String,
    pub delivery: Option<super::resume::Delivery>,
}

/// `X="${VAR:-}"` then `unset VAR`.
fn take(cx: &mut Ctx, key: &str) -> OsString {
    let value = cx.var(key).unwrap_or_default();
    cx.set(key, None);
    value
}

impl Inner {
    /// Lines 29 to 55, in their order. A frozen profile replaces the Codex homes.
    pub fn from_env(cx: &mut Ctx) -> Res<Self> {
        let work = take(cx, "TMUX_START_CHAIN_WORK") == "1";
        let resume = take(cx, "TMUX_START_CHAIN_RESUME");
        let blob = take(cx, "TMUX_START_CHAIN_PROFILE");
        let status = take(cx, "TMUX_START_CHAIN_STATUS");
        let current = take(cx, "TMUX_START_CHAIN_CURRENT") == "1";
        let caller_dir = take(cx, "TMUX_START_CHAIN_CALLER_DIR");
        let attempt_id = take(cx, "TMUX_START_CHAIN_ID");
        let frozen = if blob.is_empty() {
            None
        } else {
            let decoded = active::decode(blob.as_bytes()).map_err(|msg| {
                let _ = io::stderr().write_all(&[b"chain profile: ", &msg[..], b"\n"].concat());
            });
            let Ok(decoded) = decoded else {
                return die("invalid frozen chain profile");
            };
            let text = |b: Vec<u8>| OsString::from_vec(b);
            let [main, ..] = decoded.rows;
            let (name, revision) = (text(decoded.name), text(decoded.revision));
            cx.codex_homes = text(decoded.codex_homes);
            let main_args = text(main.args);
            Some(Frozen {
                blob,
                name,
                revision,
                main_args,
            })
        };
        Ok(Self {
            work,
            resume,
            pending: frozen.is_some(),
            frozen,
            status,
            current,
            caller_dir,
            attempt_id,
            ..Self::default()
        })
    }

    /// Lines 364 to 373: the brief stays separate from the role's argv.
    pub fn apply(&mut self, agent: &mut Agent) {
        let Some(frozen) = &self.frozen else {
            return;
        };
        self.brief = agent.args.first().cloned().unwrap_or_default();
        let first = frozen.main_args.as_bytes().split(|&b| b == b'\n').next();
        agent.args = first
            .unwrap_or_default()
            .split(|&b| b == b' ' || b == b'\t')
            .filter(|w| !w.is_empty())
            .map(|w| OsStr::from_bytes(w).to_owned())
            .collect();
        agent.template_count = agent.args.len();
    }
}

/// `verify_chain_terminal`: this pane's own foreground terminal, with no
/// identity on the pane. Returns the pane and the identity format.
pub fn verify_terminal(cx: &mut Ctx) -> Res<(OsString, String)> {
    let pane = cx.var("TMUX_PANE").unwrap_or_default();
    let stdin_tty = tty();
    let pane_tty = if pane.as_bytes().starts_with(b"%") {
        let format = OsStr::new("#{pane_tty}");
        cx.tmux(&argv("display -p -t", &[&pane, format]), true).1
    } else {
        OsString::new()
    };
    let own = is_tty(0) && plan::owns_terminal(stdin_tty.as_bytes(), pane_tty.as_bytes());
    let mut format = String::new();
    let occupied = |f: &str| {
        format = f.to_owned();
        let args = argv("display -p -t", &[&pane, OsStr::new(f)]);
        !cx.tmux(&args, false).1.is_empty()
    };
    plan::verify_chain_terminal(own, is_tty(1), plan::foreground, occupied).or_else(die)?;
    cx.set("FROM_PANE", None);
    Ok((pane, format))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frozen_main_arguments_replace_the_brief() {
        let mut inner = Inner {
            frozen: Some(Frozen {
                blob: "b".into(),
                name: "alpha".into(),
                revision: "r".into(),
                main_args: " --model\topus  --name={name}\nignored".into(),
            }),
            ..Inner::default()
        };
        let mut agent = Agent {
            args: vec!["brief text".into()],
            ..Agent::default()
        };
        inner.apply(&mut agent);
        assert_eq!(inner.brief, "brief text");
        assert_eq!(agent.args, ["--model", "opus", "--name={name}"]);
        assert_eq!(agent.template_count, 3);
    }

    #[test]
    fn without_a_profile_the_arguments_stay() {
        let mut inner = Inner::default();
        let mut agent = Agent {
            args: vec!["prompt".into()],
            ..Agent::default()
        };
        inner.apply(&mut agent);
        assert!(inner.brief.is_empty());
        assert_eq!(agent.args, ["prompt"]);
    }
}
