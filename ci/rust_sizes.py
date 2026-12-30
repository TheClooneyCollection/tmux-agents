#!/usr/bin/env python3
"""Size limits for the Rust workspace, held by a shrink-only baseline.

Two limits:
- a function has at most 50 lines (clippy::too_many_lines, threshold in
  rust/clippy.toml); the counts come from clippy's JSON on stdin;
- a non-test .rs file has at most 300 code lines: blank lines, comment-only
  lines and inline #[cfg(test)] modules are not counted.

Test code is an inline #[cfg(test)] module, a file its parent module declares
behind #[cfg(test)], or a file in a crate's tests/ directory. A #[path]
attribute or a test-only module further up is not followed, so such a file
counts as production code.

rustfmt leaves a statement unformatted when it holds a string literal it
cannot fit, and that statement then counts as one line. So a non-test line
over 160 columns fails unless its code outside string literals (after a
leading const or static head) is at most 16 characters: give the literal its
own line, split it with a backslash continuation, or hoist it into a const.

rust/size-baseline.txt lists the violators that existed when the limits came
in. An entry may only shrink: a new violator, a grown entry, or an entry that
is now smaller than recorded (or gone) fails the check. After shrinking one,
run `update` to lower the baseline; `update` refuses to add or grow entries.

rust/size-allow.txt lists approved exceptions, one per line with a maximum
and a reason. A listed item passes up to its maximum. Any allow or expect
attribute in the sources (cfg_attr forms included, test code too) fails.

Usage (from the repo root or anywhere):
  cargo clippy --workspace --lib --bins --message-format=json -- \
    -W clippy::too_many_lines | python3 ci/rust_sizes.py check
  ... | python3 ci/rust_sizes.py update
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path
from typing import Dict, Iterable, Iterator, List, Tuple

import rust_lex

FILE_LIMIT = 300
ROOT = Path(__file__).resolve().parent.parent / "rust"
BASELINE = ROOT / "size-baseline.txt"
ALLOW = "size-allow.txt"
WIDE_LINE = 160
SHORT_CODE = 16
CONST_HEAD = re.compile(r"^(pub(\([^)]*\))? )?(const|static) \w+ *: *[^=]+= *")
LINT_ATTRIBUTE = re.compile(r"#!?\[\s*(cfg_attr\s*\([^\]]*\b)?(allow|expect)\s*\(")
TEST_MOD = r"#!?\[\s*cfg\s*\(\s*test\s*\)\s*\]\s*(#\[[^\]]*\]\s*)*(pub(\([^)]*\))?\s+)?mod\s+{}\s*;"
LINT = "clippy::too_many_lines"

Key = Tuple[str, str, str]  # (kind, path, name)
Sizes = Dict[Key, int]


def code_lines(text: str) -> int:
    """Counts code lines: lines with code or string literal text, outside
    inline #[cfg(test)] modules. Blank and comment-only lines do not count."""
    return sum(1 for _, _, line in _non_test_lines(text) if line.code.strip() or line.literal)


def wide_lines(text: str) -> List[str]:
    """Returns a note for each non-test line wider than WIDE_LINE whose code
    outside string literals (a leading const or static head aside) is longer
    than SHORT_CODE. rustfmt leaves such a statement unformatted, so it would
    count as one line however much code it holds."""
    notes: List[str] = []
    for number, raw, line in _non_test_lines(text):
        if len(raw) <= WIDE_LINE:
            continue
        code = CONST_HEAD.sub("", line.code.strip())
        if len(code) > SHORT_CODE:
            notes.append(f"{number}: {len(raw)} columns, {len(code)} outside string literals")
    return notes


def lint_attributes(text: str) -> List[int]:
    """Returns the line of each allow, expect or cfg_attr(..., allow/expect)
    attribute, wherever it is split, outside comments and string literals."""
    code = "\n".join(line.code for line in rust_lex.scan(text))
    return [code.count("\n", 0, m.start()) + 1 for m in LINT_ATTRIBUTE.finditer(code)]


def _non_test_lines(text: str) -> Iterator[Tuple[int, str, rust_lex.Line]]:
    """Yields (number, raw line, lexed line) outside #[cfg(test)] modules."""
    raw = text.split("\n")
    if text.endswith("\n"):
        raw.pop()
    lexed = rust_lex.scan(text)
    i = 0
    while i < len(raw):
        if raw[i].strip() == "#[cfg(test)]":
            end = _test_module_end(raw, i)
            if end is not None:
                i = end + 1
                continue
        yield i + 1, raw[i], lexed[i]
        i += 1


