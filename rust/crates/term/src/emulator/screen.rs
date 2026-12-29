use super::{State, Terminal};
use crate::width::width;
use std::fmt::Write;

fn blank(c: char) -> bool {
    matches!(c, ' ' | '\u{a0}')
}
fn faint(on: bool) -> &'static str {
    if on {
        "\x1b[2m"
    } else {
        "\x1b[22m"
    }
}

impl Terminal {
    pub(super) fn cursor(&self) -> super::Cursor {
        (self.x, self.y, self.dim, self.origin)
    }
    pub(super) fn restore(&mut self, (x, y, dim, origin): super::Cursor) {
        self.dim = dim;
        self.origin = origin;
        self.goto(x, y)
    }

    pub fn screen(&self, history: bool, join: bool) -> String {
        let mut out = String::new();
        let count = if history && self.main.is_none() {
            self.history.len()
        } else {
            0
        };
        for row in self.history.iter().take(count).chain(&self.grid) {
            let text = row.text();
            if join && row.wrapped {
                out.push_str(&text)
            } else {
                out.push_str(text.trim_end_matches(' '));
                out.push('\n')
            }
        }
        out.truncate(out.trim_end_matches('\n').len());
        out
    }

    pub fn prompt(&self, glyph: &str, expected: &str) -> bool {
        let row = &self.grid[self.y];
        let text = row.text();
        let Some(rest) = text.trim_start_matches(blank).strip_prefix(glyph) else {
            return false;
        };
        if !rest.starts_with(blank) {
            return false;
        }
        let start = text.chars().count() - rest.chars().count() + 1;
        let end = start + expected.chars().map(width).sum::<usize>();
        if self.x != end {
            return false;
        }
        let typed = &row.cells[start..end];
        typed.iter().all(|c| !c.1)
            && typed.iter().map(|c| c.0.as_str()).collect::<String>() == expected
            && row.cells[end..]
                .iter()
                .all(|(c, dim)| *dim || matches!(c.as_str(), "" | " " | "\u{a0}"))
    }

    pub fn trust_dialog(&self, kind: &str) -> bool {
        match kind {
            "claude" => {
                let s = self.screen(false, false);
                s.contains("Accessing workspace:") && s.contains("Yes, I trust this folder")
            }
            "codex" if !self.prompt("›", "") => {
                let s = self.screen(false, true);
                [
                    "Folder access",
                    "Trust this folder?",
                    "1. Trust and continue",
                    "2. Back to Agent Command Center",
                ]
                .iter()
                .all(|part| s.contains(part))
            }
            _ => false,
        }
    }
    pub fn ready(&self, kind: &str) -> bool {
        let glyph = match kind {
            "claude" => "❯",
            "codex" => "›",
            _ => return true,
        };
        !self.trust_dialog(kind) && self.prompt(glyph, "")
    }
    pub fn working(&self, kind: &str) -> bool {
        let text = self
            .screen(false, true)
            .replace(['İ', 'ı'], "i")
            .replace('ſ', "s")
            .to_ascii_lowercase();
        match kind {
            "claude" => text.lines().any(claude_working),
            "codex" => text.match_indices(['•', '●']).any(|(i, bullet)| {
                let before = text[..i].rsplit('\n').next().unwrap();
                let after = &text[i + bullet.len()..];
                before.trim().is_empty()
                    && after.starts_with(char::is_whitespace)
                    && after
                        .trim_start()
                        .lines()
                        .next()
                        .is_some_and(|s| s.contains("esc to interrupt"))
            }),
            _ => false,
        }
    }
    pub fn frame(&self, text: &str) -> Vec<u8> {
        let mut body: Vec<_> = text
            .bytes()
            .filter(|b| matches!(b, 9 | 10 | 32..))
            .collect();
        if self.paste {
            body = [b"\x1b[200~".as_slice(), &body, b"\x1b[201~"].concat()
        }
        body
    }

