# Codex launch environment and shared daemon identity

## Adopted design (2026-12-26)

Keep the socket, pane and account map. Replace the boolean with a verified ID as recorded in the [decision](../decisions/2026-12-26-shared-codex.md). Claude exports its own ID. Both direct wrappers obtain a stable ID before launching Codex. Older clients need `--from ME` or a restart. No legacy trust window or thread binding was added.

[Wrapper tests](../../tests/pane-pins.sh) exercise reuse, recycled panes and leaked markers. [Launch tests](../../tests/launcher.sh) replay policy over a foreign environment and check nested Claude identity. These are stub checks. The live observations below leave shared-daemon policy isolation unresolved.

## Original investigation

**Design review at `cb57482`.** The [launch design](environment.md#codex-runs-commands-in-a-shared-daemon) uses four Codex shell policy settings. The single-ID design below is an open proposal. No implementation or live validation of that proposal is included.

## The problem

Codex clients using the same home can share an app-server. A shell command can inherit the server's starting environment, even if a different client issued it. A server started outside tmux may lack a pane entirely. Three incidents motivated the original protections.

- A child sent a message as its parent and got a connection error.
- An independent agent accepted the name shown by an unpinned peer query and contacted another project under that identity.
- An inherited depth let a child spawn beyond the configured limit.

The Python registry and mailbox can route a message once the caller is known. A valid entry for the wrong pane still resolves to the wrong agent. The first command needs enough information to choose the caller before any turn-end event.

## How the workarounds evolved

| Commit | Problem and response |
| --- | --- |
| `2872ff5` | An inherited pane could misidentify a sender. Explicit `--from` and addressed messages gave callers a label to use for replies. |
| `6ffe0f3` | Spawned Codex commands could inherit the parent's server, pane and depth. The launcher pinned those values and a trust marker through shell policy. |
| `bb8c4b1`, `dab09c9` | Permission and completion events needed a destination independent of the reporting shell. Claude hooks carried a pane and Codex used notify. |
| `73dea88` | A daemon's account could differ from the caller's. The launcher passed the Codex kind for subsequent spawns. |
| `d10de75`, `5bff1c7`, `13f95f0` | Direct launches bypassed spawn. Wrappers supplied identity, peers warned about unpinned output, and automatic naming relied on a trusted pane. |
| `dd1e255` | Top-level starts needed the same protection and tracking as children. The common builder supplied pins and hooks, including an agent ID for Codex completion without a message header. |
| `03e9daf`, `b4bedd3` | Separate chains could borrow role choices, arguments or profile mappings. Launchers forwarded settings and encoded shell policy strings with Perl. Empty arguments and omitted arguments have different meanings. |
| `31587ed`, `6ad7ecf` | Returning to a shell could leave agent identity or account settings behind. Launchers saved the original environment and stripped parent markers at the outside-tmux boundary. |
| `85e1a8f` | A child could select the server's account. Spawn prefers the recorded caller kind and clears inherited `CODEX_HOME` for plain Codex. |
| `4f39ee4` | Managed commands could use recorded depth, kind and role preferences. The builder moved encoding to Python, checked for failure and cleared inherited `CLAUDECODE`. |
| `eb1b36a`, `cb57482` | A managed TUI could seed a shared server with trusted markers. The launcher clears them before exec, handles missing snapshots and erases stale Codex preferences on Claude launch. The follow-up disambiguated a shell variable for static analysis. |

## Current design and findings

The launcher supplies `-c shell_environment_policy.set.KEY=VALUE` for the following four keys. The first three select a trusted caller. The fourth selects the account mapping used by later commands.

| Item | Why it existed | Finding at the reviewed revision |
| --- | --- | --- |
| `TMUX` | Choose the server before looking up a pane. | Keep. Pane identifiers can repeat across sockets. Raw tmux and helpers both use this value. |
| `TMUX_PANE` | Select the current pane even when the server started elsewhere. | Keep. The pane's `@agent_id` leads to the stable session record. It also supports implicit senders and pane-aware shell tools. |
| `TMUX_AGENTS_PINNED=1` | Distinguish deliberate selection from a plausible inherited pane. | Keep in command policy only. The TUI clears it, depth and kind so an unwrapped caller can still supply its own verified `--from`. |
| `TMUX_AGENTS_CODEX_HOMES` | Isolate profile mappings while allowing a one-command remap. | Keep. A record-only restore overwrote a legitimate same-profile remap in the chain snapshot test. |
| Depth and kind | Protect the spawn limit and inherit the correct account. | Remove managed pins. Use the caller's session record. A pinned child with a parent marker and missing depth fails closed. Legacy records lacking both fall back to the environment. |
| Chain roles and arguments | Prevent one chain from borrowing another's settings. | Remove managed pins. Restore fixed keys from `codex_preferences`. A pinned Codex with a valid ID and no snapshot clears those keys. Inline role variables are replaced, so use explicit role flags. Named profiles still resolve through the chain root. |
| Profile selection and shell restoration | Keep the chosen home during the launch and the original environment on return. | Keep profile selection, plain-spawn home clearing, snapshot and restore, and outside-launch marker stripping. |
| Perl policy encoder | Preserve quoted paths and Unicode. | Replace with checked Python encoding in the Codex branch. An encoding failure stops launch. |
| Direct sh and fish wrappers, peer warnings | Direct invocation may have no tracked record. | Keep server, pane, trust and kind in those wrappers. Unpinned callers need a verified name. |
| Claude and Codex callbacks | Route events even before a peer message or after a rename. | Keep Claude's explicit `--pane` and Codex notify's `--agent-id`. Clear the parent Claude marker on entry and any old Codex snapshot when reusing a record for Claude. |

## Proposal under evaluation: one agent ID

Pin only `TMUX_AGENTS_ID` in Codex's per-session shell policy. A helper would locate the stable record, read its socket path and pane, and query `tmux -S SOCKET` for the live binding. It would check the pane ID, `@agent_id`, process identity and liveness before trusting the record. It would use the recorded home mapping, depth, kind and role snapshot. Invalid, stale and ambiguous bindings would need explicit failure handling.

**Can two clients supply different IDs to one daemon?** A process export alone cannot do this. If the daemon inherits the first client's ID, every subsequent client without an override can appear to be that first client. The proposed ID would have to be absent from the TUI's inherited baseline. Each managed client would need to supply its own policy when starting or resuming a thread, and the daemon would need to apply that policy to each command. An unwrapped client must receive no trusted ID. The four-pin design also depends on correct policy selection.

The installed Codex CLI 0.179.0 accepts dotted TOML overrides and marks `-c` deprecated. Its generated [app-server protocol](https://developers.openai.com/codex/app-server) schemas expose a `config` object on `thread/start` and `thread/resume`. The [configuration reference](https://developers.openai.com/codex/config-reference) describes shell policy injection and subsequent include filtering. A read-only observation found the trust marker in a command and absent from the app-server process. Existing logs associated multiple threads with one process identifier. These observations support the possibility of per-thread overrides. They do not demonstrate distinct policy values on alternating commands from two clients of the same daemon. That remains the key live question.

A command's `CODEX_THREAD_ID` matched its rollout metadata. The current launcher learns a new conversation ID through turn-end notify, too late to route its first command. Multiple agents can share a directory. Process ancestry can lead to the same server. Neither establishes the requesting thread's tmux identity.

### Open questions

- **Record discovery.** The [registry](../../bin/tmux_agents_core.py) selects a directory using the socket basename and stores a tmux address containing the pane. Session IDs are allocated within a server scope. Storing the full socket in the record solves connection only after finding that record. What indexes IDs across servers and state roots? How should duplicate IDs, stale entries, socket recreation and resumed panes be handled?
- **Raw tmux.** A helper can use `-S` or reconstruct the environment for its children. It cannot change a separate command's shell. Without `TMUX`, raw tmux normally selects the default socket. An inherited foreign value can select another server. Even on the same server, implicit targeting may select a different pane. Is this acceptable for direct commands, especially on named sockets?
- **Direct wrappers.** The sh and fish wrappers can run in unnamed panes before registration. Should they allocate and clean up records, keep their existing policy, or require explicit identity? What happens to automatic naming and profile lookup?
- **Claude.** Claude's own process could pass the stable ID to the same lookup routine. It already has a local pane and explicit hook targets. How would a common path preserve its role environment, nested launches, hook timing and returned shells without leaking the ID to a Codex daemon?
- **Spoofing.** A live pane and PID check can detect stale bindings. A caller that substitutes another live agent's public ID can still select a record that passes those checks. Today's pane and trust variables can also be set inline. Neither scheme authenticates a caller against deliberate same-user substitution. What independent binding would be required if that is part of the threat model?
- **Account overrides.** A foreign daemon map and an explicit inline remap can present identical values to a helper. Always restoring the snapshot loses the override. Always trusting the environment loses isolation. How would a single-ID launch distinguish them while preserving existing per-call behavior?

## Validation boundary

The branch's offline suites used stub agents and private sockets. [Launcher tests](../../tests/launcher.sh) replay policy arguments over a foreign environment, exercise implicit identity, recorded kind, role queries and spawn, and reject depth bypass. They also check the TUI environment, unwrapped `--from`, missing preferences, Claude reuse and nested launches. [Chain snapshots](../../tests/chain-snapshot.sh) cover account remapping and role arguments. [Outside starts](../../tests/start-outside.sh), [split launches](../../tests/spawn-split.sh) and [returned shells](../../tests/sub-exit-env.sh) cover launch boundaries. The affected suites, static checks, type checks and documentation checks passed during the branch work.

The stubs apply the policy themselves. They cannot establish how a real shared daemon selects policy. Historical incident reports and local metadata observations are separate from branch validation. The live re-check at `cb57482` never ran. No single-ID implementation was validated. A live comparison would need to establish that clients actually share the same server, then compare first commands, interleaved commands, resumes and an unwrapped caller.

## Live test (2026-12-26, Codex CLI 0.179.0)

**Result: the premise did not hold, so the per-thread question is still open.** Two managed Codex clients (`tmux-agents start codex -- -c model_reasoning_effort=low`) and one unwrapped client (`command codex -c model_reasoning_effort=low`) were started in three windows on the default `CODEX_HOME`. No command was run in any of them.

- Each client was its own `codex` process (three distinct PIDs). Each had its own children (`node_repl`, `node`). No separate `codex app-server` process appeared for them. The only `app-server` processes belonged to the desktop app, which is another client with its own parent.
- `~/.codex/app-server-daemon/daemon.pid` named a PID from days earlier that was no longer running. `codex app-server daemon version` failed with no control socket, and no `codex-daemon` socket directory existed.
- `codex --help` describes `--no-daemon` as "Run without the shared background server, even if it is already running". So the TUI uses a shared server only when one is running, and nothing starts it by default here.

Conclusion: on this machine a plain TUI start does not create or join a shared daemon, so commands inherit the environment of their own TUI process. The old incidents most likely came from a daemon started earlier (the desktop app or `codex app-server daemon start`). The per-thread question needs a run where the daemon is started first (`codex app-server daemon start`) and the clients attach to it. That was outside the approved test, so it was not run.

### Second attempt (2026-12-26, daemon started first)

**Result: still no attach.** With a shared daemon confirmed running, the clients still did not use it, so the per-thread question remains unanswered and the daemon cannot be the cause of identity drift on this setup.

- `codex app-server daemon start` started PID 66944 (`codex app-server --remote-control --listen unix://`, parent 1, from the managed 0.180.0 package) plus an updater loop, PID 67040. Confirmed by `daemon.pid`, `ps`, and `codex app-server daemon version` (`status: running`, `appServerVersion` 0.180.0, `cliVersion` 0.179.0, socket `~/.codex/app-server-control/app-server-control.sock`).
- Two managed clients (`tmux-agents start codex -- -c model_reasoning_effort=low`, PIDs 86459 and 86480) and one unwrapped `command codex -c model_reasoning_effort=low` (PID 72780) were started in three windows. Each is its own `codex` process with its own `node_repl` and `node` children. The daemon had no children at any point.
- One command in the unwrapped client (the only one run; `ps` was blocked by the sandbox) printed `CODEX_THREAD_ID`, and its helper `codex-code-mode` appeared under PID 72780, not under the daemon. Commands therefore run in the TUI's own process tree, so they inherit the TUI environment and cannot be affected by a daemon's environment. Per the brief the interleaved, resume and `/new` cases were not run.
- The daemon was stopped by PID and all test windows were closed. No test `app-server` remained; the two left are the desktop app's.

Notes for the design: the TUI's internal client is an in-process app-server (socketpairs), and a plain TUI does not use the control socket even when the daemon is running. The shared-daemon incidents in the history table came from clients that did attach (the desktop app or `remote-control`, which the daemon runs with), not from the CLI TUI.

### Daemon history (Part A)

- The repo has no commit that turned the daemon off. The only flag is Codex's own `--no-daemon` ("run without the shared background server, even if it is already running"). Git history only records the daemon as a hazard: `6ffe0f3` and `5b7c3e3` (2026-09-30) describe a shared per-`CODEX_HOME` app-server keeping the starting pane's environment, found when a sub agent ran as its parent. `5bff1c7` and later added the pins.
- `~/.codex/config.toml` and `~/.codex-2nd/config.toml` have no daemon or app-server setting. `~/.codex/app-server-daemon/settings.json` only sets `remoteControlEnabled`.
- Daemon logs: `daemon.stderr.log.previous` shows repeated `thread-store conflict: thread ... already has an active writer` and `Failed to create session` on 2026-12-20 19:34 (several threads, seconds apart), plus 401 token expiry and connection errors. The last daemon before this test was PID 99200, started 2026-12-23 02:42 and gone since. The updater log shows scheduled 0.180.0 fetches until 2026-12-24 16:42. Nothing there says it was turned off on purpose: it most likely stopped on its own or with a reboot, and was not restarted. The likely trigger for "Codex/tmux problems" is the active-writer conflict when more than one client opened the same thread.

## Independent recommendation

Written from a separate read of the branch at `5e8e44b`, the installed Codex CLI 0.179.0 help and its generated protocol schema. Nothing here was run against a real agent.

**The pin count is the wrong axis.** On a shared daemon a command sees three things: the daemon's starting environment, the thread's own `shell_environment_policy`, and the `CODEX_THREAD_ID` Codex sets itself. Four pins and one pin both ride on the second. If the daemon applies policy per thread, both work. If it does not, both fail the same way. The single-ID proposal therefore adds no safety on the daemon. It only moves three values into lookups, and it loses the socket that the lookup itself needs.

### What each source can do

| Source | Works on a shared daemon? | Notes |
| --- | --- | --- |
| Process ancestry, tty | No | Commands descend from the daemon, not the TUI. They have no pane tty. |
| Working directory | No | Several agents share one directory. |
| Per-command env from the client | No | `command/exec` accepts `env`, but only for commands a client issues. Model tool calls take the thread policy. The TUI has no flag for it. |
| A PATH shim or helper handshake | No | The helper runs in the same command environment and learns nothing new. The per-agent socket checks the user, not the agent. A handshake secret would itself have to be pinned. |
| Explicit `--from` | Label only | Useful for unwrapped callers. It proves nothing. |
| Thread policy pins | Yes, if policy is per thread | `thread/start`, `thread/resume` and `thread/fork` carry a `config` object. Live behaviour with two clients is unproven. |
| `CODEX_THREAD_ID` | Yes | Set by Codex per thread, so a foreign baseline cannot supply the right one. It needs a thread-to-agent binding, and a new thread is unknown until bound. |
| `sessionStart` hook from session flags | Maybe | The schema lists the event and a `sessionFlags` source. Hooks need persisted trust or a bypass flag, and the payload is not documented locally. It also arrives through per-thread config. |
| Thread `environments` | Not now | Selects an exec-server per thread. The related features are under development, and one exec-server per agent gives up the shared daemon. |
| `codex --no-daemon` | Sidesteps the problem | The process environment becomes the identity, as with Claude. Cost and feature loss are unknown. |
| `codex queue --thread` | Delivery only | A mailbox keyed by thread can deliver to a thread. It cannot say who sent a command. |

### Recommendation

Keep the per-thread policy as the bootstrap. Change what the trust pin says: replace `TMUX_AGENTS_PINNED=1` with `TMUX_AGENTS_ID`, and verify it instead of believing it.

- **Pins.** `TMUX` and `TMUX_PANE` stay as the locator. State roots are chosen by socket name, pane IDs repeat across servers, and raw tmux needs both. `TMUX_AGENTS_ID` replaces the boolean marker. `TMUX_AGENTS_CODEX_HOMES` stays until per-call remapping has an explicit flag, because an inline value and a foreign baseline look the same without a pin.
- **Verification.** A caller is trusted when the pane at `TMUX_PANE` on `TMUX` carries an `@agent_id` equal to `TMUX_AGENTS_ID`. This is the lookup helpers already make. It catches a recycled pane, a pane reused by another agent, and a marker leaked into a daemon without its ID. A bare `1` catches none of these.
- **Thread cross-check.** Record `CODEX_THREAD_ID` on the agent's record at its first verified command and again at notify, which already carries the agent ID and thread ID. A later command whose ID matches but whose thread does not loses its implicit sender and is told to pass `--from`. This turns a silent wrong identity into a visible failure. New threads in one TUI and Codex's own sub-threads will also mismatch, so treat this step as conditional on the live test.
- **Everything else from the record.** Depth, kind and role preferences already come from the record on this branch. Keep that.
- **Claude.** Export the same `TMUX_AGENTS_ID` in Claude's process and run the same verification. It replaces `CLAUDECODE` as the trust signal, which only says that some Claude is running. Strip the ID wherever the marker is stripped today: before the Codex TUI starts, at outside launches and in returned shells. Claude needs no thread check.
- **Direct wrappers.** Keep accepting the old marker for one deprecation window. Later the wrappers can allocate a pane ID before launch.

**Spoofing.** Any same-user process can set these values inline or read the records. Agent IDs are public. No scheme here authenticates against that, and a secret token would be readable too. The aim is failing closed on accidents: inherited, stale or recycled values. Say so in the decision record and do not build authentication.

### Proposed next steps before the decision

1. Run the live comparison first. It needs the user's approval because it uses real agents. Two managed clients and one unwrapped client on one confirmed daemon PID. Print `TMUX_PANE`, the trust pin and `CODEX_THREAD_ID` from first, interleaved and resumed commands, then after a new thread in the same TUI.
2. If policy is per thread, add the ID pin and verification behind the existing `trusted_pane` check. Extend the launcher tests with a recycled pane and a marker without an ID.
3. Decide the thread cross-check from what step 1 shows about new threads and sub-threads.
4. Add an explicit homes override flag, then drop that pin. Three pins remain: socket, pane and ID.
5. If policy is not per thread, no pin design is safe. Evaluate `--no-daemon` for managed launches and a `sessionStart` binding before any further pin work.
