# M96 implementation plan: named chain profiles

Base for design: `origin/dev` at `86656a7`. The [decision](../decisions/2026-12-04-named-chain-profiles.md) records the user-approved behavior. The contracts below are implementation choices. The acceptance case is a main and a busy interface on profile A. After one switch to B, that same interface launches a B worker while its first worker and main continue on A.

The `bin/` files named below are the bash implementation at that base. The Rust binary replaced them at the [cutover](../decisions/2026-12-30-remove-old-implementations.md).

## Command contract

| Command | Result |
| --- | --- |
| `tmux-agents chain-profile save NAME FILE` | Validate and create or replace one complete definition. Accept `-` for stdin. Print its name on success. |
| `tmux-agents chain-profile list` / `show NAME` | Sorted names, one per line, or the canonical, round-trippable definition. Empty list succeeds. |
| `tmux-agents chain-profile delete NAME` | Remove the saved definition. Reject the configured default until the user clears it or selects another. A live chain keeps its frozen copy. |
| `tmux-agents start chain [DIR] --profile NAME` | Select and freeze NAME before creating the window. Preserve target, window name, root path handling, main resume, focus, stdout and exit contracts. |
| `tmux-agents chain-profile use NAME [--from MAIN]` | Resolve the caller with the existing identity rules. Require a live, named, parentless pane with explicit role main. A trusted agent must target itself. A human at a shell can explicitly name the target main. Print root ID, selected name and revision after publication. Works on an already-running legacy main with that role. |
| `tmux-agents chain-profile default` / `default set NAME` / `default clear` | Read the persistent default (empty stdout if unset), validate and select a default for future `start chain` invocations, or return to legacy resolution. Clear is idempotent. |

New verbs live under `chain-profile`. Keep existing `chain-config set` as the live tmux role-default setter. Plain executable launches, `start ROLE`, account mappings, custom project launchers and the legacy setter do not acquire a named default. Project launchers that delegate to `start chain` naturally use its default.

### Definition and validation

Use `${XDG_CONFIG_HOME:-$HOME/.config}/tmux-agents/chain-profiles/NAME.tsv` and a sibling `default` file inside that directory. Accept ASCII names matching `^[A-Za-z0-9][A-Za-z0-9._-]*$`, case-sensitive on lookup (check the stored spelling on case-insensitive filesystems and reject case-only collisions). Keep account names in the existing account namespace. No built-in profile or default is installed.

Each of seven lines has three literal tab-separated fields: canonical role, logical agent, argument words. An empty third field is an explicit empty argument list. Accept any role order on save, canonicalize `secondary` to `interface`, reject duplicates after canonicalizing, and emit the existing `CHAIN_ROLES` order. Restrict argument syntax to the current space-separated words with no shell evaluation. Accept the legacy whole-field `none` as empty. Keep each token literal (including quotes, dollar signs and braces). Reject extra fields, empty agents, unknown/missing roles and control bytes, including NUL, before passing text to bash. Parse with a byte-safe reader that preserves empty final fields. A final newline is optional on input. `show` always includes it. The empty display marker from `chain-config --args` is presentation only. For example, this file selects one account with a different model per role:

```sh
printf '%s\t%s\t%s\n' \
  main codex-2nd '--model gpt-6-astra -c model_reasoning_effort=medium' \
  designer codex-2nd '--model gpt-6.2-astra -c model_reasoning_effort=high' \
  interface codex-2nd '--model gpt-6.2-sol -c model_reasoning_effort=medium' \
  worker codex-2nd '--model gpt-6-astra -c model_reasoning_effort=high' \
  reviewer codex-2nd '--model gpt-6.2-astra -c model_reasoning_effort=high' \
  runner codex-2nd '--model gpt-6-luna -c model_reasoning_effort=low' \
  researcher codex-2nd '--model gpt-6.2-sol -c model_reasoning_effort=medium' > team.tsv
tmux-agents chain-profile save team team.tsv
tmux-agents start chain --profile team
```

Use the existing account/executable resolver when saving, setting the default, starting or switching. Validate the entire definition before any write, window or success output. `show` can export a structurally valid saved file even if an executable is now missing. Report role and cause on stderr. Validation checks local selection and argument structure. It makes no remote model call. Match `chain-config` outside tmux: use the calling environment and PATH, skip server options when TMUX is unset, and fail on an explicitly inaccessible socket.

