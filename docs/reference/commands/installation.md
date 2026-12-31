# Installation and agent selection

## Installation

To try installation safely, run `./install.sh --home /tmp/tmux-agents-home`.
The installer creates that home, keeps inherited `CODEX_HOME`, `TMUX_AGENTS_CODEX_HOMES`
entries and `BIN_DIR` only when they resolve inside it, and defaults commands to
`DIR/.local/bin`. It skips turn-state migration, and
prints configuration paths for the sandbox. `--dry-run` previews without writing.
Without `--home`, linked worktrees and destinations outside `$HOME` are refused
before any write, including in dry-run mode. `--force` explicitly overrides those
guards for a normal install and also backs up and replaces conflicting real files.
Codex homes outside `$HOME` therefore need `--force`. Sandbox installs still cannot
write outside their home, and `/` is refused as HOME even with `--force`.
All installs discover Codex accounts only from environment variables, never tmux
settings; export the account map before installing profiles configured only in tmux.
Runtime discovery is unchanged: empty account maps still fall back to tmux settings.

### Converting the state

`tmux-agents migrate [--dry-run]` converts each store under its own lock: session records, message metadata and command records become JSON, mission files JSON and JSON Lines, and chain profiles move from `NAME.tsv` to `NAME.json`. Fields with invalid UTF-8 are converted lossily and listed; the original bytes stay in the backup. Each root's `chain_legacy` snapshot is also saved as the profile `legacy-<root id>`. A server whose records predate agent IDs is refused, untouched; run any tmux-agents command in that server first.

`TMUX_AGENTS_MIGRATE=1 ./install.sh` runs it after installing (`--dry-run` previews it). A `--home` sandbox converts only state inside its home.

### The Rust binary

These environment variables control how `install.sh` gets `tmux-agents-rs` when the checkout has no local build in `rust/target/release/`:

| Variable | Effect |
| --- | --- |
| `TMUX_AGENTS_RELEASE` | Release tag to fetch. Defaults to the exact `v*` tag of a release clone. A `--home` sandbox fetches only when it is set. A copy nested in another repository never takes that repository's tag. |
| `TMUX_AGENTS_RELEASE_URL` | Base URL of the release downloads. Defaults to this project's GitHub releases. `file://` URLs work, for tests. |
| `XDG_DATA_HOME` | The binary is kept in `XDG_DATA_HOME/tmux-agents-rs/<tag>/<target>/` (default `~/.local/share`). A sandbox ignores a value outside its home. |
| `CARGO` | cargo for the source build fallback (default `cargo`). |

The archive is `tmux-agents-rs-<tag>-<target>.tar.gz`, checked against the release's `SHA256SUMS`. A mismatch stops the installation before any write. If the download fails or the platform has no prebuilt binary, the installer runs `cargo build --release --locked` in `rust/`. Without cargo it prints how to get the binary and installs the rest. Linux binaries link against glibc; there is no musl build.

## Agent selection and manual delivery

### Choosing an agent

`tmux-agents start AGENT`, `tmux-spawn [AGENT]`, chain role settings and `tmux-agents chain-config` accept `claude`, `codex`, configured Codex profiles and executable basenames on PATH. A configured profile takes precedence over a same-named executable. Supply a command name, not a path or a shell command string. `start chain` retains its special meaning as the chain launcher.

Prefer `tmux-spawn --role ROLE` for chain helpers. A user-requested agent override can precede options. After `--role ROLE`, only `claude`, `codex` or configured profiles are recognized as agent selectors; other executable overrides must precede options. Inspect the printed resolution and any role-args warning. A leading single word is validated as an agent selector; use the existing options-first task form for a bare task instead. `tmux-agents start AGENT -- ...` and `tmux-spawn AGENT [options] -- ARGS...` pass explicit agent arguments through unchanged; spawn records them and restores them on resume. Other executables receive no injected initial prompt and no Claude/Codex flags, but still receive arguments after `--`. Validation by `chain-config` does not run the executable, and its role/value/source output is unchanged.

### Sending the first task

For an unknown executable, a task supplied to `tmux-spawn` is **not sent**. The existing spawn result explains the manual step. Keep the task text: once the new agent is visibly at its input prompt, the sender must resend the actual brief with `tmux-ask`, using the full assigned name. There is no automatic first-task delivery when the prompt appears.

See the [manual first-task recipe](../../guides/agents.md#sending-the-first-task).

Add `--from ME` for unmanaged Claude, unpinned Codex or an executable without identity pins. Agents already running when you upgrade to ID verification lose implicit identity until restarted. Use `tmux-agents start claude` or `tmux-agents start codex` to launch a managed client. Put the goal, paths and constraints directly in the body; add `--summary TEXT` for a large report to retain its full body and deliver a `tmux-read` pointer. Do not assume that the other agent can load an installed skill. The envelope supplies the sender, receiver and reply command; that agent needs shell access and permission to execute it. Unknown executables use explicit `--from` for replies and later commands.

Normal queue rules still apply after you send: `queued` means the message is retained, so do not send it again. That differs from a spawn task reported as not sent. Use `tmux-ask --pending` to inspect undelivered messages. Closing an unsupported conversation does not make it resumable; a new launch is a new conversation.

### Chains and waiting

Other executables may be selected for main, secondary or worker. A new chain with an unknown main receives **no initial chain prompt**; send the actual chain brief manually once that main is at its prompt. There is no agent-chain skill integration for these tools, and naming an executable does not teach it how to coordinate the chain. Main and secondary are particularly risky choices because delegation and coordination depend on that protocol. Supervise them; a known Claude/Codex coordinator with a manually instructed worker is easier to operate.

For an unknown secondary, the main must send the role and actual goal manually after the prompt is ready. With `--for`, the owner receives the introduction brief as usual and must send the worker its actual task when ready. Do not tell unknown agents to load an unavailable skill.

Waiting logic is unchanged: a live untracked child can leave a tracked parent working indefinitely. The status chip cannot prove that the unknown agent finished or needs permission. Inspect its pane and explicitly dismiss it when its work is complete. No new automatic completion or parent-wait behavior is implied by accepting its executable name.
