//! Embeds the commit as TMUX_AGENTS_COMMIT for `--version`. Order: the
//! TMUX_AGENTS_COMMIT build variable, the enclosing checkout, then
//! commit.txt, which `git archive` (release tarballs) fills in through
//! export-subst. Builds with none of these print the version alone.
use std::{fs, io::Write, process::Command};

/// One Cargo directive on stdout, where Cargo reads them.
fn cargo(line: &str) {
    writeln!(std::io::stdout(), "cargo:{line}").expect("cargo reads stdout");
}

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    (out.status.success() && !text.is_empty()).then_some(text)
}

/// The checkout's commit, only when this crate is tracked in it: a tarball
/// unpacked inside another repository must not report that one's commit.
fn checkout() -> Option<String> {
    for path in ["HEAD", "packed-refs"] {
        if let Some(file) = git(&["rev-parse", "--git-path", path]) {
            cargo(&format!("rerun-if-changed={file}"));
        }
    }
    if let Some(head) = git(&["symbolic-ref", "-q", "HEAD"]) {
        if let Some(file) = git(&["rev-parse", "--git-path", &head]) {
            cargo(&format!("rerun-if-changed={file}"));
        }
    }
    git(&["ls-files", "--error-unmatch", "build.rs"])?;
    git(&["rev-parse", "--short=7", "HEAD"])
}

fn archive() -> Option<String> {
    let text = fs::read_to_string("commit.txt").ok()?.trim().to_owned();
    (!text.is_empty() && !text.contains('$')).then_some(text)
}

fn main() {
    cargo("rerun-if-changed=build.rs");
    cargo("rerun-if-changed=commit.txt");
    cargo("rerun-if-env-changed=TMUX_AGENTS_COMMIT");
    let commit = std::env::var("TMUX_AGENTS_COMMIT")
        .ok()
        .filter(|c| !c.is_empty())
        .or_else(checkout)
        .or_else(archive)
        .unwrap_or_default();
    cargo(&format!("rustc-env=TMUX_AGENTS_COMMIT={commit}"));
}