For writes, use a single catalog lock (Perl core flock) around validation of catalog references and commit. Publish the complete file by same-directory tempfile, checked close and rename. A reader selecting the default should obtain the pointer and definition in one read transaction relative to CLI writers. Read-only commands must work with no catalog directory and create nothing. A selected default that is missing or invalid fails visibly before launch. Replacing a definition affects later selections and later defaulted launches.

### Resolution and launch

1. `start chain` uses explicit `--profile`, then the configured named default, then the existing resolver. With no named selection, retain current argument, environment, option and built-in behavior. In named mode load all seven agent/args pairs as a unit. Inherited role environment, tmux role options and instruction-file suggestions cannot fill or overwrite a named row. The chain prompt must identify a named selection as explicit.
2. Explicit launch role flags still win. If the flag selects the same agent, keep that row's args. If it selects a different agent, clear that row's args and warn, so Claude options cannot be passed to Codex. Other rows stay intact. Reject repeated `--profile` or role flags and missing values before window creation. A later `use NAME` selects exactly the saved definition, including when reselecting the same name after editing it.
3. Apply the selected main's args to the **actual main process** for named/defaulted launches. At the design base, `tmux-agents-start` exports `TMUX_AGENTS_CHAIN_MAIN_ARGS` but invokes the inner main with only the prompt. Keep profile argv and the chain brief separate through bootstrap. Expand Claude role `{name}` after the final pane name is known, retain adapter option/subcommand ordering on resume, deliver the resumed Claude brief through its existing ordered input path, and keep generic agents' argv free of an injected brief. Record only role/override argv, excluding the brief, hooks and identity pins. Leave the legacy unnamed launch path compatible.
4. A role spawn resolves from the effective owner's current chain (caller normally, resolved receiving owner for `--for`). Explicit agent and `-- ARGS` retain current precedence, including bare `--`, different-agent argument dropping, and the `--plain` inherited-agent behavior. A one-launch override never changes future role rows. Split targets only determine placement. Pass all fourteen resolved values, including explicit empty args and legacy `SECONDARY`, to the child and its Codex environment pins. Freeze the account mapping used to resolve the named rows with the runtime selection so an old interface can launch a newly selected account. Preserve the caller's normal account mapping for unrelated explicit or inherited agents.
5. The positional task parser in `tmux-spawn` currently consumes trailing arguments. M96 role args come from the resolved row. Tests of explicit passthrough supply the task on stdin and args after `--`. Keep the unrelated positional-parser change in a separate mission.

## Runtime data and lifecycle

Use the existing socket-scoped session records and stable agent IDs. The chain ID is the current top-level main's agent ID. No project/session/window name, conversation ID or new registry identifies a chain. Publish a named selection in **one** root record field `chain_active` via the existing locked `record_set` atomic rename. Encode one compact versioned value with the profile name, a fresh opaque revision, seven resolved rows with their sources, and the effective logical-account mapping needed by those rows. Use Perl core JSON/base64 for this single-line field. A revision identifies an application, so applying an edited profile with the same name remains observable. Concurrent switches are last publication wins. A spawn acquires one complete value after resolving the owner and before creating the child. It uses that copy for argv, forwarding, pins and reporting even if another switch finishes before the agent starts.

On named launch, resolve/validate once in the outer launcher, pass the frozen value through the existing bootstrap gate, and publish under the actual main's stable ID before invoking its agent. Handle publication failure with an error and cleanup of the new bootstrap pane/record, including propagation to the outer command if it would otherwise report a successful start. Preserve the legacy `--target` detached behavior and the outside-tmux attach path. A failed switch keeps the previous revision. No switch sends keys, respawns a process, loops over live panes to update their environments, or writes global tmux options.

On a new child record persist the owning `chain_root`, launch name/revision and actual launch args. Use existing `kind` and `cli_args` where available. Mark a known empty argv distinctly from missing historical data. Root launch metadata is independent of `chain_active`. Old interfaces need **no migration at switch time**. At spawn or status, walk the verified live ownership path to an explicit root main, checking stable IDs, parent relationships and cycles. A saved root ID, when present, must match. Use the root record only while that identity is live on this socket. Peer connections, matching names, stale parent pane IDs or an environment variable do not confer membership. A root record without `chain_active` uses legacy resolution. A malformed active field fails a new role launch before creating a pane.

