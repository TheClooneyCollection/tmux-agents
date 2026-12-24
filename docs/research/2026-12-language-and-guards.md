# M92 notes: Rust rewrite vs Python for the logic layer

Status: parked todo, not scheduled (M92).

Verdict: agree with main on all three points, with two adjustments (see "Where I differ"). Evidence is from dev at 449616a (588 commits, 141 `fix` commits).

## Inventory (lines, `git ls-files`, wc -l)
Total about 12.4k lines in bin/ + ci/ (tests: 117 files, 17.3k lines of bash).
- **bash, ~9.4k in bin/**: lib.sh 2019 (shared: records, ids, state, locks, tmux wrappers), tmux-spawn 817, tmux-agents 688 (dispatcher/popup), tmux-ask 672, tmux-connect 426, tmux-agents-mission 379, tmux-agents-start 330, tmux-agent-report 328, tmux-agents-board 269, status 152, shell 150, main-sequence 159, shell-history 146, notes-lib 149, chain 173, dismiss 122, projects 121, turn-state 96, plus ~20 small scripts (peek, read, rename, disconnect, role, open, ci...).
- **perl, ~1.1k**: tmux-agents-board.pl 452 (board JSON), project-config 363 (config parsing), board-git.pl 136, helper-usage.pl 25.
- **awk, ~570**: tmux-agents-list.awk 537 (pane snapshot, graph walks for the list), records.awk 28.
- **python, 1.9k**: board-serve.py 610 (web board, the only runtime Python), ci/ (docs.py, release-demo.py, release-shots.py, readme-chat.py, shards.py), tests/helpers/fzf-required.py.
- Observation: logic is already outside bash in places (perl/awk for hard parsing). So the codebase is polyglot today; consolidating perl+awk into Python is the cheapest win. Python 3 is already required (board serve, command-history preflight f28d064).

## Bug evidence (141 `fix` commits, classified by subject; judgement calls, so counts are approximate)
- **Bash/shell-specific, ~22 (16%)**: bash 3.2 empty-array (b3dced2), BSD awk control chars (3e7f499), quoting/literal args and newline/tab values (9965dd5, e2eb8c7, 6f0dff4, b181ffc, 575c5e4, 33e980a, 42363b2), SIGPIPE under grep -q (4c6fb07), signal exits (e3173ab), lock and write races (f5fecb2, cf6035d, 420f9cf, 88f2d1b), unset vs empty args (8edd3d2), path/link handling (4276e03, 5611163), env restore (31587ed), others.
- **Test-environment portability, ~6 fix + 4 test commits**: a0e9a3d, d823244, 93ee93e, d1f1b37; 2c948dc, 1468732, 29a178d, 67d2d75 (macOS vs Ubuntu: temp dir aliases, BSD tools, timing). CI runs macOS and Linux since 2b8c4a8.
- **Boundary/behaviour, ~110 (78%)**: tmux and agent-CLI behaviour any language would hit: turn state, idle vs needs-you, Codex/Claude hook quirks, trust prompts, pane lifecycle, resume, ownership, board UX/layout, README/demo tooling. Examples: ad61445, 6ad390f, 3885ad3, a7ff223, 0005c3d, 135c4ef, 998d7ab.
- Takeaway: most bugs are design/state-machine and tmux/agent-CLI quirks, not language. Rust would not have prevented them. A fraction (about 1 in 6) is shell footguns, concentrated in parsing, quoting and locking, which Python fixes cheaply. Many logic bugs (state transitions) would be easier to unit-test in Python, though.

## Ranked todo: move to Python
Effort is rough agent-hours. Test coverage means existing bash suites that act as a safety net.
1. **Mission state + helper usage** (tmux-agents-mission 379 + helper-usage.pl 25 + records pieces in lib.sh). Already mixes bash, awk and perl for key=value files and logs; tested by mission*.sh (~700 lines) and board-data. Risk low, gain high (removes perl/awk subprocess chains, simple unit tests). Effort 4-6.
2. **Config parsing** (tmux-agents-project-config.pl 363, chain-config 78, role). Pure parsing, perl already; tests chain-config*.sh, project-config suites. Risk low, gain medium (unify languages). Effort 3-4.
3. **Board data** (board.pl 452 + board-git.pl 136, joined with board-serve.py). Same JSON feeds both CLI and web; Python would share code with serve. Tests board-data.sh 248, board.sh 836, board-serve.sh 809 (strong). Risk medium (output must be byte-identical), gain medium-high. Effort 5-8.
4. **List/records graph walk** (list.awk 537, records.awk). Performance-budgeted (list build budget decision 2026-10-04); Python startup (~20-30 ms) can hurt prefix+a. Test list-*.sh good. Risk high (latency), gain medium. Do last, only if startup measured acceptable; consider one long-lived helper.
5. **Message/request lifecycle** (tmux-ask 672 + queue/locks in lib.sh). Race-prone, most behaviour bugs live here, but it is tmux-heavy and covered by many suites. Risk high; split out only pure parts (parsing, id and state transitions).
Leave in bash: tmux-peek/read/rename/disconnect/open/shell*, start/spawn tmux command plumbing, install.sh.

## Type checking
- Today only board-serve.py (610) ships; ci Python (about 1.2k) and tests/helpers add little. pyright/mypy/ruff are not installed locally. Add `ci/types.sh` (or extend ci/static.sh) running `pyright` or `mypy --strict` on `bin/*.py ci/*.py`; start non-strict on current files, strict for new modules. Needs a pinned install (pip in CI, `pip install pyright` or mypy), a few hours to clear existing errors. Value grows only after step 1-3 add Python. Note static.sh only discovers `.sh` and `#!...sh` files, so Python scripts and perl/awk files get no static checks now; add `python3 -m py_compile` at minimum.

## Code guards for doc-only rules (AGENTS.md hard rules, docs/agents)
- Never push/move `main` except to a release-tag commit (M86/M87): server-side branch protection or a `pre-push` hook plus a CI check that `origin/main` is an ancestor-or-equal of the latest tag. Biggest value.
- README.md vs README.zh-CN.md parity: already in ci/docs.py (good model).
- No em dashes: grep check in ci/docs.py for docs and README.
- Target bash 3.2: static check forbidding `declare -A`, `mapfile`, `readarray`, `${var^^}`, `&>>` (grep list in static.sh); shellcheck `--shell=bash` does not catch these.
- Never `--no-ff`/merge commits on main/dev: CI check `git rev-list --merges` is empty over the push range.
- "Every fix gets a test": weak heuristic only (fix: commit touching tests/); optional commit-msg check.
- Decisions recorded for behaviour changes: leave as review rule.
- Tests use `tmux -L`, never the user's server: a guard in tests/helpers failing if `TMUX` is inherited or a bare `tmux` hits the default socket (a0e9a3d/d823244 already isolate env).
- Mission `--base` guard: reject `--base`/base-branch mismatches with the brief is not mechanically checkable; keep as docs.

## Where I differ from main's view
1. Order: do type checking and guards (cheap, days) before moving code; type checking only pays once there is more Python. Step 2 and 3 in main's list are really "prep"; step 1 is the work.
2. Do not move the list/awk path or ask/lifecycle path to Python without a startup-latency measurement; the list budget decision is a hard constraint, and most of the ~110 boundary bugs sit there regardless of language.

## Rust
Only worth it if the project needs a single static binary with no bash/Python/perl/awk dependencies, a persistent daemon owning state (replacing file locks and tmux options), or a latency target below process startup that Python cannot meet. Nothing in the bug history points that way: the project is glue around tmux and agent CLIs, so tmux/agent behaviour dominates, and a rewrite of ~12k lines plus 17k lines of bash tests would cost far more than the ~16% of bugs it could prevent. Revisit if a daemon replaces the file-based state.

## M129 config parser startup sample

On macOS, time each command once with Bash `time` on a fresh private tmux
server, in this order. Use the isolated HOME and XDG paths from
`tests/helpers/chain-environment.sh`, the stub agents and private socket from
`tests/project-launchers.sh`, a single `$tmp/alpha shell` project row and no
saved profiles. Timings end when the command returns. They exclude server
setup and do not measure agent readiness.

| Command | 2c888f1 wall | Python wall | 2c888f1 user + sys | Python user + sys |
| --- | ---: | ---: | ---: | ---: |
| `bin/tmux-agents main-sequence --no-attach` | 1121 ms | 510 ms | 309 ms | 405 ms |
| `bin/tmux-agents start chain "$tmp/alpha" --new-window` | 358 ms | 163 ms | 129 ms | 145 ms |

Wall time fell in these samples while CPU time rose. A single pair cannot
separate cache and scheduling effects from the parser change.
