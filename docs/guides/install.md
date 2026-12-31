# Install and update

For user-level skill installation, use the [skills CLI](https://skills.sh) below or `./install.sh` in the manual steps. After using the CLI, tell your agent "set up tmux-agents" to install the commands and configure tmux:

```sh
npx skills add TheClooneyCollection/tmux-agents -g
```

To list the available skills without installing them, add `--list`. This previews discovery only; `./install.sh --dry-run` previews the checkout installer.

### Manual installation

Needs tmux 3.2+; the installer needs bash, and curl for the release binary or cargo to build it. No command needs Python, Perl or awk. The agent list and command picker require `fzf`: install it with `brew install fzf` (macOS) or `apt install fzf` (Debian/Ubuntu). Plain shell mode and direct commands do not need fzf.

```sh
git clone https://github.com/TheClooneyCollection/tmux-agents.git
cd tmux-agents
./install.sh            # --dry-run to see what it does first
```

`install.sh`:

- links `tmux-agents-rs` and every `tmux-*` command it answers to into `~/.local/bin` (`BIN_DIR` to change); each command is a link to the binary
- links the `tmux-agents`, `tmux-agents-setup`, `tmux-agents-perf` and `agent-chain` skills into `~/.claude/skills/` and your Codex home
- copies the Codex rules (Codex skips symlinked `.rules` files)
- preserves real files and directories at link destinations unless `--force` backs them up as `DEST.bak.YYYYmmddHHMMSS` before linking
- on a release tag, downloads that release's prebuilt `tmux-agents-rs` for your platform (macOS arm64 or x86_64, Linux x86_64 or arm64) and checks it against the release's `SHA256SUMS`; see [the Rust binary](#the-rust-binary)
- removes links an older install made to the retired Bash, Python and awk files

Then add these to your own config (`install.sh` prints them with your paths). Or tell your agent "set up tmux-agents": it shows each change, asks once, backs up and applies it:

| | |
| --- | --- |
| **tmux** | `source-file ~/path/to/tmux-agents/tmux/tmux-agents.conf` in `~/.tmux.conf`, then reload |
| **PATH** | `~/.local/bin` |
| **Claude** | the `allow` rules from [`integrations/claude/settings.json`](../../integrations/claude/settings.json), into `~/.claude/settings.json` |
| **Codex (optional)** | identity-only wrapper: [`integrations/fish/functions/`](../../integrations/fish/functions) or [`integrations/sh/codex.sh`](../../integrations/sh/codex.sh) |

<details>
<summary>What each one is for</summary>

- **tmux:** `prefix + a` (agents), `prefix + A` (connect), `prefix + C-s` (command), `prefix + S` (shell), the sub agent chip, and hooks for border refresh, bell alerts and queued messages. If you linked the commands somewhere other than `~/.local/bin`, put `%hidden TMUX_AGENTS_BIN="/that/dir"` before the `source-file` line.
- **Claude:** agents can message, peek, spawn, report, rename themselves or descendants, and close their own sub agents without prompting. `tmux-connect` (without `--from`), `tmux-disconnect`, plain `tmux-dismiss` and plain `tmux-rename` stay yours and still prompt.
- **Codex:** use `tmux-agents start codex` (or a configured profile) for identity pins and turn tracking. The optional wrapper only pins identity when you type `codex` directly; it does not add tracking. Copy the fish functions into `~/.config/fish/functions/`, or `source` the sh file from `~/.bashrc` / `~/.zshrc`. Launch hooks are passed per process; no global Claude or Codex hook configuration is changed.
- **Optional:** tell your agents to use `tmux-spawn` for every sub agent, in `CLAUDE.md` / `AGENTS.md`. The skill explains how.

</details>

Update the actual installed checkout: on a branch, use `git pull --ff-only`; for a detached/tag install, use `git fetch --tags` and `git checkout <new-tag>` with your chosen tag. Then re-run `./install.sh` there to refresh rules and rebuild skill links. The installer does not migrate skills CLI copies (`~/.agents/skills/`) or their lock metadata; CLI copies and checkout links can coexist and diverge.

## The Rust binary

Every command runs in this binary. On a release tag, `install.sh` keeps the binary in `~/.local/share/tmux-agents-rs/<tag>/<target>/` (`XDG_DATA_HOME` to change), so a rerun needs no network.

- A local build in `rust/target/release/` wins and is linked instead.
- A checksum mismatch stops the installation before anything is written.
- Without network or a prebuilt binary for your platform, it runs `cargo build --release` in `rust/` when `cargo` is on `PATH`. Otherwise it says how to get the binary and stops before linking anything.
- A `--home` sandbox fetches only when `TMUX_AGENTS_RELEASE=<tag>` is set.
- Until you rerun `install.sh` after a pull, the old command links reach small `bin/` stubs that run the `tmux-agents-rs` linked beside them. The stubs go in the next release.
- `TMUX_AGENTS_RELEASE_URL` changes where the downloads come from.

## Convert the state files

`tmux-agents migrate` converts the state and config files to the 4.0 formats (JSON records and metadata, JSON Lines logs, JSON chain profiles). Nothing converts them unless you ask: `install.sh` runs it only with `TMUX_AGENTS_MIGRATE=1`.

- `tmux-agents migrate --dry-run` prints what would change and writes nothing.
- It copies every file it converts into `~/.local/state/tmux-agents/.pre-migrate-<time>/` and checks the copies before it rewrites anything. The report goes in that directory too.
- It writes `state-version` last. Only then do the commands write the new formats; until then they keep writing the old ones.
- A second run changes nothing. A run that stopped partway resumes into the same backup.
- Messages still in the old `/tmp` queue are listed and copied into the backup, never moved; `tmux-ask` delivers them as before.
- tmux-agents 3.0.x cannot read converted files. To go back, restore the files from the backup and delete `state-version`.
- A state from a newer release makes every command stop with one line saying which release to install.

Details: [the migrate command](../reference/commands/installation.md#converting-the-state).

## Try a sandbox install

Run `./install.sh --home /tmp/tmux-agents-home` to try the installer in a separate home; add `--dry-run` to preview.

Details: [installer guards and account discovery](../reference/commands/installation.md#installation).

### Shell completions and manual page

The installer generates scripts for Bash, Zsh, Fish, PowerShell and Elvish
under `$XDG_DATA_HOME/tmux-agents-rs/completions/` and links the manual at
`$XDG_DATA_HOME/man/man1/tmux-agents.1`. The data directory defaults to
`~/.local/share`. Release archives include the same scripts in `completions/`
and the page as `tmux-agents.1`.

For Bash, add the following line to your shell profile. For Zsh, use
`.zsh` in place of `.bash` and source it after `compinit`.

```sh
source "${XDG_DATA_HOME:-$HOME/.local/share}/tmux-agents-rs/completions/tmux-agents.bash"
```

Run `man tmux-agents` or, if the directory is outside your manual search path,
`man "${XDG_DATA_HOME:-$HOME/.local/share}/man/man1/tmux-agents.1"`.
To generate your own copies, run `tmux-agents generate completion SHELL`
(`bash`, `zsh`, `fish`, `powershell` or `elvish`) or `tmux-agents generate man`.
Both write to stdout.

The completion script covers the top-level commands and options registered
with clap. Use `tmux-agents COMMAND --help` for each command's full syntax.
