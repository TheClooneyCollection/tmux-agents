//! The board watch's keys over [`WatchInput`]: quit, toggles, views and
//! the selection cursor.
use super::Board;
use std::io;
use ta_tmux::ports::WatchInput;

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;

/// One key, or up to three bytes of an escape sequence.
fn read(input: &mut dyn WatchInput) -> io::Result<[u8; 3]> {
    let mut key = [input.byte()?, 0, 0];
    if key[0] == 27 {
        for part in &mut key[1..] {
            if !input.ready(50)? {
                break;
            }
            *part = input.byte()?;
        }
    }
    Ok(key)
}

/// The view a view key switches to; pressing the current view's key
/// again goes back to the previous one.
fn view(b: &Board, k: u8) -> &'static str {
    let view = match k {
        b'p' => "current-running",
        b'c' => "current",
        b'r' => "running",
        _ => "projects",
    };
    if b.view == view {
        b.previous
    } else {
        view
    }
}

impl Board {
    /// Wait up to DELAY ms for a key and apply it: whether the board must
    /// refresh. `q` quits with `ConnectionAborted`.
    pub(super) fn key(&mut self, input: &mut dyn WatchInput, delay: i32) -> io::Result<bool> {
        if !input.ready(delay)? {
            return Ok(false);
        }
        let key = read(input)?;
        match &key {
            [b'q', ..] => return Err(io::ErrorKind::ConnectionAborted.into()),
            [b'd', ..] => self.done = !self.done,
            [b'a', ..] => self.all = !self.all,
            [k @ (b'p' | b'c' | b'r' | b'A'), ..] => {
                let next = view(self, *k);
                if next.is_empty() {
                    return Ok(false);
                }
                self.previous = self.view;
                self.view = next;
                self.cursor = 0;
            }
            [b'j' | b'k' | b' ' | b'\n' | b'\r', ..] | [27, b'[', b'A' | b'B'] => {
                return Ok(self.select(&input.selection(), key))
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Move the cursor over the last snapshot's selectable missions, or
    /// expand or fold the selected one.
    fn select(&mut self, selection: &str, key: [u8; 3]) -> bool {
        let mut fields = selection.split_whitespace();
        let id = format!("|{}|", fields.next().unwrap_or_default());
        let n = fields
            .next()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0);
        if n == 0 {
            return false;
        }
        if self.cursor >= n {
            self.cursor = 0
        }
        match key {
            [b'j', ..] | [27, b'[', b'B'] => self.cursor = (self.cursor + 1) % n,
            [b'k', ..] | [27, b'[', b'A'] => self.cursor = (self.cursor + n - 1) % n,
            _ if self.expanded.contains(&id) => self.expanded = self.expanded.replace(&id, ""),
            _ => self.expanded.push_str(&id),
        }
        true
    }
}
