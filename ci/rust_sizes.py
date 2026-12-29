#!/usr/bin/env python3
"""Size limits for the Rust workspace, held by a shrink-only baseline.

Two limits:
- a function has at most 50 lines (clippy::too_many_lines, threshold in
  rust/clippy.toml); the counts come from clippy's JSON on stdin;
- a non-test .rs file has at most 300 code lines: blank lines, comment-only
  lines and inline #[cfg(test)] modules are not counted.

rust/size-baseline.txt lists the violators that existed when the limits came
in. An entry may only shrink: a new violator, a grown entry, or an entry that
is now smaller than recorded (or gone) fails the check. After shrinking one,
run `update` to lower the baseline; `update` refuses to add or grow entries.

rust/size-allow.txt lists approved exceptions, one per line with a maximum
and a reason. A listed item passes up to its maximum. Inline allow or expect
attributes for too_many_lines are forbidden.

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
from typing import Dict, Iterable, List, Tuple

FILE_LIMIT = 300
ROOT = Path(__file__).resolve().parent.parent / "rust"
BASELINE = ROOT / "size-baseline.txt"
ALLOW = "size-allow.txt"
INLINE_ALLOW = re.compile(r"#!?\[\s*(allow|expect)\s*\([^]]*too_many_lines")
LINT = "clippy::too_many_lines"

Key = Tuple[str, str, str]  # (kind, path, name)
Sizes = Dict[Key, int]


def code_lines(text: str) -> int:
    """Counts code lines, skipping blanks, comments and #[cfg(test)] modules."""
    lines = text.splitlines()
    count = 0
    i = 0
    in_block = False
    while i < len(lines):
        stripped = lines[i].strip()
        if in_block:
            if "*/" in stripped:
                in_block = False
            i += 1
            continue
        if stripped == "#[cfg(test)]":
            end = _test_module_end(lines, i)
            if end is not None:
                i = end + 1
                continue
        if not stripped or stripped.startswith("//"):
            i += 1
            continue
        if stripped.startswith("/*"):
            in_block = "*/" not in stripped[2:]
            i += 1
            continue
        count += 1
        i += 1
    return count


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


def is_test_file(rel: str) -> bool:
    parts = rel.split("/")
    name = parts[-1]
    return "tests" in parts[:-1] or name in ("tests.rs", "test.rs") or name.endswith("_tests.rs")


def file_sizes(root: Path) -> Sizes:
    sizes: Sizes = {}
    for path in sorted(root.rglob("*.rs")):
        rel = path.relative_to(root).as_posix()
        if rel.startswith("target/") or is_test_file(rel):
            continue
        n = code_lines(path.read_text(encoding="utf-8"))
        if n > FILE_LIMIT:
            sizes[("file", rel, "-")] = n
    return sizes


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


def inline_allows(root: Path) -> List[str]:
    """Finds allow or expect attributes for too_many_lines in the sources."""
    found: List[str] = []
    for path in sorted(root.rglob("*.rs")):
        rel = path.relative_to(root).as_posix()
        if rel.startswith("target/"):
            continue
        for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            if INLINE_ALLOW.search(line):
                found.append(f"inline allow: {rel}:{number}; list exceptions in rust/{ALLOW}")
    return found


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
    current = {**file_sizes(root), **function_sizes(messages, root)}
    recorded = read_baseline(baseline)
    allowed, errors = read_allow(root / ALLOW)
    errors += inline_allows(root)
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
