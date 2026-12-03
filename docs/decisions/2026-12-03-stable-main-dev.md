# Stable main and development on dev

## Context

Development commits on `main` made the default branch differ from the latest release.

## Decision

Keep `main` at the latest release tag and retain it as the GitHub default. Develop and target pull requests on `dev`, with linear fast-forward landings. Keep unfinished work on mission or feature branches. Fix bugs on `dev` and publish patch releases instead of creating hotfix branches.

For work on `dev`, prepare the release commit and annotated tag there, retain an Unreleased changelog section, then fast-forward `main` to its peeled commit with `git push origin vX.Y.Z^{commit}:refs/heads/main`. A release may instead be tagged directly on `main` without going through `dev`; afterwards rebase `dev` onto `main` and push it with `--force-with-lease`. Pushing the annotated tag object directly is rejected by GitHub commit_refs_rules. CI runs for pushes to both branches.

For the one-time migration, preserve the existing main and its M61 commits on `dev`, publish the documentation-only v2.8.1 on top of v2.8.0, move main with the explicitly approved lease, then rebase the M61 commits onto v2.8.1.

## Why

The default branch is a stable installation source while development can continue without prematurely publishing features. Landing development directly on main and maintaining separate hotfix branches were rejected.
