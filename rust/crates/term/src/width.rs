//! Cell storage and display widths.
use crate::emulator::Terminal;
use std::collections::VecDeque;
use unicode_width::UnicodeWidthChar;

pub fn width(c: char) -> usize {
    c.width().unwrap_or(1)
}

pub type Cell = (String, bool);
fn space() -> Cell {
    (" ".into(), false)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub cells: Vec<Cell>,
    pub wrapped: bool,
}

impl Row {
    pub(crate) fn blank(cols: usize) -> Self {
        Self {
            cells: vec![space(); cols],
            wrapped: false,
        }
    }
    pub fn text(&self) -> String {
        self.cells.iter().map(|c| c.0.as_str()).collect()
    }
    pub(crate) fn pad(&self, x: usize) -> bool {
        self.cells.get(x).is_some_and(|c| c.0.is_empty())
    }
    fn clear(&mut self, x: usize) {
        if x > 0 && self.pad(x) {
            self.cells[x - 1] = space()
        }
        if self.pad(x + 1) {
            self.cells[x + 1] = space()
        }
        self.cells[x] = space()
    }
    pub(crate) fn erase(&mut self, start: usize, end: usize) {
        self.clear(start);
        self.clear(end - 1);
        self.cells[start..end].fill(space());
        if end == self.cells.len() {
            self.wrapped = false
        }
    }
    pub(crate) fn edit(&mut self, x: usize, n: usize, insert: bool) {
        let cols = self.cells.len();
        let n = n.min(cols - x);
        let start = if insert { cols - n } else { x };
        self.erase(start, start + n);
        self.cells.drain(start..start + n);
        if insert && self.pad(x) {
            self.clear(x)
        }
        let pos = if insert { x } else { cols - n };
        self.cells.splice(pos..pos, vec![space(); n]);
    }
    fn combine(&mut self, x: usize, c: char) {
        let mut prev = self.cells[..x].iter_mut().rev();
        if let Some((text, _)) = prev.find(|cell| !cell.0.is_empty()) {
            if text.chars().count() < 32 {
                text.push(c)
            }
        }
    }
}

fn reshape(
    grid: &mut Vec<Row>,
    y: &mut usize,
    cols: usize,
    rows: usize,
    history: Option<&mut VecDeque<Row>>,
) {
    let shift = (*y + 1).saturating_sub(rows);
    *y -= shift;
    let removed = grid.drain(..shift);
    if let Some(h) = history {
        h.extend(removed);
        h.drain(..h.len().saturating_sub(500));
    } else {
        drop(removed)
    }
    grid.resize_with(rows, || Row::blank(cols));
    for line in grid {
        if line.pad(cols) {
            line.clear(cols)
        }
        line.cells.resize_with(cols, space);
    }
}

impl Terminal {
    pub fn resize(&mut self, cols: usize, rows: usize) {
        if cols == 0 || rows == 0 || (cols, rows) == (self.cols, self.grid.len()) {
            return;
        }
        self.cols = cols;
        reshape(
            &mut self.grid,
            &mut self.y,
            cols,
            rows,
            self.main.is_none().then_some(&mut self.history),
        );
        if let Some((grid, cursor)) = &mut self.main {
            reshape(grid, &mut cursor.1, cols, rows, Some(&mut self.history));
        }
        self.top = 0;
        self.bottom = rows - 1;
        self.goto(self.x, self.y)
    }
    pub(crate) fn scroll(&mut self, start: usize, n: usize, down: bool, history: bool) {
        for _ in 0..n.min(self.bottom - start + 1) {
            let old = self.grid.remove(if down { self.bottom } else { start });
            if !down && history && start == 0 && self.main.is_none() {
                if self.history.len() == 500 {
                    self.history.pop_front();
                }
                self.history.push_back(old);
            }
            self.grid.insert(
                if down { start } else { self.bottom },
                Row::blank(self.cols),
            );
        }
    }
    pub(crate) fn index(&mut self, reverse: bool) {
        if self.y == if reverse { self.top } else { self.bottom } {
            self.scroll(self.top, 1, reverse, true)
        } else if reverse {
            self.y = self.y.saturating_sub(1)
        } else {
            self.y = (self.y + 1).min(self.grid.len() - 1)
        }
    }
    pub(crate) fn put(&mut self, c: char) {
        let size = width(c);
        if size == 0 {
            return self.grid[self.y].combine(self.x, c);
        }
        if size > self.cols {
            return;
        }
        if self.x + size > self.cols {
            if !self.wrap {
                return;
            }
            self.grid[self.y].wrapped = true;
            self.x = 0;
            self.index(false);
        }
        let row = &mut self.grid[self.y];
        row.clear(self.x);
        if size == 2 {
            row.clear(self.x + 1);
            row.cells[self.x + 1] = (String::new(), false)
        }
        row.cells[self.x] = (c.to_string(), self.dim);
        self.x += size;
        if !self.wrap {
            self.x = self.x.min(self.cols - 1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn current_widths_place_combining_marks_and_wrap_wide_cells() {
        let mut term = Terminal::new(4, 2);
        let text = "🖥e\u{1e4ec}☰a";
        for byte in text.as_bytes() {
            term.observe(&[*byte], false, 0.);
        }
        assert_eq!(term.grid[0].cells[1].0, "e\u{1e4ec}");
        assert_eq!(term.grid[0].cells[2].0, "☰");
        assert!(term.grid[0].pad(3));
        assert!(term.grid[0].wrapped);
        assert_eq!(term.grid[1].cells[0].0, "a");
        assert_eq!((term.x, term.y), (1, 1));
    }
}