An independent main or replacement in the same pane gets a fresh identity. Existing pre-upgrade chains can opt in with `use` after updating the CLI. Child resume retains its recorded kind, membership, conversation and saved argv unless the existing explicit-argv form replaces them. A resumed interface whose original root is still live reads that root for *its future children*. With the root gone, follow existing orphan/resume behavior without attaching to another root's selection. Historical root records can be kept under the existing record retention policy.

Keep `chain-config` output columns and standalone behavior. Add optional `--from NAME` for a live chain query. In a trusted chain pane, use its identity automatically. An unpinned caller can name itself explicitly. A named lookup reports the active future rows with source `profile:NAME` or `explicit` for a row overridden at launch. Preserve selected-role queries, alias normalization and hypothetical role flags. Retain the old resolver when there is no named active selection. To inspect the user default from a shell, use `chain-profile default` followed by `show NAME`.

In `status` for a named chain, show its root ID, active profile/revision and seven future rows. Separately list the live chain members with pane/name, role, actual logical agent, recorded role args and launch profile/revision. Use the existing bulk pane and record reads. `status PEER` retains peer access checks and shows that peer's actual launch details. For a historical record, show available fields and `unknown` for missing facts. Label argv as launch arguments, never as a verified current model. Keep existing legacy status sections usable. No change to chip/list polling or list-builder external command count.

## Work ownership and checks

Each worker starts from the designer commit on a separate worktree. Interface reserves the paths before dispatch and checks other dev missions' ownership. Shared file edits stay with the named owner. The interface serializes overlapping work with the incoming feature and rebases the integrated result onto the latest `origin/dev`.

| Owner | Files | Deliverable and tests |
| --- | --- | --- |
| Profile commands and catalog | New `bin/tmux-agents-chain-profile`, `bin/tmux_agents_config.py`, dispatcher/help in `bin/tmux-agents`, `integrations/{codex,claude}`, `tests/chain-config-set.sh`, `tests/skills.sh` | Catalog CLI, default pointer, validation, switch command calling the shared root publisher. Grant read verbs separately in agent integrations and preserve prompts for persistent changes. Exercise CRUD, strict shape, offline lookup, literal values, zero partial results and concurrent mutations. |
| Runtime and inspection | New `bin/tmux-agents-chain-profile.sh`, shared helpers in `bin/lib.sh` if needed, `bin/tmux-agents-chain-config`, `bin/tmux-agents-status`, `tests/chain-config.sh`, `tests/status.sh` | Own validation through the legacy resolver, encoding, scope and status. Use the same root check for use, spawn, query and status. Verify pre-upgrade membership, rename, missing actuals, unrelated peers and future/actual output. |
| Launch and propagation | `bin/tmux-agents-start`, `bin/tmux-agents-chain-resume.sh` if needed, `bin/tmux-spawn`, `tests/chain-snapshot.sh`, `tests/chain-resume.sh`, `tests/spawn-role.sh`, `tests/mission-dispatch.sh` | Route outer/inner launch, owned/resumed children, split/hidden windows and mission interfaces through the shared API. Move role resolution below caller/owner validation in the new-agent branch. Mission send already calls spawn for new interfaces and sends to existing ones. Exercise real entry points before considering a mission dispatcher change. |
| Documentation | Role configuration and lifecycle reference, mission guide where relevant, `skills/tmux-agents`, `skills/tmux-agents-roles`, `skills/agent-chain`, `CHANGELOG.md` | Explain save/use/default and diagnosing old versus future launches. Preserve the paired top-level READMEs if a quick-start change is necessary. Keep the design and decision paths stable. |

Shared API between owners: store reader takes an explicit name or the configured default and returns canonical rows plus the selected name as one read. The shell helper loads those rows into the existing `chain_ROLE`, `chain_ROLE_args`, `chain_ROLE_source` variables, freezes a single opaque value and publishes it by root ID. Its live lookup takes a verified **owner pane**, returns root ID and frozen value, and distinguishes legacy absence from invalid state. Spawn and status decode the same format. `bin/tmux-*` helpers use the installer's existing glob. Use the existing suites to keep CI shard ownership separate. Coordinate shared skill/changelog/index hunks with the other dev mission before integrating.

