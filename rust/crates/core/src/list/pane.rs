//! One live pane of the list snapshot, named from its projected columns.

type Bytes<'a> = &'a [u8];

/// A projected list row (`PROJECTION` in the picker) as typed fields.
/// `-` and empty tmux values are `None`; times are whole seconds.
#[derive(Clone, Copy, Default)]
pub struct Pane<'a> {
    pub key: Bytes<'a>,
    pub name: Option<Bytes<'a>>,
    pub dead: bool,
    pub perm: Option<Bytes<'a>>,
    pub state: Bytes<'a>,
    pub parent: Bytes<'a>,
    pub session: Bytes<'a>,
    pub activity: Bytes<'a>,
    pub path: Bytes<'a>,
    pub location: Bytes<'a>,
    pub attention: Bytes<'a>,
    pub message: Option<Bytes<'a>>,
    pub window: Bytes<'a>,
    pub aid: Option<Bytes<'a>>,
    pub state_since: Bytes<'a>,
    pub worked: Bytes<'a>,
    pub turn_start: Bytes<'a>,
    pub member: bool,
    pub tracked: bool,
    pub shell: bool,
    pub origin: Bytes<'a>,
    pub command: Option<Bytes<'a>>,
    pub command_text: Bytes<'a>,
    pub command_status: Bytes<'a>,
    pub startup_wait: bool,
}

fn set(s: &str) -> Option<Bytes<'_>> {
    (!matches!(s, "" | "-")).then_some(s.as_bytes())
}

/// A tmux flag column: `1` and nothing else.
fn flag(s: &str) -> bool {
    s.trim() == "1"
}

/// Whole seconds in a time column, when it holds only digits.
pub fn secs(s: &[u8]) -> Option<i64> {
    let digits = !s.is_empty() && s.iter().all(u8::is_ascii_digit);
    digits.then(|| std::str::from_utf8(s).ok()?.parse().ok())?
}

impl<'a> Pane<'a> {
    /// The columns of one projected row; missing trailing columns are
    /// empty. `None` when the row has no pane id.
    pub fn parse(row: &'a [String]) -> Option<Self> {
        let text = |i: usize| row.get(i).map_or("", String::as_str);
        let col = |i: usize| text(i).as_bytes();
        row.get(1)?;
        Some(Self {
            key: col(1),
            name: set(text(2)),
            dead: flag(text(3)),
            perm: set(text(4)),
            state: col(5),
            parent: col(6),
            session: col(7),
            activity: col(8),
            path: col(9),
            location: col(10),
            attention: col(11),
            message: set(text(12)),
            window: col(13),
            aid: set(text(14)),
            state_since: col(15),
            worked: col(16),
            turn_start: col(19),
            member: flag(text(21)),
            tracked: flag(text(22)),
            shell: flag(text(23)),
            origin: col(24),
            command: set(text(25)),
            command_text: col(26),
            command_status: col(27),
            startup_wait: flag(text(28)),
        })
    }

    /// The label the list shows: the agent name, else the pane id.
    pub fn label(&self) -> Bytes<'a> {
        self.name.unwrap_or(self.key)
    }
}
