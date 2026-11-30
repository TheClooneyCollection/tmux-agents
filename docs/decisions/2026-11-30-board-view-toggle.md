# Board view keys return to the previous view

The user approved making watch view keys reversible, so a temporary view can
return to the view the user was reading.

Pressing `p` (current), `r` (running) or `A` (projects) for a different view saves
the old view and switches to the requested view. Pressing the current view key
swaps the current and previous views. Repeated presses alternate between them.
With no previous view, including startup with `--running` or `--projects`, the
current view key does nothing. Every actual switch resets the cursor to zero;
a no-op preserves it. Only the most recent view is remembered, not a stack.

This replaces always selecting the named view and resetting its cursor.
