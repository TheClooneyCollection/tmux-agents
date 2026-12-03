# Stable main and development on dev

## Context

Development commits on `main` made the default branch differ from the latest release.

## Decision

Keep `main` at the latest release tag and retain it as the GitHub default. Develop and target pull requests on `dev`, with linear fast-forward landings. Keep unfinished work on mission or feature branches. Fix bugs on `dev` and publish patch releases instead of creating hotfix branches.

Prepare the release commit and annotated tag on `dev`, retain an Unreleased changelog section, then fast-forward `main` to that tag. CI runs for pushes to both branches.

For the one-time migration, preserve the existing main and its M61 commits on `dev`, publish the documentation-only v2.8.1 on top of v2.8.0, move main with the explicitly approved lease, then rebase the M61 commits onto v2.8.1.

## Why

The default branch is a stable installation source while development can continue without prematurely publishing features. Landing development directly on main and maintaining separate hotfix branches were rejected.