def _test_module_end(lines: List[str], attr: int) -> int | None:
    """Returns the closing line of the module under a #[cfg(test)] attribute.

    rustfmt puts the closing brace of a module on its own line at the
    indentation of `mod`, which is what this matches.
    """
    j = attr + 1
    while j < len(lines) and lines[j].strip().startswith("#["):
        j += 1
    if j >= len(lines):
        return None
    line = lines[j]
    stripped = line.strip()
    if not re.match(r"(pub(\([^)]*\))? )?mod \w+ \{$", stripped):
        return None
    indent = line[: len(line) - len(line.lstrip())]
    for k in range(j + 1, len(lines)):
        if lines[k] == indent + "}":
            return k
    return None


def is_test_file(rel: str, root: Path) -> bool:
    """A file is test code when it sits in a crate's tests/ directory (cargo
    integration tests) or its parent module declares it behind #[cfg(test)].
    #[path] attributes and test-only ancestors further up are not followed."""
    parts = rel.split("/")
    if len(parts) > 3 and parts[0] == "crates" and parts[2] == "tests":
        return True
    name = parts[-1][:-3]
    folder = parts[:-1]
    if name == "mod" and folder:
        name, folder = folder[-1], folder[:-1]
    if not folder:
        return False
    here = root.joinpath(*folder)
    parents = [here.with_suffix(".rs")] + [here / f for f in ("mod.rs", "lib.rs", "main.rs")]
    declared = re.compile(TEST_MOD.format(re.escape(name)))
    for parent in parents:
        if parent.is_file() and parent != root / rel:
            code = "\n".join(line.code for line in rust_lex.scan(parent.read_text(encoding="utf-8")))
            if declared.search(code):
                return True
    return False


def scan_sources(root: Path) -> Tuple[Sizes, List[str]]:
    """Returns the oversized files and the wide-line and attribute errors."""
    sizes: Sizes = {}
    errors: List[str] = []
    for path in sorted(root.rglob("*.rs")):
        rel = path.relative_to(root).as_posix()
        if rel.startswith("target/"):
            continue
        text = path.read_text(encoding="utf-8")
        errors += [f"lint attribute: {rel}:{n}; fix the lint instead; size exceptions go in rust/{ALLOW}"
                   for n in lint_attributes(text)]
        if is_test_file(rel, root):
            continue
        errors += [f"wide line: {rel}:{note}; put the literal on its own line or in a const"
                   for note in wide_lines(text)]
        n = code_lines(text)
        if n > FILE_LIMIT:
            sizes[("file", rel, "-")] = n
    return sizes, errors


def function_sizes(messages: Iterable[str], root: Path) -> Sizes:
    """Reads cargo's JSON messages and keeps the too_many_lines warnings."""
    found: Dict[Tuple[str, int], Tuple[str, int]] = {}
    for raw in messages:
        raw = raw.strip()
        if not raw.startswith("{"):
            continue
        msg = json.loads(raw)
        if msg.get("reason") != "compiler-message":
            continue
        diag = msg["message"]
        if (diag.get("code") or {}).get("code") != LINT:
            continue
        span = next(s for s in diag["spans"] if s.get("is_primary"))
        count = re.search(r"\((\d+)/\d+\)", diag["message"])
        if count is None:
            continue
        lines = int(count.group(1))
        rel = _relative(span["file_name"], root)
        head = " ".join(t["text"] for t in span.get("text", [])[:1])
        name = re.search(r"\bfn\s+(\w+)", head)
        found[(rel, span["line_start"])] = (name.group(1) if name else "?", lines)
    sizes: Sizes = {}
    for (rel, _line), (name, lines) in sorted(found.items()):
        key = ("fn", rel, name)
        n = 2
        while key in sizes:
            key = ("fn", rel, f"{name}#{n}")
            n += 1
        sizes[key] = lines
    return sizes


def _relative(name: str, root: Path) -> str:
    path = Path(name)
    if path.is_absolute():
        try:
            return path.resolve().relative_to(root.resolve()).as_posix()
        except ValueError:
            return path.as_posix()
    return path.as_posix()


