"""Validate the release boundary, linear history and tag version in a full checkout."""
import json
import os
from pathlib import Path
import re
import subprocess


def git(*args):
    return subprocess.check_output(["git", *args], text=True).strip()


def release_boundary(required):
    tags = git("tag", "--sort=-version:refname", "--list", "v*").splitlines()
    latest = next((t for t in tags if re.fullmatch(r"v\d+\.\d+\.\d+", t)), None)
    main = "refs/remotes/origin/main"
    if not latest or not git("for-each-ref", "--format=%(objectname)", main):
        reason = "missing release tags or origin/main (fetch full history and tags)"
        if required:
            raise SystemExit(reason)
        print("SKIP release boundary:", reason)
        return
    dev = "refs/remotes/origin/dev"
    if not git("for-each-ref", "--format=%(objectname)", dev):
        print("SKIP release boundary: missing origin/dev")
        return
    # Approved changes can land on main between releases and flow into dev.
    extra = git("rev-list", main, "--not", "refs/tags/" + latest, dev)
    if extra:
        raise SystemExit(f"origin/main commits outside {latest} and origin/dev:\n{extra}")
    print("PASS: origin/main covered by", latest, "and origin/dev")


def linear_history(before, head):
    # New refs have no base. A force push may also remove the old tip
    # from a fresh clone. In both cases check all reachable commits.
    revision = head
    if before and before != "0" * 40:
        if subprocess.run(["git", "cat-file", "-e", before + "^{commit}"],
                          stderr=subprocess.DEVNULL).returncode == 0:
            revision = f"{before}..{head}"
    merges = git("rev-list", "--merges", revision)
    if merges:
        raise SystemExit(f"merge commits in {revision}:\n{merges}")
    print("PASS: linear history", revision)


def cargo_version(text):
    section = re.search(r"^\[workspace\.package\]\n(.*?)(?=^\[|\Z)", text, re.M | re.S)
    match = section and re.search(r'^version = "([^"]+)"', section.group(1), re.M)
    if not match:
        raise SystemExit("rust/Cargo.toml has no [workspace.package] version")
    return match.group(1)


def tag_version(ref):
    # A v* tag must name the version its commit builds, set in rust/Cargo.toml.
    if not ref.startswith("refs/tags/v"):
        return
    tag = ref.removeprefix("refs/tags/v")
    version = cargo_version((Path(__file__).parent.parent / "rust/Cargo.toml").read_text())
    if tag != version:
        raise SystemExit(f"tag v{tag} does not match rust/Cargo.toml version {version}")
    print("PASS: tag matches rust/Cargo.toml version", version)


if __name__ == "__main__":
    tag_version(os.getenv("GITHUB_REF", ""))
    release_boundary(bool(os.getenv("CI")))
    event = os.getenv("GITHUB_EVENT_NAME")
    if event in ("push", "pull_request"):
        payload = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text())
        if event == "pull_request":
            # Ignore the synthetic merge commit created by GitHub.
            pr = payload["pull_request"]
            linear_history(pr["base"]["sha"], pr["head"]["sha"])
        elif not payload.get("deleted"):
            linear_history(payload["before"], payload["after"])
    else:
        linear_history(None, "HEAD")
