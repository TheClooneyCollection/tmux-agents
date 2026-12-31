# List-build performance

## The agent list was slow to build (fixed in v1.7.0)

**Symptom.** `prefix + a` took several seconds to open, and so did every `ctrl-t` switch between "this window" and "all windows": 4.5s and 4.9s on 28 panes and 45 session records.

**Cause.** Each list build looked things up one agent at a time: a tmux call per name, a tmux call per step when walking up an agent's parents, a `git` call per directory, plus `awk`, `basename` and `date` per row. One build launched about 850 processes on that data, and about 2,650 on a 50-pane, 100-record test fixture.

**Fix.** One `tmux list-panes -a` snapshot and one read of the session records per build; the registry reader resolves parents and window scope in memory before the rows are formatted in the same process, and each directory's project is computed once. That reduced a build to about 0.1s and 12 to 15 processes. With cached tmux-option configuration, the 50-pane/100-record fixture uses 12 processes for a list rebuild and up to 17 for opening with a selected row, including the configuration parser. `tests/list-budget.sh` fails any build over 20 external processes (counted through a PATH shim) or over a loose time cap, so per-agent lookups can't creep back in. Since v1.7.1 the picker also draws its frame before the rows are ready (`start:reload`), so the popup appears in about 50ms.

To compare an older checkout against the current picker, run these sequentially with the older executable's absolute path. Both use private tmux servers, freeze the clock and compare the local and all-window rows byte for byte. The first uses 2 panes and 4 records, the second 50 panes and 100 records. Each reports the median of three runs, including time to fzf and time to the first batch.

```sh
bash tests/list-budget.sh --small --before /path/to/old/bin/tmux-agents
bash tests/list-budget.sh --before /path/to/old/bin/tmux-agents
```
