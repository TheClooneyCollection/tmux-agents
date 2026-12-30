"""A small Rust lexer for ci/rust_sizes.py: splits each line into code,
string literal and comment parts.

It knows line and nested block comments, string, byte and C string
literals with escapes, raw strings (r#"..."#, br, cr), char and byte
literals, and tells char literals from lifetimes. It does not parse Rust
beyond that.
"""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import List

RAW_PREFIXES = ("r", "br", "cr")
STR_PREFIXES = ("b", "c")


@dataclass
class Line:
    """One source line: `code` keeps the code with each literal shown as ""
    and comments dropped; `literal` is set when the line holds literal text."""

    code: str = ""
    literal: bool = False


@dataclass
class _Scan:
    text: str
    i: int = 0
    lines: List[Line] = field(default_factory=lambda: [Line()])

    def peek(self, k: int = 0) -> str:
        j = self.i + k
        return self.text[j] if j < len(self.text) else ""

    def emit(self, s: str) -> None:
        self.lines[-1].code += s

    def skip(self, n: int, literal: bool) -> None:
        """Consumes n characters that are not code, starting lines on newlines."""
        for ch in self.text[self.i:self.i + n]:
            if ch == "\n":
                self.lines.append(Line(literal=literal))
            elif literal:
                self.lines[-1].literal = True
        self.i += n


def scan(text: str) -> List[Line]:
    """Returns one Line per line of text."""
    s = _Scan(text)
    while s.i < len(text):
        ch = s.peek()
        if ch == "/" and s.peek(1) == "/":
            end = text.find("\n", s.i)
            s.skip((len(text) if end < 0 else end) - s.i, False)
        elif ch == "/" and s.peek(1) == "*":
            s.skip(_block_comment_end(text, s.i) - s.i, False)
        elif ch == '"':
            _string(s, 0, False)
        elif ch == "'":
            _quote(s)
        elif ch.isalpha() or ch == "_":
            _word(s)
        elif ch == "\n":
            s.lines.append(Line())
            s.i += 1
        else:
            s.emit(ch)
            s.i += 1
    if text.endswith("\n"):
        s.lines.pop()
    return s.lines


def _block_comment_end(text: str, start: int) -> int:
    depth, j = 0, start
    while j < len(text):
        if text.startswith("/*", j):
            depth, j = depth + 1, j + 2
        elif text.startswith("*/", j):
            depth, j = depth - 1, j + 2
            if depth == 0:
                return j
        else:
            j += 1
    return len(text)


def _string(s: _Scan, hashes: int, raw: bool) -> None:
    """Consumes a string literal whose opening quote is at s.i; raw strings
    have no escapes."""
    s.emit('"')
    s.i += 1
    close = '"' + "#" * hashes
    j = s.i
    while j < len(s.text) and not s.text.startswith(close, j):
        j += 2 if not raw and s.text[j] == "\\" else 1
    s.skip(min(j, len(s.text)) - s.i, True)
    s.emit(close)
    s.i += len(close)


def _quote(s: _Scan) -> None:
    """A char literal ('a', '\\n', '\\u{1F600}') or else a lifetime."""
    if s.peek(1) == "\\":
        end = s.text.find("'", s.i + 3)
    elif s.peek(1) not in ("", "\n") and s.peek(2) == "'":
        end = s.i + 2
    else:
        s.emit("'")
        s.i += 1
        return
    end = len(s.text) - 1 if end < 0 else end
    s.emit("'")
    s.i += 1
    s.skip(end - s.i, True)
    s.emit("'")
    s.i += 1


def _word(s: _Scan) -> None:
    """An identifier, or the prefix of a byte, C or raw string."""
    j = s.i
    while j < len(s.text) and (s.text[j].isalnum() or s.text[j] == "_"):
        j += 1
    word = s.text[s.i:j]
    hashes = 0
    while j + hashes < len(s.text) and s.text[j + hashes] == "#":
        hashes += 1
    after = s.text[j + hashes:j + hashes + 1]
    s.emit(word)
    s.i = j
    if word in RAW_PREFIXES and after == '"':
        s.emit("#" * hashes)
        s.i += hashes
        _string(s, hashes, True)
    elif word in STR_PREFIXES and hashes == 0 and after == '"':
        _string(s, 0, False)
    elif word == "b" and hashes == 0 and after == "'":
        _quote(s)
