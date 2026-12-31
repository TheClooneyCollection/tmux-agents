# Layout

## Top-level paths

| Path | What goes there |
| --- | --- |
| `rust/` | The `tmux-agents-rs` workspace; every command runs in it. See [DESIGN.md](../../DESIGN.md#code). |
| `bin/` | `sh` stubs that `exec` the binary, kept one release for links from older installs, and the `tmux-agents-rs` link to the checkout build. |
| `tmux/tmux-agents.conf` | Bindings and hooks. |
| `skills/` | Skills shared by Claude and Codex; see below. |
| `integrations/` | Per-tool glue. |
| `install.sh` | Installer. |
| `tests/` | Tests. |
| `ci/` | CI checks and release tooling. |

Keep each skill at `skills/<name>/SKILL.md` so `npx skills` finds it.

| Skill | For whom / what goes there |
| --- | --- |
| `tmux-agents` | Claude and Codex; its Codex sandbox section applies only to Codex. |
| `tmux-agents-setup` | Claude and Codex; installation and setup. |
| `tmux-agents-roles` | Claude and Codex; role configuration. |
| `tmux-agents-contribute` | Claude and Codex; contributions. |
| `tmux-agents-perf` | Claude and Codex; performance troubleshooting. |
| `agent-chain` | Claude and Codex; mission-based agent teams. |

## Documentation

| Path | For whom / what goes there |
| --- | --- |
| `README.md` | Users; short introduction. |
| `docs/guide.md` | Guide entry page. |
| `docs/guides/` | How-to guides, including `performance.md`. |
| `docs/reference/` | Specifications. |
| `docs/reference/configuration/README.md` | User settings and overrides. |
| `DESIGN.md` and `docs/design/` | How and why. |
| `docs/decisions/` | What the user decided. |

- Keep docs and skills in sync when behaviour changes.
- No em dashes.
- Keep the README short and move details to the guide.

**README.zh-CN.md must always match README.md.** Any change to README.md
updates README.zh-CN.md in the same commit: same sections in the same order,
same commands, links and code blocks, in natural Chinese rather than word for word.
See the parity rule in [AGENTS.md](../../AGENTS.md).
