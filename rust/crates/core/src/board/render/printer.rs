//! Board output lines: `board_segment`, `board_flush`, `board_wrap`.

use super::bytes::{cat, spaces};
use super::Options;
use crate::list::width::{cells, fit, head};

pub(super) const ELLIPSIS: &[u8] = "…".as_bytes();
pub(super) const SPIN: &str = "spin";

/// One board's output lines: `board_segment`, `board_flush`, `board_wrap`.
pub(super) struct Printer<'o> {
    pub(super) width: i64,
    pub(super) opts: &'o Options,
    pub(super) parts: Vec<(Vec<u8>, &'static str)>,
    pub(super) out: Vec<u8>,
}

impl<'o> Printer<'o> {
    /// A width under 2 means 80. Cell counts are whole, so a fractional
    /// width compares as its floor does.
    pub(super) fn new(width: f64, opts: &'o Options) -> Self {
        let width = if width < 2.0 { 80.0 } else { width };
        Printer {
            width: width.floor() as i64,
            opts,
            parts: Vec::new(),
            out: Vec::new(),
        }
    }

    /// Controls become spaces before fitting.
    pub(super) fn segment(&mut self, s: &[u8], style: &'static str) {
        let s = s
            .iter()
            .map(|&b| if b < 32 || b == 127 { b' ' } else { b })
            .collect();
        self.parts.push((s, style));
    }

    /// Fit the plain text once, then decorate the bytes that survive.
    pub(super) fn flush(&mut self) {
        let text: Vec<u8> = self.parts.iter().flat_map(|(s, _)| s.clone()).collect();
        let fitted = fit(&text, self.width);
        let clipped = fitted != text;
        let mut remaining = fitted.len() - if clipped { ELLIPSIS.len() } else { 0 };
        for (part, mut style) in std::mem::take(&mut self.parts) {
            if remaining == 0 {
                break;
            }
            let mut part = part[..part.len().min(remaining)].to_vec();
            remaining -= part.len();
            if self.opts.color {
                if style == SPIN && self.opts.spin {
                    part = vec![1];
                }
                if style == SPIN {
                    style = "38;5;117";
                }
                if !style.is_empty() {
                    part = cat(&[b"\x1b[", style.as_bytes(), b"m", &part, b"\x1b[0m"]);
                }
            }
            self.out.extend_from_slice(&part);
        }
        if clipped {
            self.out.extend_from_slice(ELLIPSIS);
        }
        self.out.push(b'\n');
    }

    pub(super) fn line(&mut self, s: &[u8], style: &'static str) {
        self.segment(s, style);
        self.flush();
    }

    /// Whole sequences per line, continuation lines indented under the
    /// prefix. On very narrow panes the prefix goes above the text.
    pub(super) fn wrap(&mut self, prefix: &[u8], text: &[u8], style: &'static str) {
        let mut prefix = prefix.to_vec();
        let mut indent = cells(&prefix);
        if indent > self.width - 2 {
            self.wrap(b"", &prefix, style);
            prefix.clear();
            indent = 0;
        }
        let mut text = text;
        loop {
            let room = self.width - cells(&prefix);
            let part = head(text, room);
            self.line(&cat(&[&prefix, &part]), style);
            text = &text[part.len().min(text.len())..];
            prefix = spaces(indent);
            if text.is_empty() {
                break;
            }
        }
    }
}
