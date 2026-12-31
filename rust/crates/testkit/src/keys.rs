//! A fake [`WatchInput`]: queued key bytes and a selection line.
use std::{collections::VecDeque, io};
use ta_tmux::ports::WatchInput;

#[derive(Default)]
pub struct KeysWorld {
    pub bytes: VecDeque<u8>,
    pub selection: String,
    /// A pending quit signal: every wait fails.
    pub signal: bool,
    /// Every wait's timeout, in order.
    pub waits: Vec<i32>,
}

impl KeysWorld {
    pub fn typed(keys: &[u8]) -> Self {
        Self {
            bytes: keys.iter().copied().collect(),
            ..Self::default()
        }
    }
}

impl WatchInput for KeysWorld {
    fn ready(&mut self, timeout: i32) -> io::Result<bool> {
        self.waits.push(timeout);
        if self.signal {
            return Err(io::ErrorKind::Interrupted.into());
        }
        Ok(!self.bytes.is_empty())
    }
    fn byte(&mut self) -> io::Result<u8> {
        self.bytes
            .pop_front()
            .ok_or_else(|| io::ErrorKind::UnexpectedEof.into())
    }
    fn selection(&self) -> String {
        self.selection.clone()
    }
}
