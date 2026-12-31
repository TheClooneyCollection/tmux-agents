//! The registry and mailbox actions of `tmux_agents_core.py`, called in
//! process. Each runs under the Python umask (0o077), restored afterwards.
pub mod mailbox;
pub mod registry;

use std::ffi::OsStr;

/// What a core action printed and the status it ended with.
pub(crate) struct Reply {
    pub out: Vec<u8>,
    pub code: u8,
}

impl Reply {
    pub(crate) fn ok(&self) -> bool {
        self.code == 0
    }

    /// The output as `$(...)` keeps it: lossy text without trailing newlines.
    pub(crate) fn text(&self) -> String {
        let text = String::from_utf8_lossy(&self.out);
        text.trim_end_matches('\n').to_owned()
    }
}

/// `f` under the Python umask, the caller's mask put back afterwards.
pub(crate) fn private_umask<T>(f: impl FnOnce() -> T) -> T {
    // SAFETY: umask has no preconditions; the old mask is put back below.
    let mask = unsafe { libc::umask(0o077) };
    let result = f();
    // SAFETY: as above.
    unsafe { libc::umask(mask) };
    result
}

/// `agents_core ARGS...` in process, `body` standing for its stdin. An
/// invalid call reports as the unit dispatch did and ends with status 2.
pub(crate) fn call(args: &[&OsStr], body: &[u8]) -> Reply {
    if args.iter().any(|a| a.to_str().is_none()) {
        return invalid("argument is not valid UTF-8");
    }
    let args: Vec<&str> = args.iter().filter_map(|a| a.to_str()).collect();
    try_call(&args, body).unwrap_or_else(|| invalid("invalid arguments or unsupported input"))
}

/// [`call`] that says nothing about an invalid call and returns `None`.
pub(crate) fn try_call(args: &[&str], body: &[u8]) -> Option<Reply> {
    let mail = matches!(
        args.first(),
        Some(&("publish" | "import" | "mail" | "retain" | "delivered"))
    );
    let done = private_umask(|| match mail {
        true => mailbox::exec(args, body),
        false => registry::exec(args),
    });
    done.map(|(out, code)| Reply { out, code })
}

/// `fixture core ARGS...`: the core actions for shell suites, stdin read
/// as the body.
#[cfg(feature = "test-units")]
pub(crate) fn fixture(args: &[&str]) -> Result<(), u8> {
    let mut body = Vec::new();
    let mail = matches!(args.first(), Some(&("publish" | "retain")));
    if mail && std::io::Read::read_to_end(&mut std::io::stdin(), &mut body).is_err() {
        return Err(1);
    }
    let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    let reply = call(&args, &body);
    let _ = std::io::Write::write_all(&mut std::io::stdout(), &reply.out);
    match reply.code {
        0 => Ok(()),
        code => Err(code),
    }
}

fn invalid(reason: &str) -> Reply {
    eprintln!("tmux-agents-rs: core: {reason}");
    Reply {
        out: Vec::new(),
        code: 2,
    }
}
