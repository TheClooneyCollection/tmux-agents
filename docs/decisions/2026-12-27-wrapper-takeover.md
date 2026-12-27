# Start after a direct Codex wrapper

The sh and fish wrappers pin an ID before a pane has a name. After quitting
Codex, users can start a managed agent from that pane's own terminal.
Replace the wrapper-only ID so stale pins cannot act as the new agent.
Keep refusing ambiguous IDs, tracked panes and identities with an owner or
session record. A missing name alone is insufficient evidence of a wrapper.
