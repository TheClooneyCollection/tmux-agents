# Rust port: list build measurements

Numbers for the [performance budget](../rust-port.md#performance-budget), recorded by T33 when the `list` and `render` units are both on and the list is built by one `tmux-agents-rs list-build` call.

## Method

As in the `tmux-agents-perf` skill: a private `tmux -L` server, PATH shims that count every tool launch, and a stub `fzf` that records when it starts and when the first batch of rows arrives. `tests/list-budget.sh` builds this fixture and reports the median of three runs per path. Each fixture was measured once, with no repeat loops and no added load:

    TMUX_AGENTS_IMPL=rust /bin/bash tests/helpers/run.sh tests/list-budget.sh --before bin/tmux-agents </dev/null
    TMUX_AGENTS_IMPL=rust /bin/bash tests/helpers/run.sh tests/list-budget.sh --small --before bin/tmux-agents </dev/null

`before` is the bash and Python build (`TMUX_AGENTS_RUST` empty); `after` is the Rust build (`TMUX_AGENTS_RUST=all`). Both legs read the same snapshot, and the suite checks that their rows are byte-identical.

Recorded on 2026-12-29 at 22:28 UTC on the development Mac (macOS, Apple silicon) while other worker sessions were running: the load average was about 18. Treat the numbers as one noisy sample, not a benchmark.

## Results

Medians of three, in milliseconds. "Build" is one `tmux-agents --list` reload. "To fzf" is from the picker's start to the stub `fzf` starting. "To first rows" is from the picker's start to the first batch of rows arriving in `fzf`.

| Fixture | Path | Bash and Python | Rust |
| --- | --- | ---: | ---: |
| 50 panes, 100 records | build, this window | 164.9 | 98.2 |
| 50 panes, 100 records | build, all windows | 147.7 | 94.2 |
| 50 panes, 100 records | to fzf | 60.3 | 73.4 |
| 50 panes, 100 records | to first rows | 393.6 | 202.5 |
| 50 panes, 100 records | to fzf, with `--select` | 41.0 | 54.7 |
| 50 panes, 100 records | to first rows, with `--select` | 296.1 | 151.4 |
| 2 panes, 4 records | build, this window | 211.8 | 89.8 |
| 2 panes, 4 records | build, all windows | 186.8 | 73.6 |
| 2 panes, 4 records | to fzf | 28.6 | 31.2 |
| 2 panes, 4 records | to first rows | 167.5 | 73.4 |
| 2 panes, 4 records | to fzf, with `--select` | 71.2 | 33.4 |
| 2 panes, 4 records | to first rows, with `--select` | 257.6 | 77.1 |

Tools launched per build:

| Path | Bash and Python | Rust |
| --- | ---: | ---: |
| build | 12 (tmux 4, perl, date, python3, awk, git 3, tr) | 4 (tmux 3, tr) |
| to fzf | 2 | 2 |
| to fzf, with `--select` | 3 | 3 |

The Rust build is the binary plus two tmux calls: one sequence for `show-options -g` and the client's window, and the registry's `list-panes -a`. The other two counted tools come from the `--list` wrapper (`tmux list-sessions` and `tr`). Git roots of plain repositories are found in-process; anything unusual still asks git.

Every build is faster in Rust, about half the bash time or better. "To fzf" does not run the list build: it is the same bash path in both legs. Under `TMUX_AGENTS_RUST=all` it also passes through the `agents` unit, which starts the binary, declines and runs the script, so that hop is in the Rust column until the picker itself is ported (T77, T78). With that hop, three of the four "to fzf" medians are higher in Rust.

Remeasuring "to fzf" is an acceptance item of T77 and T78: by gate G4 the Rust medians must not exceed the bash medians.

## Chip refresh

One before and after sample of `tmux-agents --chip`, on a private server with 11 named panes, 10 of them working, after one warm-up call each. The output was byte-identical.

| Implementation | Time |
| --- | ---: |
| Bash, awk | 80.6 ms |
| Rust (`TMUX_AGENTS_RUST=all`) | 70.7 ms |

## Report tool hook

One sample of `tmux-agent-report --pane %0 --tool-start` with a compact
`{"tool_name":"Read"}` payload on a private server, after one warm-up per
implementation. The tracked pane was already working with a turn start
time and no pending permission or question. Both calls exited 0 with
empty stdout and stderr.

| Implementation | Time |
| --- | ---: |
| Bash | 16.25 ms |
| Rust (`TMUX_AGENTS_RUST=all`) | 10.36 ms |

## T77 chip refresh

On 2026-12-29, one timed call per implementation on the same private
tmux server with one tracked working pane, a parent marker and
`CHIP_SPIN=SPIN`. Wall time from Python's `time.perf_counter()` around
`bin/tmux-agents --chip` was 33.04 ms with `TMUX_AGENTS_RUST=none` and
29.38 ms with `TMUX_AGENTS_RUST=all`. Both calls exited 0, printed
byte-identical output and had empty stderr.

The picker still falls back to Bash at T77. Separate default
`tests/list-budget.sh` runs measured 18.0 ms to fzf in Bash and 22.8 ms
through the Rust switch (21.2 and 30.6 ms with `--select`). T78 owns
the picker and the remaining startup comparison.

## T78 picker

On 2026-12-29, separate Bash and Rust runs of `tests/list-budget.sh`
used 50 panes, 100 records and three paths on private tmux servers.
Times are medians of three opens in milliseconds, measured from launch.

| Open | Bash to fzf | Rust to fzf | Bash to first rows | Rust to first rows |
| --- | ---: | ---: | ---: | ---: |
| Default | 17.5 | 13.3 | 149.0 | 51.2 |
| With `--select` | 20.6 | 13.6 | 154.2 | 52.9 |

Both Rust paths used two counted tools through fzf startup and one
pane snapshot per list build. All 70 Rust budget checks passed.

## M151-19 list budget, timing on

On 2026-12-30 between 10:43 and 10:44 UTC, on the development Mac,
`port/rust` at 103b042 with a fresh `cargo build --release`. Five
separate runs of

    TMUX_AGENTS_IMPL=rust /bin/bash tests/helpers/run.sh tests/list-budget.sh --before bin/tmux-agents </dev/null

with timing on (`TMUX_LIST_BUDGET_SKIP_TIME` unset), 50 panes and 100
records. Each run reports the median of three builds or opens per path;
the table gives the median of the five run medians, in milliseconds.
`Bash` is the bash and Python build (`TMUX_AGENTS_RUST` empty), `Rust`
is `TMUX_AGENTS_RUST=all`. The load average was 4.18 before and 4.62
after. All five runs passed their 70 checks.

| Path | Bash | Rust |
| --- | ---: | ---: |
| build, this window | 113.6 | 37.6 |
| build, all windows | 112.6 | 37.8 |
| to fzf | 20.3 | 14.5 |
| to first rows | 138.8 | 52.9 |
| to fzf, with `--select` | 22.6 | 14.9 |
| to first rows, with `--select` | 144.9 | 53.5 |

Rust is faster on every path. Its builds launch 3 counted tools (all
tmux) against 12 for bash, and both pre-fzf paths launch 2 tools against
2 and 3. One bash run was an outlier on the builds (186.0 and 228.2 ms);
the medians are not affected by it.