    fn paint_rows(&self, out: &mut String) {
        let mut dim = false;
        for (y, row) in self.grid.iter().enumerate() {
            write!(out, "\x1b[{};1H", y + 1).unwrap();
            let end = row
                .cells
                .iter()
                .rposition(|(c, d)| *d || c != " ")
                .map_or(0, |i| i + 1);
            for (c, d) in &row.cells[..end] {
                if c.is_empty() {
                    continue;
                }
                if *d != dim {
                    dim = *d;
                    out.push_str(faint(dim))
                }
                out.push_str(c);
            }
        }
    }
    pub fn repaint(&self) -> Vec<u8> {
        let mut out = String::from("\x1b[0m\x1b[?6l\x1b[r\x1b[?7h\x1b[2J");
        out.push_str(if self.visible {
            "\x1b[?25h"
        } else {
            "\x1b[?25l"
        });
        self.paint_rows(&mut out);
        write!(out, "\x1b[{};{}r", self.top + 1, self.bottom + 1).unwrap();
        if self.origin {
            out.push_str("\x1b[?6h")
        }
        if !self.wrap {
            out.push_str("\x1b[?7l")
        }
        out.push_str(if self.paste {
            "\x1b[?2004h"
        } else {
            "\x1b[?2004l"
        });
        let y = self.y + 1 - if self.origin { self.top } else { 0 };
        let mut x = self.x.min(self.cols - 1);
        let row = &self.grid[self.y];
        if self.x == self.cols && x > 0 && row.pad(x) {
            x -= 1
        }
        write!(out, "\x1b[{y};{}H", x + 1).unwrap();
        if self.x == self.cols {
            let (c, d) = &row.cells[x];
            out.push_str(faint(*d));
            out.push_str(c)
        }
        out.push_str(faint(self.dim));
        // Resume partial sequences without replaying a control string's payload.
        match self.state {
            State::Esc => out.push('\x1b'),
            State::Csi => {
                out.push_str("\x1b[");
                out.push_str(&self.buf)
            }
            State::Intermediate => out.push_str("\x1b("),
            State::Payload => out.push_str("\x1b]0;"),
            State::End => out.push_str("\x1b]0;\x1b"),
            State::Ground => (),
        }
        let mut bytes = out.into_bytes();
        bytes.extend_from_slice(&self.pending);
        bytes
    }
}

// Python re uses Unicode decimal digits for the elapsed time.
fn decimal(c: char) -> bool {
    const ZERO: &[u32] = &[
        48, 1632, 1776, 1984, 2406, 2534, 2662, 2790, 2918, 3046, 3174, 3302, 3430, 3558, 3664,
        3792, 3872, 4160, 4240, 6112, 6160, 6470, 6608, 6784, 6800, 6992, 7088, 7232, 7248, 42528,
        43216, 43264, 43472, 43504, 43600, 44016, 65296, 66720, 68912, 69734, 69872, 69942, 70096,
        70384, 70736, 70864, 71248, 71360, 71472, 71904, 72016, 72784, 73040, 73120, 92768, 93008,
        120782, 120792, 120802, 120812, 120822, 123200, 123632, 125264, 130032,
    ];
    let code = c as u32;
    let i = ZERO.partition_point(|z| *z <= code);
    i > 0 && code - ZERO[i - 1] < 10
}

fn claude_working(line: &str) -> bool {
    let ws = [' ', '\t'];
    let Some(rest) = line
        .trim_start_matches(ws)
        .strip_prefix(['·', '✢', '✳', '✶', '✻', '✽', '*'])
    else {
        return false;
    };
    if !rest.starts_with(ws) || !rest.trim_end_matches(ws).ends_with(')') {
        return false;
    }
    let rest = &rest[1..];
    rest.match_indices('(').any(|(i, _)| {
        let title = &rest[..i];
        let label = title.trim_end_matches(ws);
        if title == label
            || !["…", "..."]
                .iter()
                .any(|s| label.len() > s.len() && label.ends_with(s))
        {
            return false;
        }
        let info = &rest[i + 1..];
        let unit = info.trim_start_matches(decimal);
        let suffix = info.strip_prefix("esc to interrupt").or_else(|| {
            if unit.len() < info.len() {
                unit.strip_prefix(['h', 'm', 's'])
            } else {
                None
            }
        });
        suffix.is_some_and(|s| !s.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn live_state() {
        let mut t = Terminal::new(80, 4);
        t.observe(
            "✻ Working… (2s)\r\n● running (Esc to interrupt)".as_bytes(),
            false,
            1.,
        );
        assert!(t.working("claude"));
        assert!(t.working("codex"));
        t.observe(b"\x1b[?2004h", false, 1.);
        assert_eq!(t.frame("a\rb\n\x1bc"), b"\x1b[200~ab\nc\x1b[201~");
    }
    #[test]
    fn resume_paint() {
        let mut t = Terminal::new(4, 2);
        t.observe("ab\x1b[2m中".as_bytes(), false, 1.);
        for chunk in [b"".as_slice(), b"\x1b[2", b"2m\xe4", b"\xb8\xad"] {
            t.observe(chunk, false, 1.);
            let mut copy = Terminal::new(4, 2);
            copy.observe(&t.repaint(), false, 1.);
            // Repaint transmits visible cells, not scrollback wrap metadata.
            for (actual, expected) in copy.grid.iter().zip(&t.grid) {
                assert_eq!(actual.cells, expected.cells);
            }
            assert_eq!(copy.pending, t.pending);
            assert_eq!((copy.x, copy.y), (t.x, t.y));
        }
    }
    #[test]
    fn query_answers() {
        let mut t = Terminal::new(4, 2);
        let data = b"abc\x1b[6n\x1b]10;?\x07\x1b[?u\x1b[c";
        assert_eq!(
            t.observe(data, false, 1.),
            b"\x1b[1;4R\x1b]10;rgb:ffff/ffff/ffff\x07\x1b[?0u\x1b[?1;2c"
        );
        assert!(t.observe(data, true, 1.).is_empty());
    }
}
