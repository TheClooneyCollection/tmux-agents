# Author only

Steps for the repo's author; contributors skip them.

- After `dev` moves, update the user's own checkout at `~/Source/Projects/tmux-agents` on local `dev`: fetch, then use `git merge --ff-only origin/dev`, or `git reset --hard origin/dev` after a rebase. Proceed only after checking there are no tracked changes and no local commits missing from `origin/dev` (compare patch equivalence after a rebase); preserve all untracked files, and ask otherwise.

- Install every change for the user to test as soon as it is committed and its local checks pass. Don't wait for review, landing, CI or a release: fetch the commit (branch or `dev`) into the installed copy, check it out detached and rerun `install.sh`. Rebase finished work onto `dev` right away; testing and releasing are separate. Preview installs leave the refreshed Codex rules in `~` uncommitted. Release only when the user says release, and a release must not move the installed copy back to its tag while newer work is installed.
- After each release, read the "tmux-agents install" section of `~/AGENTS.md` and follow every step it lists, including the blog timeline entry. Read the file itself: Claude loads it as an ancestor instruction file, but Codex in this repo never does, and its steps change. Don't copy them here. Updating the installed copy is yours. The dotfiles rules commit and the blog timeline entry change other projects: hand each to that project's agent (`tmux-connect --list`), per the cross-project rule.

## Local Rust preview

From the checkout root, build the optional binary and install into a fresh sandbox:

```sh
(cd rust && cargo build --release)
preview="$(mktemp -d)"
./install.sh --home "$preview"
```

The installer links `rust/target/release/tmux-agents-rs` beside the commands
when it is executable. It never runs Cargo. Keep the checkout and build in
place while using the preview. The link alone does not enable any Rust units.