def read_baseline(path: Path) -> Sizes:
    sizes: Sizes = {}
    if not path.exists():
        return sizes
    for line in path.read_text(encoding="utf-8").splitlines():
        if not line.strip() or line.startswith("#"):
            continue
        kind, rel, name, lines = line.split("\t")
        sizes[(kind, rel, name)] = int(lines)
    return sizes


def format_baseline(sizes: Sizes) -> str:
    out = [
        "# Size-limit violators that may only shrink. See ci/rust_sizes.py.",
        "# kind\tpath\tname\tlines",
    ]
    for (kind, rel, name), lines in sorted(sizes.items()):
        out.append(f"{kind}\t{rel}\t{name}\t{lines}")
    return "\n".join(out) + "\n"


def read_allow(path: Path) -> Tuple[Dict[Key, int], List[str]]:
    """Reads rust/size-allow.txt: kind, path, name, max lines, reason."""
    allowed: Dict[Key, int] = {}
    errors: List[str] = []
    if not path.exists():
        return allowed, errors
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if not line.strip() or line.startswith("#"):
            continue
        fields = line.split("\t")
        if (len(fields) != 5 or fields[0] not in ("fn", "file") or not fields[3].isdigit()
                or not fields[4].strip()):
            errors.append(f"{ALLOW}:{number}: want kind<TAB>path<TAB>name<TAB>max<TAB>reason")
            continue
        allowed[(fields[0], fields[1], fields[2])] = int(fields[3])
    return allowed, errors


def compare(current: Sizes, baseline: Sizes) -> Tuple[List[str], List[str]]:
    """Returns (growth, stale): growth always fails; stale needs `update`."""
    growth: List[str] = []
    stale: List[str] = []
    for key, lines in sorted(current.items()):
        if key not in baseline:
            growth.append(f"new violator: {_label(key)} has {lines} lines")
        elif lines > baseline[key]:
            growth.append(f"grown: {_label(key)} has {lines} lines, baseline {baseline[key]}")
    for key, lines in sorted(baseline.items()):
        now = current.get(key)
        if now is None:
            stale.append(f"fixed: {_label(key)} is within the limit now, baseline {lines}")
        elif now < lines:
            stale.append(f"shrunk: {_label(key)} has {now} lines, baseline {lines}")
    return growth, stale


def _label(key: Key) -> str:
    kind, rel, name = key
    limit = f"limit {FILE_LIMIT}" if kind == "file" else "limit 50"
    return f"{rel} ({limit})" if kind == "file" else f"{rel} fn {name} ({limit})"


def main(argv: List[str], stdin: Iterable[str], root: Path = ROOT, baseline: Path = BASELINE) -> int:
    if len(argv) != 1 or argv[0] not in ("check", "update"):
        print(__doc__.strip(), file=sys.stderr)
        return 2
    messages = list(stdin)
    if not any('"reason":"build-finished"' in m.replace(" ", "") for m in messages):
        print("rust sizes: no cargo clippy JSON on stdin; pipe in the clippy command from ci/rust.sh", file=sys.stderr)
        return 2
    files, source_errors = scan_sources(root)
    current = {**files, **function_sizes(messages, root)}
    recorded = read_baseline(baseline)
    allowed, errors = read_allow(root / ALLOW)
    errors += source_errors
    for key, most in sorted(allowed.items()):
        lines = current.pop(key, 0)
        recorded.pop(key, None)
        if lines > most:
            errors.append(f"over allowed: {_label(key)} has {lines} lines, allowed {most}")
    growth, stale = compare(current, recorded)
    growth = errors + growth
    for line in growth:
        print(f"rust sizes: {line}", file=sys.stderr)
    if growth:
        print("rust sizes: split the code; the baseline only shrinks", file=sys.stderr)
        return 1
    if argv[0] == "update":
        baseline.write_text(format_baseline(current), encoding="utf-8")
        print(f"rust sizes: baseline has {len(current)} entries")
        return 0
    for line in stale:
        print(f"rust sizes: {line}", file=sys.stderr)
    if stale:
        print("rust sizes: lower the baseline with `python3 ci/rust_sizes.py update`", file=sys.stderr)
        return 1
    print(f"rust sizes: ok, {len(current)} baselined violators")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:], sys.stdin))
