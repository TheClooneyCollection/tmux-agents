# Performance

Measure shell startup first when popups or helpers feel slow. Ask your agent to use the tmux-agents-perf skill for a full diagnosis.

## Your shell's startup is paid on every popup and spawn

**Check.**

```sh
tmux show -gv default-shell          # the shell popups use
time fish -c true                    # with your config
time fish --no-config -c true        # without it
```

For bash use `bash -c true` (and `--norc`), for zsh `zsh -c true` (and `-f`). Tens of milliseconds is fine; hundreds is what you'll feel.

**Fix pattern.** Let non-interactive shells stop once `PATH` and the environment tmux-agents needs are set, and keep everything else for interactive shells. For fish, in `config.fish`, after `PATH` and exported variables:

```fish
status is-interactive; or return
```

Tools that set themselves up before `config.fish` (fish's `conf.d`, like mise's auto-activation) need their own switch, in a `conf.d` file that sorts first, e.g. `conf.d/00-noninteractive.fish`:

```fish
status is-interactive; or set -g MISE_FISH_AUTO_ACTIVATE 0
```

With that, `fish -c true` took 0.01 to 0.02s. Interactive shells and new panes load everything as before.

**Trade-offs.** Commands run with `fish -c` no longer see what the skipped parts set up: mise-managed tools, aliases and functions from the rest of the config. If a non-interactive command needs a mise tool, put mise's shims on PATH instead of activating it (`fish_add_path --append ~/.local/share/mise/shims`), or call the tool by full path. Prefer computing paths once over running a program to find them (Homebrew's unversioned `/opt/homebrew/opt/<formula>` links instead of `brew --prefix <formula>`).

**Symptom.** Even with a fast list, `prefix + a` took 0.5 to 0.7s to open.

**Cause.** tmux runs a popup's command, and the command of every new window or split, through your `default-shell` with `-c`. That shell reads its startup files first, even though nobody will type into it. A fish config that loaded thefuck and mise and called `brew` cost 0.26 to 0.47s per `fish -c`, before tmux-agents even started. So it was paid on every `prefix + a`, every `prefix + A`, and every `tmux-spawn`. (`run-shell`, which runs the hooks, uses `/bin/sh` and isn't affected.)

## Shell popup startup (command mode)

Shell startup now combines opener metadata into one read and pane option changes into one tmux invocation. Popup dispatch precedes deferred label refresh. `tests/shell-runtime-perf.sh` compares the implementation with commit `4ca5879` on a private socket using a marker shell and intercepted popup dispatch, including the child startup gate in call counts.

Five samples per version gave these medians on the development machine:

| Measurement | Before | After |
| --- | --- | --- |
| tmux calls before shell starts | 30 | 11 |
| tmux calls before popup dispatch | 41 | 11 |
| Shell startup, without instrumentation | 290.2ms | 138.0ms |
| Popup dispatch, without instrumentation | 395.9ms | 132.4ms |

These measure dispatch, not the time a popup finishes drawing. User interactive shell configuration is outside this measurement. The earlier estimate of 46 calls was not reproduced by this harness.

Command records share the existing batched record read. The list budget suite passed all 52 checks: 14 tools per rebuild, 22.5ms to fzf and 195.0ms to first rows; opening with a selected row took 27.0ms and 213.1ms respectively. These local timings are observations, not portable guarantees.

## Count which commands run

The binary can log each command it runs, for finding what is worth speeding up. The log is off until its file exists:

```sh
mkdir -p ~/.local/state/tmux-agents && touch ~/.local/state/tmux-agents/usage.tsv
```

Each line is `epoch<TAB>unit<TAB>mode`. The mode is `agent` (from an agent pane), `terminal` (typed at a terminal or in a popup) or `tmux` (hooks, key bindings, the status line). Arguments are never logged and nothing leaves the machine. Calls the binary makes of itself are counted too. Delete the file to stop. `XDG_STATE_HOME` moves it like the rest of the state.

```sh
cut -f2,3 ~/.local/state/tmux-agents/usage.tsv | sort | uniq -c | sort -rn
```

## Where to look next time

The `tmux-agents-perf` skill walks an agent through measuring each part of the path: the shell's startup, the list build against the budget, fzf and the popup, and process counts per command.

Details: [list-build measurements and budget](../design/list-build-performance.md).
