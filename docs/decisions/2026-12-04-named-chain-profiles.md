# Named chain configuration profiles

## Context

The current launcher can forward seven role choices and their arguments through an environment snapshot. Repeating fourteen environment assignments on each dispatch is error-prone. An interface launched yesterday still has yesterday's environment when it starts a worker today.

## Decision

Let the user start a chain with `tmux-agents start chain --profile NAME`. Each named profile supplies an agent and arguments for all seven roles. A role can select a configured Codex account by its existing name. The chain profile has its own namespace and lifetime.

Let the user explicitly switch a running chain's selection. The next role launch by its main or any existing interface uses the selection. Agents already running keep their conversations, accounts, launch arguments and work. A different main configuration takes effect when a main is launched. Status distinguishes the settings used to launch live agents from the settings selected for future launches.

Changing the default for subsequent chains requires a separate explicit action. Saving, selecting and switching profiles leave other chains and their defaults alone. Existing launch commands, role settings, account mappings and saved agent resumes continue to work.

## Why

The user needs to move future work to a different account or model without interrupting work in progress. Rewriting global role options would affect unrelated chains. Updating only main's environment would miss work dispatched by an existing interface.

The command and storage contracts for implementation are in the [M96 plan](../design/m96-chain-profiles.md).
