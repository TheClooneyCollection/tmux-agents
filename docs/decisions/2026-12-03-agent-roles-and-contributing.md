# Agent roles at setup, and contributing back

Date: 2026-12-03. Mission M72.

## Context

Users get the default agent per chain role silently and have no guided way to
change it later. Unsupported CLIs and new agents (for example Gemini) need
model/effort args worked out by hand, and users who only cloned or downloaded
the repo have no path to contribute what their agent figured out.

## Decision

1. **Setup step.** tmux-agents-setup gains a skippable configure item: show
   every role's default agent and args at once (`tmux-agents chain-config
   --args --sources`), ask "here are the defaults, any changes?", and let the
   user defer. Changes follow the roles skill.
2. **Roles skill.** A new `tmux-agents-roles` skill handles "help me set up my
   agent roles" and "set xyz agent for role abc", at setup or any time later.
   It applies changes with `chain-config set ROLE AGENT [-- ARGS]` on the
   user's request and persists the printed `set -g` lines to tmux.conf after
   the usual show-and-approve step.
3. **Unsupported CLI.** The agent reads that CLI's `--help` or docs, works out
   its model/effort args, configures it for this user with `chain-config set`,
   then asks whether to contribute it back.
4. **New agent support.** "Support" has two levels. Config level: an
   executable on PATH plus role args, done locally on the spot, never by
   editing the installed checkout. Full adapter: code (hooks, prompt delivery,
   identity, resume, permissions, skills) per docs/guides/agents.md "Contributing full
   support", built in a separate clone or fork and offered as a PR only if the
   user wants it.
5. **What gets contributed.** By default a row in a new "Known agents" table in
   docs/guides/agents.md (agent, model args, effort args, tested version). A full
   adapter is a separate, larger code PR.
6. **Contribute skill.** A new `tmux-agents-contribute` skill works from a
   plain download or a clone without a fork: fork with `gh repo fork`, branch
   from `dev`, follow README Contributing and AGENTS.md (tests on own socket,
   stub agents, `ci/docs.py`, bilingual README), and open the PR against
   `dev` (settled by README/AGENTS.md: main is release-only). It never pushes
   or opens a PR without the user's yes.
7. **Install.** install.sh links every `skills/*/SKILL.md` folder for Claude,
   as it already does for Codex, so new skills need no code change.

## Rollout

The whole change, including the install.sh glob, lands on main by explicit
user exception; dev picks it up by rebasing onto main.

## Rejected

- Roles as a section of the setup skill (user chose a separate skill).
- Contribution flow as a setup section.
- New chain-config command for listing roles: `chain-config --args --sources`
  already lists all seven.
- Editing the installed checkout to add agent support.
