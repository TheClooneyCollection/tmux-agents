# Warn when a mission spawn exceeds its helper limit

Direct `tmux-spawn --mission ID` can exceed the helper threshold used by
`mission send` to rotate work into a sub-mission.

Keep the spawn successful. After logging the spawn, count lifetime helpers with
the shared helper counter. If the new count exceeds the configured limit and
the spawned role is not interface, print the count and suggest asking main to
send follow-ups through `mission send`. Append a progress log and send main a
quiet note, resolving the spawner's parent first and the project main as fallback.
The same rule applies to root and `M<root>-<n>` mission IDs.

This makes overload visible while allowing the interface to finish its current
work. Blocking spawns or automatically creating a sub-mission here was rejected;
main retains control of follow-up dispatch.
