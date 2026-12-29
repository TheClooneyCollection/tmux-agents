mod screen;
use crate::width::Row;
use std::collections::VecDeque;

type Cursor = (usize, usize, bool, bool);
#[derive(Clone, Copy)]
enum State {
    Ground,
    Esc,
    Csi,
    Intermediate,
    Payload,
    End,
}
use State::*;

pub struct Terminal {
    pub grid: Vec<Row>,
    pub history: VecDeque<Row>,
    pub(crate) main: Option<(Vec<Row>, Cursor)>,
    pub x: usize,
    pub y: usize,
    pub(crate) cols: usize,
    pub(crate) top: usize,
    pub(crate) bottom: usize,
    pub(crate) dim: bool,
    pub(crate) wrap: bool,
    origin: bool,
    paste: bool,
    visible: bool,
    pub sync_until: f64,
    saved: Cursor,
    state: State,
    buf: String,
    pending: Vec<u8>,
}

fn number(s: &str) -> usize {
    if s.is_empty() {
        0
    } else {
        s.parse().unwrap_or(usize::MAX / 2).min(usize::MAX / 2)
    }
}

impl Terminal {
    pub fn new(cols: usize, rows: usize) -> Self {
        assert!(cols > 0 && rows > 0);
        Self {
            grid: vec![Row::blank(cols); rows],
            history: VecDeque::new(),
            main: None,
            x: 0,
            y: 0,
            cols,
            top: 0,
            bottom: rows - 1,
            dim: false,
            wrap: true,
            origin: false,
            paste: false,
            visible: true,
            sync_until: 0.,
            saved: (0, 0, false, false),
            state: Ground,
            buf: String::new(),
            pending: vec![],
        }
    }
    pub(crate) fn goto(&mut self, x: usize, y: usize) {
        self.x = x.min(self.cols - 1);
        self.y = if self.origin {
            y.clamp(self.top, self.bottom)
        } else {
            y.min(self.grid.len() - 1)
        }
    }
    fn mode(&mut self, code: usize, on: bool, now: f64) {
        match code {
            6 => {
                self.origin = on;
                self.goto(0, 0)
            }
            7 => self.wrap = on,
            25 => self.visible = on,
            2004 => self.paste = on,
            2026 if !on => self.sync_until = 0.,
            2026 if now >= self.sync_until => self.sync_until = now + 1.,
            1048 if on => self.saved = self.cursor(),
            1048 => self.restore(self.saved),
            47 | 1047 | 1049 if on && self.main.is_none() => {
                let blank = vec![Row::blank(self.cols); self.grid.len()];
                self.main = Some((std::mem::replace(&mut self.grid, blank), self.cursor()));
            }
            47 | 1047 | 1049 if !on => {
                if let Some((grid, cursor)) = self.main.take() {
                    self.grid = grid;
                    if code == 1049 {
                        self.restore(cursor)
                    }
                }
            }
            _ => (),
        }
    }
    fn sgr(&mut self, raw: &str) {
        let mut parts = raw.split(';');
        while let Some(part) = parts.next() {
            match number(part.split(':').next().unwrap()) {
                38 | 48 | 58 if !part.contains(':') => {
                    let skip = match parts.next() {
                        Some("2") => 3,
                        Some("5") => 1,
                        _ => return,
                    };
                    parts.nth(skip - 1);
                }
                0 | 22 => self.dim = false,
                2 => self.dim = true,
                _ => (),
            }
        }
    }
    fn csi(&mut self, op: char, now: f64, out: &mut String) {
        let raw = std::mem::take(&mut self.buf);
        let numeric = |b: u8| b.is_ascii_digit() || b == b';';
        match (raw.as_str(), op) {
            ("6", 'n') => out.push_str(&format!(
                "\x1b[{};{}R",
                self.y + 1,
                self.cols.min(self.x + 1)
            )),
            ("" | "0", 'c') => out.push_str("\x1b[?1;2c"),
            ("?", 'u') => out.push_str("\x1b[?0u"),
            (s, 'm') if s.bytes().all(|b| numeric(b) || b == b':') => self.sgr(s),
            (s, 'h' | 'l') if s.starts_with('?') && s[1..].bytes().all(numeric) => {
                for code in s[1..].split(';') {
                    self.mode(number(code), op == 'h', now)
                }
            }
            (s, _) if s.bytes().all(numeric) => {
                let mut args = s.split(';').map(number);
                self.command(op, args.next().unwrap(), args.next().unwrap_or(0))
            }
            _ => (),
        }
    }
    fn command(&mut self, op: char, k: usize, b: usize) {
        let n = k.max(1);
        let base = if self.origin { self.top } else { 0 };
        let (x, y) = (self.x.min(self.cols - 1), self.y);
        let rows = self.grid.len();
        match op {
            'H' | 'f' => self.goto(b.saturating_sub(1), base + n - 1),
            'G' | '`' => self.goto(n - 1, y),
            'd' => self.goto(x, base + n - 1),
            'A' | 'B' | 'E' | 'F' | 'e' => {
                let dest = if matches!(op, 'A' | 'F') {
                    y.saturating_sub(n)
                        .max(if y >= self.top { self.top } else { 0 })
                } else {
                    (y + n).min(if y <= self.bottom {
                        self.bottom
                    } else {
                        rows - 1
                    })
                };
                self.goto(if matches!(op, 'E' | 'F') { 0 } else { x }, dest)
            }
            'C' | 'a' => self.goto(self.x + n, y),
            'D' => self.goto(self.x.saturating_sub(n), y),
            'r' => {
                let end = if b == 0 { rows } else { b };
                if n < end && end <= rows {
                    self.top = n - 1;
                    self.bottom = end - 1;
                    self.goto(0, 0)
                }
            }
            'S' | 'T' => self.scroll(self.top, n, op == 'T', true),
            'L' | 'M' if (self.top..=self.bottom).contains(&y) => {
                self.scroll(y, n, op == 'L', false)
            }
            'J' | 'K' if k <= 2 => self.erase(op, k, x, y, rows),
            'J' if k == 3 => self.history.clear(),
            'X' => self.grid[y].erase(x, (x + n).min(self.cols)),
            '@' | 'P' => self.grid[y].edit(x, n, op == '@'),
            's' => self.saved = self.cursor(),
            'u' => self.restore(self.saved),
            _ => (),
        }
    }
    fn erase(&mut self, op: char, k: usize, x: usize, y: usize, rows: usize) {
        self.grid[y].erase(
            if k == 0 { x } else { 0 },
            if k == 1 { x + 1 } else { self.cols },
        );
        if op == 'J' {
            let start = if k == 0 { y + 1 } else { 0 };
            let end = if k == 1 { y } else { rows };
            self.grid[start..end].fill(Row::blank(self.cols));
        }
    }
    fn payload(&mut self, c: char, out: &mut String) {
        if (matches!(self.state, End) && c == '\\') || (self.buf.starts_with(']') && c == '\x07') {
            self.state = Ground;
            let rgb = match self.buf.as_str() {
                "]10;?" => "ffff/ffff/ffff",
                "]11;?" => "0000/0000/0000",
                _ => return,
            };
            let end = if c == '\x07' { "\x07" } else { "\x1b\\" };
            out.push_str(&format!("\x1b{}rgb:{rgb}{end}", &self.buf[..4]));
        } else if c == '\x1b' {
            self.state = End
        } else {
            self.state = Payload;
            if self.buf.chars().count() < 8 {
                self.buf.push(c)
            }
        }
    }
    fn step(&mut self, c: char, now: f64, out: &mut String) {
        match (self.state, c) {
            (_, '\x18' | '\x1a') => self.state = Ground,
            (Payload | End, _) => self.payload(c, out),
            (_, '\x1b') => self.state = Esc,
            (_, '\n'..='\x0c') => self.index(false),
            (_, '\r') => self.x = 0,
            (_, '\x08') => self.x = self.x.saturating_sub(1),
            (_, '\t') => self.x = ((self.x / 8 + 1) * 8).min(self.cols - 1),
            (_, '\0'..='\x1f' | '\x7f') => (),
            (Esc, _) => {
                self.state = Ground;
                match c {
                    '[' => {
                        self.state = Csi;
                        self.buf.clear()
                    }
                    ']' | 'P' | '_' | 'X' | '^' => {
                        self.state = Payload;
                        self.buf = c.to_string()
                    }
                    'D' | 'E' | 'M' => {
                        if c == 'E' {
                            self.x = 0
                        }
                        self.index(c == 'M')
                    }
                    '7' => self.saved = self.cursor(),
                    '8' => self.restore(self.saved),
                    _ if c < '0' => self.state = Intermediate,
                    _ => (),
                }
            }
            (Intermediate, _) if c >= '0' => self.state = Ground,
            (Csi, '@'..='~') => {
                self.state = Ground;
                self.csi(c, now, out)
            }
            (Csi, _) if self.buf.chars().count() < 256 => self.buf.push(c),
            (Csi, _) => self.buf = "!".into(),
            (Ground, _) if !c.is_control() => self.put(c),
            _ => (),
        }
    }
    /// Pass monotonic seconds for DEC synchronized output deadlines.
    pub fn observe(&mut self, data: &[u8], interactive: bool, now: f64) -> Vec<u8> {
        let mut bytes = std::mem::take(&mut self.pending);
        bytes.extend_from_slice(data);
        let mut out = String::new();
        let mut rest = bytes.as_slice();
        while !rest.is_empty() {
            let (prefix, error) = match std::str::from_utf8(rest) {
                Ok(text) => (text, None),
                Err(e) => (
                    std::str::from_utf8(&rest[..e.valid_up_to()]).unwrap(),
                    Some(e),
                ),
            };
            for c in prefix.chars() {
                self.step(c, now, &mut out)
            }
            let Some(e) = error else { break };
            rest = &rest[prefix.len()..];
            let Some(n) = e.error_len() else {
                self.pending.extend_from_slice(rest);
                break;
            };
            self.step('\u{fffd}', now, &mut out);
            rest = &rest[n..];
        }
        if interactive {
            vec![]
        } else {
            out.into_bytes()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Mirror the private tmux oracle streams in tests/agents_terminal.py.
    const CASES: &[&str] = &[
        "❯ \x1b[2mghost\x1b[22m\r\x1b[2C",
        " › \x1b[38;2;2;0;2mtyped",
        "Accessing workspace:\r\nYes, I trust this folder\r\n❯ ",
        "01\r\n02\r\n03\r\n04\r\n05\r\n06\r\n07",
        "a\x1b[2;5r\x1b[?6h\x1b[4;1Hb\x1bD\x1b[H\x1bMc\x1b[?6l",
        "first\r\nsecond\r\nthird\x1b[2;1H\x1b[Lx\x1b[M\x1b[S\x1b[T",
        "ab\x1b[s\x1b[3;4Hxy\x1b[uz",
        "ab\x1b[?47hxx\x1b[?47lz",
        "ab\x1b[?1047hxx\x1b[?1047lz",
        "12345678901234567890\x08X",
        "12345678901234567890\x1b[DX",
        "normal\x1b[?1049hALT\x1b[1;1H!\x1b[?1049l.",
        "normal\x1b[?1049hALT",
        "abc\x1b7\x1b[4;7HZ\x1b8d\x1b[Ew\x1b[F\tq\x08r",
        "abcdefghijklmnopqrstu\x1b[1G!\x1b[2d\x1b[2Gz",
        "1234567890123456789中é",
        "123456789012345678中",
        "a中b\x1b[2GX",
        "a中b\x1b[3GX",
        "abcde\x1b[2G\x1b[2@X\x1b[P\x1b[X",
        "abc\x1bEdef\x1b[2G\x1b[K\x1b[1Jx",
        "a\x1b]2;ignored\x07b\x1bPignored\x1b\\c\x1b[?25l",
        "\x1b[?7l1234567890123456789012",
        "\x1b[2mA\x1b[38:2::10:20:30mB\x1b[0mC",
    ];
    #[test]
    fn every_byte_boundary() {
        for case in CASES {
            let bytes = case.as_bytes();
            let mut expected = Terminal::new(20, 6);
            expected.observe(bytes, false, 0.);
            for split in 0..=bytes.len() {
                let mut t = Terminal::new(20, 6);
                t.observe(&bytes[..split], false, 0.);
                t.observe(&bytes[split..], false, 0.);
                assert_eq!(t.grid, expected.grid, "{case:?} at {split}");
                assert_eq!((t.x, t.y), (expected.x, expected.y));
            }
        }
    }
}
