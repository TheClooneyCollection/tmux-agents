//! The socket half of `relay` in `bin/tmux-agents-run`: mailbox paste
//! injection, terminal query replies, snapshots and streams. Human keys
//! wait until an injected paste and its Enter are both written.

mod snapshots;
mod streams;
#[cfg(test)]
mod tests;

use crate::{
    emulator::Terminal,
    pty::{isatty, resize, Hooks, Io, Registration},
};
use snapshots::Snapshots;
use std::{
    io,
    os::fd::{AsRawFd, RawFd},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use ta_core::json::Value;
use ta_store::{
    atomic, lock,
    mailbox::{self, Message},
    registry::{self as reg, get, put, Map},
};

fn io_error(error: reg::Error) -> io::Error {
    match error {
        reg::Error::Io(e) => e,
        e => io::Error::other(format!("{e:?}")),
    }
}

fn min(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// `TMUX_ASK_IDLE_SECS` and `TMUX_ASK_ENTER_DELAY`, in seconds.
#[derive(Clone, Copy)]
pub struct Timing {
    pub idle: f64,
    pub delay: f64,
}

pub struct Inject {
    root: PathBuf,
    agent: Map,
    kind: String,
    state: String,
    listener: RawFd,
    terminal: Terminal,
    snapshots: Snapshots,
    /// Query replies held back while a paste is in flight.
    replies: Vec<u8>,
    timing: Timing,
    startup: bool,
    waiting_prompt: bool,
    interactive: bool,
    busy_until: f64,
    current: Option<Message>,
    enter_at: Option<f64>,
    submitted: bool,
    check: bool,
    /// The stream owner when this turn's clients were served.
    owner: Option<RawFd>,
    base: Instant,
}

fn text<'a>(record: &'a Map, key: &str) -> &'a str {
    match get(record, key) {
        Some(Value::String(s)) => s,
        _ => "",
    }
}

impl Inject {
    /// The listener stays owned by `registration`, which outlives the relay.
    pub fn new(root: &Path, registration: &Registration, timing: Timing) -> Self {
        let kind = text(&registration.record, "kind").to_owned();
        Self {
            root: root.to_owned(),
            agent: registration.record.clone(),
            state: text(&registration.record, "state").to_owned(),
            startup: matches!(kind.as_str(), "claude" | "codex"),
            kind,
            listener: registration.listener.as_raw_fd(),
            terminal: Terminal::new(80, 24),
            snapshots: Snapshots::default(),
            replies: vec![],
            timing,
            waiting_prompt: false,
            interactive: isatty(0) && isatty(1),
            busy_until: 0.,
            current: None,
            enter_at: None,
            submitted: false,
            check: true,
            owner: None,
            base: Instant::now(),
        }
    }

    fn clock(&self) -> f64 {
        self.base.elapsed().as_secs_f64()
    }

    fn instant(&self, secs: f64) -> Option<Instant> {
        let offset = Duration::try_from_secs_f64(secs.max(0.)).ok()?;
        self.base.checked_add(offset)
    }

    /// `mail(ack, state)`: under the registry lock, refuse a registration
    /// that is no longer this wrapper's, then record a state or read mail.
    fn mail(&mut self, ack: Option<&str>, state: Option<&str>) -> io::Result<Vec<Message>> {
        let registry = self.root.join("registry");
        let _guard = lock::locked(&registry.join(".lock"), true)?;
        let id = text(&self.agent, "agent_id");
        let path = registry.join(format!("{id}.json"));
        let mut live = reg::read_record(&path).map_err(io_error)?;
        let pid = Value::Number(std::process::id().to_string());
        let ours = get(&live, "pid").is_some_and(|p| reg::py_eq(p, &pid))
            && match (get(&live, "address"), get(&self.agent, "address")) {
                (Some(a), Some(b)) => reg::py_eq(a, b),
                _ => false,
            };
        if !ours {
            return Err(io::Error::other("wrapper registration changed"));
        }
        let Some(state) = state else {
            let messages = mailbox::pending(&self.root, &mut live, ack, None, true);
            return messages.map_err(io_error);
        };
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let since = now.map_or(0, |d| d.as_secs()).to_string();
        put(&mut live, "state", Value::String(state.to_owned()));
        put(&mut live, "state_since", Value::String(since));
        let data = reg::dumps(&live);
        atomic::replace(&path, data.as_bytes(), None, None)
            .map_err(|e| io_error(reg::Error::from(e)))?;
        put(&mut self.agent, "state", Value::String(state.to_owned()));
        state.clone_into(&mut self.state);
        Ok(vec![])
    }

