# Agent support

Claude, Codex and configured Codex profiles have full integration today, with the existing adapter-specific differences such as Codex having no turn-start hook. Other agents have limited support: tmux can launch and manage their panes and transport messages, but successful autonomous work depends on the application accepting those messages and following the protocol.

## Choosing an agent

`tmux-agents start AGENT`, `tmux-spawn [AGENT]`, chain role settings and `tmux-agents chain-config` accept `claude`, `codex`, configured Codex profiles and executable basenames on PATH. A configured profile takes precedence over a same-named executable. Supply a command name, not a path or a shell command string. `start chain` retains its special meaning as the chain launcher.

Prefer `tmux-spawn --role ROLE` for chain helpers. A user-requested agent override can precede options. After `--role ROLE`, only `claude`, `codex` or configured profiles are recognized as agent selectors; other executable overrides must precede options. Inspect the printed resolution and any role-args warning. A leading single word is validated as an agent selector; use the existing options-first task form for a bare task instead. `tmux-agents start AGENT -- ...` and `tmux-spawn AGENT [options] -- ARGS...` pass explicit agent arguments through unchanged; spawn records them and restores them on resume. Other executables receive no injected initial prompt and no Claude/Codex flags, but still receive arguments after `--`. Validation by `chain-config` does not run the executable, and its role/value/source output is unchanged.

## Known agents

Rows come from contributors and record verified configurations for the tested CLI version. No configurations have been contributed yet; an entry here does not imply full adapter support.

| Agent | Model args | Effort args | Tested version |
| --- | --- | --- | --- |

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

For `tmux-ask` and `tmux-spawn`, choose one message source: positional text, stdin, or `--message-file`. Positional text plus non-empty stdin is an error; empty stdin is allowed, and an open idle pipe is not awaited. Stdin-only input must finish within two seconds; input is read before queue locks, whose acquisition times out after five seconds.

For an unknown executable, a task supplied to `tmux-spawn` is **not sent**. The existing spawn result explains the manual step. Keep the task text: once the new agent is visibly at its input prompt, the sender must resend the actual brief with `tmux-ask`, using the full assigned name. There is no automatic first-task delivery when the prompt appears.

For example, replace `my-agent`, `ME` and `PEER` with the executable, sender name and full name printed by spawn:

```sh
tmux-spawn my-agent --from ME --name review
```

Inspect its pane or preview to confirm the input prompt is ready. Then send the work:

Claude can send the brief with quoted heredoc stdin:

```sh
tmux-ask PEER <<'MSG'
Review the current diff in src/parser.
Report concrete findings and the checks you ran.
MSG
```

Codex passes one quoted multi-line positional argument:

```sh
tmux-ask PEER 'Review the current diff in src/parser.
Report concrete findings and the checks you ran.'
```

Add `--from ME` for unpinned Codex or an unknown executable whose identity is not pinned. Put the goal, paths and constraints directly in the body; add `--summary TEXT` for a large report to retain its full body and deliver a `tmux-read` pointer. Do not assume that the other agent can load an installed skill. The envelope supplies the sender, receiver and reply command; that agent needs shell access and permission to execute it. Unknown executables use explicit `--from` for replies and later commands.

Normal queue rules still apply after you send: `queued` means the message is retained, so do not send it again. That differs from a spawn task reported as not sent. Use `tmux-ask --pending` to inspect undelivered messages. Closing an unsupported conversation does not make it resumable; a new launch is a new conversation.

## Chains and waiting

Other executables may be selected for main, secondary or worker. A new chain with an unknown main receives **no initial chain prompt**; send the actual chain brief manually once that main is at its prompt. There is no agent-chain skill integration for these tools, and naming an executable does not teach it how to coordinate the chain. Main and secondary are particularly risky choices because delegation and coordination depend on that protocol. Supervise them; a known Claude/Codex coordinator with a manually instructed worker is easier to operate.

For an unknown secondary, the main must send the role and actual goal manually after the prompt is ready. With `--for`, the owner receives the introduction brief as usual and must send the worker its actual task when ready. Do not tell unknown agents to load an unavailable skill.

Waiting logic is unchanged: a live untracked child can leave a tracked parent working indefinitely. The status chip cannot prove that the unknown agent finished or needs permission. Inspect its pane and explicitly dismiss it when its work is complete. No new automatic completion or parent-wait behavior is implied by accepting its executable name.

## Contributing full support

PRs adding full support for more agents are welcome. Use [tmux-agents-contribute](../skills/tmux-agents-contribute/SKILL.md) to prepare a contribution from a clone or download and open a PR against `dev`. A full integration should document and test:

- Launch arguments, initial prompt handling and readiness behavior.
- Turn and permission hooks, or equivalent lifecycle events, including worked-time accounting.
- Safe identity pinning for the agent's tool processes.
- Conversation IDs, saved records and resume behavior.
- Scoped permission rules without broad bypasses.
- Skill installation or equivalent protocol integration, including chain roles.
- Message transport, queue/retry behavior and isolated stub regression tests, plus a real-client smoke-test report recording the tested version.

Publish adapter-specific limitations rather than assuming every client behaves like Claude or Codex. See [Configuration](configuration.md) for existing settings and the [guide](guide.md) for the shared commands.
