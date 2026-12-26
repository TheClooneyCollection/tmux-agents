# Codex launch environment and shared daemon identity

**Design review at `cb57482`.** The [current design](environment.md#codex-runs-commands-in-a-shared-daemon) uses four Codex shell policy settings. The single-ID design below is an open proposal. No implementation or live validation of that proposal is included.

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

## Independent recommendation
