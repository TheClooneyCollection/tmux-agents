"""Validate the release boundary and linear history in a full checkout."""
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


if __name__ == "__main__":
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