    /// The top of the loop while nothing is queued: acknowledge a submitted
    /// paste, then send its Enter once the delay has passed.
    fn turn(&mut self, io: &mut Io, now: f64) -> io::Result<Option<f64>> {
        if let (Some(current), true) = (&self.current, self.submitted) {
            io.outgoing.append(&mut self.replies);
            let id = current.id.clone();
            self.mail(Some(&id), None)?;
            (self.current, self.enter_at) = (None, None);
            self.submitted = false;
            self.check = true;
        }
        if self.current.is_some() {
            let at = *self.enter_at.get_or_insert(now + self.timing.delay);
            if now < at {
                return Ok(Some(at));
            }
            io.outgoing.push(b'\r');
            self.submitted = true;
            return Ok(None);
        }
        Ok(self.check.then(|| now.max(self.busy_until)))
    }

    /// The end of the loop: inject the oldest message once the agent has
    /// been quiet for the idle time and, at startup, shows its prompt.
    fn deliver(&mut self, io: &mut Io) -> io::Result<()> {
        if self.current.is_some()
            || !self.check
            || !io.outgoing.is_empty()
            || self.clock() < self.busy_until
        {
            return Ok(());
        }
        self.check = false;
        if self.waiting_prompt && !self.terminal.ready(&self.kind) {
            return Ok(());
        }
        let mut messages = self.mail(None, None)?;
        if messages.is_empty() {
            return Ok(());
        }
        if self.startup && !self.terminal.ready(&self.kind) {
            self.waiting_prompt = true;
            return Ok(());
        }
        self.startup = false;
        self.waiting_prompt = false;
        let message = messages.remove(0);
        let text = message.text.as_deref().unwrap_or("");
        io.outgoing.extend(self.terminal.frame(text));
        self.current = Some(message);
        Ok(())
    }
}

impl Hooks for Inject {
    fn prepare(
        &mut self,
        io: &mut Io,
        now: Instant,
        reads: &mut Vec<RawFd>,
        writes: &mut Vec<RawFd>,
    ) -> io::Result<(Option<Instant>, bool)> {
        let now = now.saturating_duration_since(self.base).as_secs_f64();
        let mut deadline = None;
        if io.outgoing.is_empty() {
            deadline = self.turn(io, now)?;
        }
        // Leave human bytes queued in the outer tty until Enter has drained.
        let accept = self.current.is_none();
        let accept_keys = accept && io.outgoing.len() < 65536;
        reads.push(self.listener);
        let hint = (self.kind.as_str(), self.waiting_prompt);
        let expiry = self
            .snapshots
            .prepare(reads, writes, &self.terminal, now, hint);
        let streams = &mut self.snapshots.streams;
        let sync = streams.prepare(reads, writes, &self.terminal, now, accept_keys);
        let deadline = min(min(deadline, expiry), sync);
        Ok((deadline.and_then(|d| self.instant(d)), accept))
    }

    fn service(&mut self, io: &mut Io, ready: &[RawFd], writable: &[RawFd]) -> io::Result<Vec<u8>> {
        self.owner = self.snapshots.streams.owner;
        let now = self.clock();
        if self
            .snapshots
            .service(self.listener, ready, writable, now)?
        {
            self.check = true;
        }
        let streams = &mut self.snapshots.streams;
        streams.service(io, ready, writable, &mut self.terminal)
    }

    fn output(&mut self, io: &mut Io, data: &[u8]) -> io::Result<()> {
        let streams = &mut self.snapshots.streams;
        streams.broadcast(data);
        let answered = self.interactive || streams.owner_answers();
        let now = self.clock();
        let replies = self.terminal.observe(data, answered, now);
        match self.current {
            Some(_) => self.replies.extend(replies),
            None => io.outgoing.extend(replies),
        }
        if matches!(self.kind.as_str(), "claude" | "codex") {
            let working = self.terminal.working(&self.kind);
            let state = if working { "working" } else { "idle" };
            if state != self.state {
                self.mail(None, Some(state))?;
            }
        }
        if self.waiting_prompt {
            self.check = true;
        }
        Ok(())
    }

    fn typed(&mut self, _io: &mut Io) {
        self.busy_until = self.clock() + self.timing.idle;
    }

    fn sized(&mut self, cols: u16, rows: u16) {
        self.terminal.resize(cols.into(), rows.into());
    }

    fn owns_size(&self) -> bool {
        self.snapshots.streams.owner.is_some()
    }

    fn after(&mut self, io: &mut Io) -> io::Result<()> {
        if self.owner.is_some() && self.snapshots.streams.owner.is_none() {
            resize(io, self)?;
        }
        self.deliver(io)
    }

    fn finish(&mut self) {
        self.snapshots.streams.drain();
    }
}
