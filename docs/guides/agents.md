# Agent support

Claude, Codex and configured Codex profiles have full integration today, with the existing adapter-specific differences such as Codex having no turn-start hook. Your coding agent can configure other agents with the [tmux-agents-roles](../../skills/tmux-agents-roles/SKILL.md) skill. For these agents, tmux can launch and manage their panes and transport messages, but successful autonomous work depends on the application accepting those messages and following the protocol.

## Choosing an agent

Choose `claude`, `codex`, a configured Codex profile or an executable name on PATH. Prefer a configured role for chain helpers. See [launching a workspace](workspace.md) and [role settings](../reference/configuration/roles.md#chain-roles).

## Known agents

Claude and Codex have full integration. The rows below summarize existing adapter support; they are not a CLI-version compatibility matrix.

| Agent | Known to work | Adapter differences |
| --- | --- | --- |
| Claude | Launch and initial task delivery; connected messages; tracked helpers and saved conversation resume; installed skills and chain roles | Turn and tool hooks report activity and permission prompts. Helpers default to `--permission-mode auto`. |
| Codex, including configured profiles | Launch and initial task delivery; connected messages; tracked helpers and saved conversation resume; installed skills and chain roles; separate account homes | No turn-start hook; message delivery and progress reports start work. Helpers default to auto review. Resume requires a conversation ID recorded after a completed turn. |

More rows come from contributors. Include model and effort arguments and the tested CLI version when contributing a verified configuration; a contributed row alone does not imply full adapter support.

## Capabilities

| Capability | Claude/Codex and configured profiles | Other executables |
| --- | --- | --- |
| Start, hidden helpers, visible splits, membership and ownership/depth rules | Supported | Supported |
| Names, connect, peers, peek and explicit dismissal | Supported | Supported by exact name or pane ID |
| Type and `kind@window` connection shortcuts | Claude/Codex | Not supported |
| Requests, replies, notices, queue and retry | Integrated workflow | Transport only; application acceptance and protocol compliance are not guaranteed |
| Explicit sender identity with `--from NAME` | Supported | Supported |
| Automatic identity pinning | Existing adapter behavior | Not guaranteed |
| Initial spawn task or new-chain main prompt | Delivered by the launcher | Not sent; send the actual brief manually when ready |
| Automatic turn state, worked time and permission/needs-you detection | Existing hooks and reports | Not available; shown untracked with `-` and no worked time |
| Auto permission flags and scoped permission setup | Existing adapters and `sub_auto` | Not added; the application's own permissions apply |
| Conversation resume through `tmux-spawn` | Supported for resumable saved sub agents | Not supported |
| Installed skills and agent-chain integration | Supported | Not provided |

An executable on PATH is not necessarily an interactive coding agent. It must accept terminal input and have a way to run `tmux-ask` to participate in agent conversations. Message transport uses paste followed by Enter; this may not submit a prompt in every TUI. A successful send means tmux accepted the transport operation, not that the application accepted or executed the task.

## Sending the first task

For another executable, spawn does not send the brief. Wait until its input prompt is ready, then use its printed full name:

```sh
tmux-spawn my-agent --from ME --name review
# Once its prompt is ready, replace PEER with the printed name:
tmux-ask --from ME PEER 'Review src/parser and report findings and checks.'
```

Inspect the pane to confirm it accepted the message. Unknown agents need shell access to reply and do not receive the installed skills. Prefer a Claude/Codex coordinator; explicitly close an untracked helper when it finishes.

Details: [manual delivery and chain limitations](../reference/commands/installation.md#agent-selection-and-manual-delivery), [message input](../reference/commands/messages.md#standard-input).

## Contributing full support

PRs adding full support for more agents are welcome. Use [tmux-agents-contribute](../../skills/tmux-agents-contribute/SKILL.md) to prepare a contribution from a clone or download and open a PR against `dev`. A full integration should document and test:

- Launch arguments, initial prompt handling and readiness behavior.
- Turn and permission hooks, or equivalent lifecycle events, including worked-time accounting.
- Safe identity pinning for the agent's tool processes.
- Conversation IDs, saved records and resume behavior.
- Scoped permission rules without broad bypasses.
- Skill installation or equivalent protocol integration, including chain roles.
- Message transport, queue/retry behavior and isolated stub regression tests, plus a real-client smoke-test report recording the tested version.

Publish adapter-specific limitations rather than assuming every client behaves like Claude or Codex. See [Configuration](../reference/configuration/README.md) for existing settings and the [guide](../guide.md) for the shared commands.

## More than one Codex account

Configure existing homes with the [Codex profiles recipe](../reference/configuration/profiles.md#codex-profiles), then rerun the installer for their skills and rules. `tmux-agents start work` launches a tracked top-level agent; `tmux-spawn work "task"` launches a helper whose children inherit that profile. Optional [shell wrappers](../../integrations/sh/codex.sh) pin identity only.

## Check Codex command access

After a Codex CLI upgrade and before releases, run the local [Codex compatibility probe](../../ci/README.md#real-codex-compatibility-probe) against the configured homes and rules. By default, `ci/codex-probe.sh --profile codex-2nd` tests this checkout's `bin/`; use `--installed` after updating the installed copy. It starts a fresh `codex exec` session on a private tmux server and prints model results alongside independently checked command effects. Select the CLI with `--binary`, the model with `--model`, or the per-profile runtime with `--timeout`. This requires real Codex authentication and may need network access; it is not run in CI.

The probe uses `codex exec` (originator `codex_exec`). Agents launched by `tmux-spawn` use the interactive Codex TUI, whose available tool surface can differ; the probe does not cover TUI-specific behavior.
