# AGENTS.md

Notes for AI agents working on tmux-agents.

## Hard rules

- Never touch the user's tmux server: test with `tmux -L <testname>` and kill only your own socket.
- Tests and probes use stub agents; real `claude` or `codex` needs user approval (the pre-release probe is covered by release approval).
- From worktrees, run `install.sh` only with `--home DIR`, never against the real home.
- Bash that remains (`install.sh`, `integrations/`, `tests/`, `ci/`) targets bash 3.2 (macOS); the `bin/` stubs are POSIX `sh`.
- Decisions first: record user-decided behaviour changes in [docs/decisions/](docs/decisions/README.md), one file each, indexed in its README; answer UX questions before building.
- Update README.zh-CN.md with README.md in the same commit: same sections, order, commands, links and code blocks, in natural Chinese.
- Keep one straight history, no merge or squash commits; land with `git merge --ff-only`. Commit style: `feat:`, `fix:`, `docs:`, `test:`, `chore:`.
- `main` is the stable GitHub default branch and takes releases and user-approved changes; development and pull requests target `dev`. Releases may tag `main` directly, then rebase `dev` onto `main`.
- Outside releases, approved `main` changes use their own commits built on `origin/main`; never move `main` to a `dev` commit.
- In shared checkouts, agree file ownership first and commit only your own paths; never reset, stash or rebase over others' uncommitted changes.
- Every fix gets a test that fails without it; every new workflow gets a case in its suite.
- Keep list builds within their budget and read the state rules before changing `@state` or its markers; see [testing](docs/agents/testing.md#rules-that-keep-it-fast-and-correct).
- Chain gates here: workers run the required suites per [testing](docs/agents/testing.md); a reviewer reviews each mission branch before landing; after a landing batch one fresh runner checks CI on the final heads, and red becomes a fix mission. Other projects set their own gates; see [decision](docs/decisions/2026-12-20-chain-gates-from-project.md).
- No em dashes; keep the README short and move details to the guide.

## Rust

- Every command is the binary built from `rust/`; see [DESIGN.md](DESIGN.md#code). Dependencies: the standard library, `libc` and `clap` with the crates `ci/rust.sh` allows; any other crate needs the user's approval.
- Run `cargo` only from `rust/` or through `/bin/bash ci/rust.sh` (format, Clippy, size limits, tests); both use `ci/rust-test-runner.sh`, which keeps tests off the user's tmux server. Suites run the release build with the suite drivers, so run `cargo build --release --features test-units` in `rust/` first.
- A function has at most 50 lines and a non-test file at most 300 code lines; `ci/rust.sh` enforces both against `rust/size-baseline.txt`, which may only shrink. No `allow` or `expect` attributes.

## Read before

- Code or tests: [testing rules, required suites and performance/state constraints](docs/agents/testing.md).
- Committing, landing, releasing or upgrading Codex CLI: [commits and releases](docs/agents/releasing.md).
- Author's own machine, preview installs or post-release steps: [author instructions](docs/agents/author.md).
- Finding files or updating behaviour docs and skills: [layout](docs/agents/layout.md).
