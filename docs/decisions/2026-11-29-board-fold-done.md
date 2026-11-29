# Fold completed agents on the board

Completed helpers can accumulate beneath a main after their work finishes. The board should stay calm while retaining their trace.

Fold agents whose displayed status is done by default, with a dim `✓ N done` summary beneath their parent or at the end of their root group. Keep every other status, pinned mains, and done ancestors of visible descendants. Count all folded descendants, not just direct children.

Watch uses `d` to show or fold done agents; the web board has a matching checkbox. JSON retains all agents in the selected view. Running view keeps its existing active-work filter. Done mission outcome lines and the `a` mission toggle are unchanged.

Do not dismiss agents automatically or hide idle agents: visibility is a reversible display preference, not lifecycle cleanup.