Use these call boundaries so the three code owners can work independently:

| Interface | Result |
| --- | --- |
| `python3 -S "$here/tmux_agents_config.py" profile select [NAME]` | First line is the selected name, followed by seven canonical TSV lines. With no name and no configured default return success with empty stdout. Invalid or missing named selection exits nonzero before output. |
| `chain_profile_select [NAME]` | Calls that reader once, applies parsed launch role flags, validates agents, fills existing role variables and sets `chain_profile_blob`. An empty blob means legacy resolution. Callers check the exit status before consuming values. |
| `chain_profile_publish ROOT_ID BLOB` | Atomically sets the one root record field. Use checks the caller's explicit main role and current ID before calling. The launcher supplies the ID it just allocated. |
| `chain_profile_lookup OWNER_PANE` | Fills `chain_profile_root` and `chain_profile_blob`. Empty blob on success means legacy. A nonempty blob also fills resolved role variables, selected name, revision and mapped accounts for forwarding. |

### Acceptance matrix

| Scenario | Observable result |
| --- | --- |
| Fresh named start, including no caller with `--target` | Inspect stub argv, account home and all fourteen environment values. The main gets its model/effort. Profile A wins over hostile inherited rows, same-name account and executable resolve as before, and stdout is exactly the pane ID plus newline. Verify fresh/resumed Claude, Codex profile and generic main. |
| Switch with work in flight | Capture main, interface and first worker agent IDs, PIDs and arguments. Switch A to B, dispatch again through the same mission interface, spawn a B worker from its stale A environment, then create a fresh B interface/continuation. Original PIDs/args persist. Check status for A actuals, B future rows and B actual worker. |
| Ownership isolation | Two chains in the same project/session, cross-window/split children, stale shared Codex environment, renamed interface and `--for` across chains. Only the receiving owner's chain governs new role children. A helper cannot switch by using its own identity. Reusing a pane/name after closing the root cannot revive its old selection. |
| Reopen and overrides | Resume an old interface/worker by saved ID. Verify its historical account/argv, explicit override and bare-argv clearing paths. Its new role children use the live root's revision. Check positional agent, bare/inherited spawn and empty role args without leaking overrides to grandchildren. |
| Mutations and races | Invalid name, malformed rows, bad role 7, vanished executable, invalid default and failed publication leave original bytes, role options, PIDs and window count intact. Replace/delete an active definition, confirm ongoing spawns use the frozen copy, explicitly reapply a replacement and observe a new revision. Interleave switches/saves and spawns with a controlled barrier. Every observed set of seven rows, revision, home and actual argv belongs wholly to A or B. |
| Compatibility | No default configured, explicit default set/clear against a temp catalog, original setter, legacy SECONDARY alias/options, environment-only launches, role-only queries, template expansion, main-resume order and old missing record fields. Confirm `use` never writes persistent defaults and `default set` never changes an active root. |

Every tmux case uses a private `tmux -L` socket, verified nonempty non-default socket path, stub Claude/Codex (plus generic executable), stub ready marker, temporary HOME/XDG state and config, and isolated account mappings. Prefer captured NUL-separated argv over prompt text. Wait for observable readiness or barrier events. Give every new workflow a failing case before implementation. Run affected suites via `/bin/bash tests/NAME.sh </dev/null`. Alongside the suites named above run `chain-target`, `start-outside`, `launcher`, `start-takeover`, `tracking`, `spawn-profile`, `spawn-agent-args`, `spawn-for`, `spawn-split`, `spawn-names`, `spawn-name-settings`, `resume-messages`, `members`, `sub-auto`, `settings`, `list-budget`, `list-scope`, `msg-waiting-ui`, `preview-header`, `skills`, `skill-links`, `install` and `install-guard`. Follow any additional file-triggered checks in the [testing rules](../agents/testing.md). Run `ci/static.sh` and `python3 ci/docs.py` on the integrated tip. Any install test uses a temporary `--home`.

The designer hands over only this plan and the decision. The implementing interface owns review, coordination with the other dev mission, final checks and its authorized fast-forward landing. Live user defaults, the installed checkout and release work are outside M96.
