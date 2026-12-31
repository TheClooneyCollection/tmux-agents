---
name: tmux-agents-contribute
description: Prepare a tmux-agents contribution from a clone or download and open a pull request with approval. Use when the user wants to contribute a known-agent configuration, add a full agent adapter, or send a tmux-agents change upstream.
---

# Contributing to tmux-agents

## Prepare a development checkout

1. Inspect the source with `git rev-parse --show-toplevel`, `git status --short` and `git remote -v` when it is a Git checkout. Distinguish an installed checkout, a development clone with a writable remote, a clone without one, and a plain download. Preserve local changes. Develop in a separate clone or fork from the installed copy; never edit the installed checkout.
2. Run `gh auth status`. If authentication is missing, have the user complete `gh auth login` before fork/push/PR operations. For a download or installed checkout, choose a separate development directory and run `gh repo fork TheClooneyCollection/tmux-agents --clone` there. For an existing development clone without a writable remote, run `gh repo fork TheClooneyCollection/tmux-agents --remote` from that clone to add the fork remote. Reuse an existing writable remote when available; inspect remote URLs before choosing the push destination.
3. Ensure `upstream` refers to `https://github.com/TheClooneyCollection/tmux-agents.git`; add it if absent, and resolve a conflicting alias without overwriting another remote. Fetch `upstream`, then create a feature branch from `upstream/dev`. If a change already exists elsewhere, transfer only its intended diff onto this branch, preserving the original work.
4. Read the checkout's [README Contributing](../../README.md#contributing) and [AGENTS.md](../../AGENTS.md) before editing. Follow that checkout's rules and keep README changes in both languages. The branch and PR base are `dev`; `main` is the release branch.

## Choose the contribution

- **Known agents row (default).** Add only verified agent, model args, effort args and tested version to [Known agents](../../docs/guides/agents.md#known-agents). Record unsupported settings explicitly. Help/docs establish flag syntax; claim testing only for checks actually performed. A configuration row does not claim full integration.
- **Full adapter.** Treat this as a separate, larger code PR. Use the [full-support checklist](../../docs/guides/agents.md#contributing-full-support) for launch/prompt delivery, hooks, identity, resume, permissions, skills and message behavior. Discuss larger changes in an issue before the PR. Ask before real-client tests, stating what they verify and roughly how many turns they use; record the tested version and limitations.

## Validate and submit

1. Build the binary with `cargo build --release` in `rust/` and run `/bin/bash ci/rust.sh` (Rust changes follow the Rust section of AGENTS.md). Then run the repository suites with stub agents on their own tmux sockets, following AGENTS.md, plus `python3 ci/docs.py` and `ci/static.sh`. Use `</dev/null` for shell suites. Never test on the user's tmux server or run the installer against the real home; use `./install.sh --home DIR` for installer trials. Report failures and fix those caused by the change before submission.
2. Review the diff and make a conventional commit containing only the contribution's paths. Present the branch, checks and concrete diff to the user, then ask before pushing to the verified writable remote.
3. After the approved push, prepare the PR title and body with the behavior change, validation and limitations. Show them and ask before `gh pr create --base dev`. Target `TheClooneyCollection/tmux-agents` explicitly and select the fork branch as head when needed. Return the PR URL and any remaining checks.
