# Separate project boards

Date: 2026-11-29

Multi-project board views place a blank line and a dim horizontal rule between project boards. The rule fits the terminal width. The web view uses a spaced horizontal divider. There is no divider before the first or after the last project; single-project views retain their layout. This applies to running and projects views, including expanded completed missions.

Watch refreshes must not freeze the cached spinner or keyboard input while resolving projects or rendering. Keep one snapshot in flight so project-cache writes stay serialized. A changed view discards the in-flight snapshot. Preserve the existing no-animation policy when the board overflows the terminal.
