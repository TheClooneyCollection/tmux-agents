# Skip heavy CI for documentation-only changes

## Context

Documentation pushes ran thirteen jobs, including six on macOS.

## Decision

Keep the Ubuntu static/docs check on every CI run. Gate runtime, install and skills CLI jobs for documentation-only changes, without workflow-level path filters. Keep all four macOS suite shards and move the separate install and skills CLI coverage to Ubuntu only. Tags and manual runs always run full CI.

## Why

Documentation still needs heading, bilingual parity and link validation. Job-level skipping reports a completed check instead of leaving required checks pending. Installation and skills CLI checks use portable tools and isolated homes; platform coverage remains in the macOS suites, including install and skills tests.

## Rejected

Do not drop macOS suite shards or skip the whole workflow for documentation. Do not treat skill definitions, workflow changes or executable files as documentation-only changes.
