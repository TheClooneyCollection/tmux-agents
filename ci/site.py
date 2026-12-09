#!/usr/bin/env python3
"""Build and check the public site offline, without running any agents."""
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "site/_out"


class Page(HTMLParser):
    def __init__(self, text):
        super().__init__()
        self.urls = []
        self.markers = set()
        self.feed(text)

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        self.markers.update(attrs)
        for key in ("src", "href", "poster"):
            if attrs.get(key):
                self.urls.append(attrs[key])
        if "srcset" in attrs:
            self.urls.extend(x.strip().split()[0] for x in attrs["srcset"].split(","))
        if tag == "meta" and attrs.get("property", attrs.get("name", "")) in {
            "og:image", "og:url", "twitter:image"
        }:
            self.urls.append(attrs["content"])


def check_release_builds():
    workflow = (ROOT / ".github/workflows/pages.yml").read_text()
    assert ("if: github.ref == 'refs/heads/main' || "
            "(github.event_name == 'workflow_dispatch' && github.ref == 'refs/heads/dev')") in workflow
    assert re.search(r"uses: actions/checkout@[^\n]+\n\s+with:\n\s+fetch-depth: 0", workflow)
    with tempfile.TemporaryDirectory() as directory:
        repo = Path(directory)
        shutil.copytree(ROOT / "site", repo / "site",
                        ignore=shutil.ignore_patterns("_out", "__pycache__"))
        (repo / "bin").mkdir()
        shutil.copyfile(ROOT / "bin/tmux-agents-board-serve.py",
                        repo / "bin/tmux-agents-board-serve.py")

        def git(*args):
            subprocess.run(["git", "-C", str(repo), *args], check=True,
                           stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)

        def build(expected, env=None):
            # Invoke from outside the repository to exercise path resolution.
            subprocess.run([sys.executable, str(repo / "site/build.py")],
                           cwd=repo.parent, env=env, check=True,
                           stdout=subprocess.DEVNULL)
            for name in ("index.html", "zh.html"):
                html = (repo / "site/_out" / name).read_text()
                assert f'/releases/latest">{expected}</a>' in html, (name, expected)

        git("init", "-q")
        git("-c", "user.name=Site test", "-c", "user.email=site@example.invalid",
            "-c", "commit.gpgsign=false", "commit", "--allow-empty", "-qm", "fixture")
        build("v2.9.0")  # A checkout without tags remains buildable.
        git("tag", "v9.8.7")
        build("v9.8.7")
        build("v2.9.0", {**os.environ, "PATH": ""})  # Source archive without Git.


def check():
    check_release_builds()
    OUT.mkdir(exist_ok=True)
    stale = OUT / "stale-preview.txt"
    stale.write_text("Never publish leftovers from a preview")
    subprocess.run([sys.executable, str(ROOT / "site/build.py")], check=True)
    assert not stale.exists(), "Build must remove stale preview output"
    for name, language in (("index.html", "en"), ("zh.html", "zh-CN")):
        text = (OUT / name).read_text()
        page = Page(text)
        assert f'lang="{language}"' in text, name
        assert {"data-theme-set", "data-show", "data-zoom", "data-pane",
                "data-copy", "data-wb", "data-wbcap"} <= page.markers, name
        for marker in ("ta-theme", "prefers-reduced-motion", "postMessage",
                       "twitter:card", "og:image", "board.html?mode=lanes"):
            assert marker in text, (name, marker)
    for path in sorted(OUT.glob("*.html")):
        text = path.read_text()
        for forbidden in ("local-drafts", "landing-lab", "127.0.0.1", ".ts.net"):
            assert forbidden not in text, (path.name, forbidden)
        urls = Page(text).urls + re.findall(r'url\([\s\"\']*([^\)\"\']+)', text)
        for value in urls:
            url = urlsplit(value)
            if url.netloc == "tmux-agents.clooney.io":
                relative = url.path.lstrip("/")
            elif url.scheme or url.netloc or not url.path:
                continue
            else:
                relative = url.path.lstrip("/")
            target = (OUT / unquote(relative or "index.html")).resolve()
            assert OUT.resolve() in target.parents, (path.name, value)
            assert target.is_file(), (path.name, "missing local asset", value)
    board = (OUT / "board.html").read_text()
    source = (ROOT / "bin/tmux-agents-board-serve.py").read_text()
    live = re.search(r"PAGE = r'''(.*?)'''", source, re.S).group(1)
    # The actual board is retained intact on either side of the injected stub.
    split = live.index("<script")
    assert board.startswith(live[:split]) and board.endswith(live[split:])
    assert "window.fetch=" in board and "pocket-weather" in board
    assert (OUT / "CNAME").read_text() == "tmux-agents.clooney.io\n"
    assert struct.unpack(">II", (OUT / "assets/og.png").read_bytes()[16:24]) == (1200, 630)
    assert struct.unpack(">II", (OUT / "assets/favicon-32.png").read_bytes()[16:24]) == (32, 32)
    assert struct.unpack(">II", (OUT / "assets/apple-touch-icon.png").read_bytes()[16:24]) == (180, 180)
    for path in sorted(OUT.rglob("*")):
        if path.is_file():
            print(f"{path.relative_to(OUT)}: {path.stat().st_size:,} bytes")
    print("Site checks passed (bilingual pages, live board, local assets, social image)")


if __name__ == "__main__":
    check()
