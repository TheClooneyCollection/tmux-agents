# Skip heavy CI for documentation-only changes

## Context

Documentation pushes ran thirteen jobs, including six on macOS. A docs push can cancel an unfinished code run, so comparing only the immediate push diff can hide untested code.

## Decision

Use a small Ubuntu changes job and keep independent static/docs checks on every run. For pushes, compare against the latest successful full CI run on the branch. Missing baselines or API failures run heavy CI. Keep all four macOS suite shards and the macOS install/upgrade job, including the v1.9.0 upgrade under Bash 3.2. Move only the separate skills CLI job to Ubuntu. Release tags matching `v*` and manual runs always run full CI.

Require static and the always-running ci-ok aggregate, which rejects failed/cancelled dependencies and accepts intentional skips. The later [unqueued macOS decision](2026-12-03-ci-unqueued-macos.md) adds a narrow exception for suite cancellations before execution. Heavy jobs depend only on the changes job and can run even if static fails. Release main and tag pushes each run CI.

## Why and coverage tradeoff

Documentation still needs heading, bilingual parity and link validation. A verified full-run baseline preserves code coverage across cancelled/failed runs and force pushes. Job gating avoids skipping the entire workflow, while the aggregate avoids relying on skipped matrix check names.

Moving skills CLI to Ubuntu removes macOS coverage for pinned skills@1.7.0 discovery, actual npm global installation in symlink and copy modes, and the subsequent forced installer handoff from those CLI-created layouts. These network integration flows use portable Node/Unix tools and remain tested on Ubuntu. macOS retains offline skill validation, installer tests and the v1.9.0 upgrade. This limited loss is accepted to remove one macOS job; it is not equivalent to retaining the full CLI integration on macOS.

## Rejected

Do not drop macOS suite shards or the macOS upgrade check. Do not skip the whole workflow for documentation, trust only before/after on pushes, or treat skill definitions and scripts as documentation-only changes. Do not require per-matrix checks; main ruleset 24526957 must use static and ci-ok when landing.
