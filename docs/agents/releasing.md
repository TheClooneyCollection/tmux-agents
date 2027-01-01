# Commits and releases

## Commits and history

- Commit style: `feat: ...`, `fix: ...`, `docs: ...`, `test: ...`, `chore: ...`.
- **History is one straight line.** No merge or squash commits.
- Rebase finished work onto current `origin/dev`.
- Rerun CI if the base changed.
- Land on `dev` with:

  ```sh
  git merge --ff-only <branch>
  ```

- Push rebased feature branches with `--force-with-lease`.
- Confirm the history remains one line:

  ```sh
  git log --oneline --graph -5 origin/dev
  ```

- Never bypass required CI without explicit user approval.

## Branches

- `main` is the stable GitHub default branch and moves to release tags.
- `main` also takes any change the user approves for it: docs, skills or code.
- Build each approved change as its own commits on `origin/main`.
- If a mission's `base-branch` says `dev` but its brief says `main`, the brief wins: branch from `origin/main`.
- Outside a release, never move `main` to a `dev` commit or fast-forward `main` to `dev`.
- Land those approved changes on `main` with:

  ```sh
  git merge --ff-only <branch>
  ```

- Then rebase `dev` onto `main` and push `dev` with `--force-with-lease`.
- Without user approval, changes land on `dev` and reach `main` through a release.
- Development and pull requests target `dev`.
- Keep unfinished work on mission or feature branches so `dev` stays releasable.
- Fix bugs on `dev` and cut a patch release; do not create hotfix branches.

## Version

- The workspace `version` in `rust/Cargo.toml` is the single version source.
  `--version` prints it with the commit (`4.0.0-dev (abc1234)`), and the MCP
  server reports the same value. CHANGELOG.md holds release notes only.
- Between releases it is the next version with `-dev`, such as `4.0.0-dev`.
- The release commit sets it to the tag's version, such as `4.0.0-alpha.1`
  for `v4.0.0-alpha.1`.
- The first commit after the tag sets it back to the next `-dev` version.
- CI fails a `v*` tag whose version differs from `rust/Cargo.toml`
  (`ci/history.py`).

## Release steps

### Before tagging (both flows)

- Check new messages.
- Check HEAD.
- Check existing tags.
- A hold on the release must be lifted explicitly.

### A: Tag directly on main

A release may be tagged directly on `main` without going through `dev`.

1. Complete the pre-tag checks above.
   Commit the tag's version in `rust/Cargo.toml` on `main` (see [Version](#version)).
2. Create an annotated tag on `main`:

   ```sh
   git tag -a vX.Y.Z -m "vX.Y.Z"
   ```

3. Rebase `dev` onto `main`, then commit the next `-dev` version on `dev`.
4. Push `dev` with `--force-with-lease`.

### B: Release work on dev

1. Turn CHANGELOG.md's "Unreleased" entries into the version.
   Retain an empty "Unreleased" section.
   Use semver: minor for new options or changed behaviour, patch for fixes and docs.
2. Run every suite.
3. Create the release commit. It also sets `rust/Cargo.toml` to the tag's
   version (see [Version](#version)).
4. Complete the pre-tag checks above, then create an annotated tag:

   ```sh
   git tag -a vX.Y.Z -m "vX.Y.Z"
   ```

5. Commit the next `-dev` version on `dev`, then push `dev` and the tag.
6. Fast-forward `main` to the tagged commit:

   ```sh
   git push origin vX.Y.Z^{commit}:refs/heads/main
   ```

### Publish (both flows)

Publish separately:

```sh
gh release create vX.Y.Z --target main --title "vX.Y.Z: <concise summary>"
```

### Release binaries

Publishing the release starts `.github/workflows/release.yml`:

- It builds `tmux-agents-rs` for `aarch64-apple-darwin`, `x86_64-apple-darwin`, `x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu`.
- The Linux builds run on Ubuntu 22.04 and link against glibc; there is no musl build.
- It attaches `tmux-agents-rs-vX.Y.Z-<target>.tar.gz` and `SHA256SUMS` to the release.
- `install.sh` in a clone on that tag fetches the matching archive and checks its SHA-256.
- Check the release has five assets before announcing it:

  ```sh
  gh release view vX.Y.Z --json assets --jq '.assets[].name'
  ```

- If a build failed, rerun the failed jobs; never upload a binary built by hand.
- To try the workflow without releasing, run it with `workflow_dispatch` on a scratch branch. A dispatch run keeps the archives as workflow artifacts and publishes nothing.

## Release notes

- Start with one or two plain summary sentences.
- Include screenshots only for a big visible UI change.
- Use one-line screenshot captions.
- Use demo data and upload screenshots as release assets.
- Keep screenshots small; close-ups should be at most about 400px tall as displayed.
- Follow with 3–5 short user-facing bullets.
- End with links to the tagged CHANGELOG.md and previous-tag compare.
- Keep detailed options and internals in CHANGELOG.md.

Before making screenshots:

1. Compare with screenshots in the last few releases:

   ```sh
   gh release view vX.Y.Z
   ```

2. Skip screenshots when the UI looks essentially the same.
3. Read [ci/release-shots.md](../../ci/release-shots.md).

When including screenshots:

1. Lead with the full-window shot:

   ```sh
   python3 ci/release-demo.py --window
   ```

2. Follow with the board and web close-ups.
3. Inspect every PNG before upload.

## Codex probe

After a Codex CLI upgrade and before each release, run against the installed
Codex homes and rules:

```sh
ci/codex-probe.sh
```

- The probe needs real Codex authentication and is intentionally outside CI.
- Unescalated heredoc rows are diagnostic: they may FAIL under the Codex sandbox
  without blocking the release.
- argv, message-file and escalated-heredoc must pass.

## Tags

- Never move or delete a published tag.
- If something missed a release, ship a follow-up patch.

## After the release

- Reply as soon as the release is out.
- Send follow-ups (syncs, announcements) as notices.
- Update your installed copy; the author follows [Author only](author.md).
- Develop only in this repo, never in an installed copy.
- When a task says not to release or update, don't, and say in your reply what's left.

## Working together

- Agents may share one checkout.
- Agree file ownership first and hand over shared files in turn.
- Commit only your own paths:

  ```sh
  git commit -- <paths>
  ```

- Never use `git add -A` while others are working.
- Reread HEAD and your diff before committing.
- Never reset, stash or rebase over others' uncommitted changes.
- Push directly if origin hasn't moved; otherwise coordinate.
