<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/aurora-header-dark.png">
    <img src="docs/brand/aurora-header-light.png" alt="tmux-agents" width="640">
  </picture>
</p>

<p align="center"><b>让编程 agent 组成团队推进任务，每段对话都触手可及，轻松跟进而不感到应接不暇。</b></p>

<p align="center">
  <a href="https://github.com/TheClooneyCollection/tmux-agents/actions/workflows/ci.yml"><img src="https://github.com/TheClooneyCollection/tmux-agents/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="https://github.com/TheClooneyCollection/tmux-agents/releases/latest"><img src="https://img.shields.io/github/v/release/TheClooneyCollection/tmux-agents" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/TheClooneyCollection/tmux-agents" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/tmux-3.2%2B-1BB91F?logo=tmux&logoColor=white" alt="tmux 3.2+">
</p>

[English](README.md) | 简体中文

<p align="center"><img src="docs/shots/main-driving-four-missions.png" width="640" alt="左侧 main 对话推进四项任务，右上方是任务看板，右下方是 shell"></p>

<p align="center">与 main agent 对话，同时在看板上跟进团队的任务。</p>

- **一段主对话，多个团队在幕后工作。** 把目标交给 main，由它协调任务和执行任务的助手。
- **每段对话都触手可及。** agent 都在真实的 tmux pane 中，按需预览、打开或给出指示，轻松跟进每段对话，不再应接不暇。
- **随时掌握进展。** 在看板上跟进工作，需要介入时就打开对应 agent 的 pane。
- **合适的任务交给合适的 agent。** 按角色配置 agent 和模型：让 Opus 做规划、Codex 写代码、Haiku 跟进 CI。
- **把成本花在刀刃上。** 简单任务交给低成本模型，各任务的 agent 在自己的 pane 中承担主要工作，让 main 的上下文保持精简。
- **保留在本地。** 工具是运行在 tmux 之上的单个二进制程序，持久化状态保存在普通文件中，也可以按需开启网页看板。

Claude 和 Codex 支持完整功能；你的编程 agent 可以通过 tmux-agents-roles 技能，轻松[配置对其他 agent 的支持](docs/guides/agents.md)。

## 安装

对你的编程 agent 说：

> 请按照 https://github.com/TheClooneyCollection/tmux-agents/blob/main/skills/tmux-agents-setup/SKILL.md 帮我安装 tmux-agents

想为各个角色选择 agent 和模型参数，可以请 agent 使用 [tmux-agents-roles](skills/tmux-agents-roles/SKILL.md) 技能。

### 手动安装

需要 tmux 3.2+；agent 列表与命令选择器还需要 fzf。安装器需要 bash；下载发布版二进制需要 curl，从源码构建需要 cargo。

```sh
git clone https://github.com/TheClooneyCollection/tmux-agents.git
cd tmux-agents
./install.sh            # --dry-run to see what it does first
```

所有命令都由同一个二进制 `tmux-agents-rs` 运行。在 release tag 上，安装器会下载适合你平台的预编译二进制，并校验它的 SHA-256；否则用 `cargo` 从源码构建，两者都不行时安装会停止。

按照安装器输出的步骤配置 tmux、PATH 和 Claude 权限。安装器也会安装 [shell 补全脚本和手册页](docs/guides/install.md#shell-completions-and-manual-page)。详细步骤和 skills CLI 安装方式见[安装与升级](docs/guides/install.md)。

## 快速上手

1. 在项目目录中运行 `tmux-agents start chain`，在当前 pane 启动 main agent；用 `--new-window` 打开独立团队窗口；如果尚未进入 tmux，它会创建或连接以项目命名的 session。
2. 在另一个 pane 运行 `tmux-agents board --watch`，实时查看当前项目正在进行的工作。按 `c` 查看完整项目（`--current-all`），按 `p` 返回。
3. 给 main 一个目标，例如“补充 parser 测试并安排 review”，看它在看板上创建任务、派出助手。
4. 按 `prefix + a` 预览助手，也可以打开它的 pane 给它指示。

sh 和 fish 包装器只固定 pane 的 ID，不给 agent 命名。在未命名的 pane 中，MCP 会返回 `unnamed_pane`。退出 `codex` 后，可以在同一 pane 的 shell 里运行 `tmux-agents start codex`。如果包装器分配的 ID 仍未命名且无人占用，新会话会获得新的 ID。

## 我的日常用法

### 一个 main，多项任务

我为每个项目保留一个 main agent，给它几个目标，比如补测试、review 改动和跟进 CI，让它协调多项任务。看板就放在对话旁边，谁在工作、谁需要我，一眼就能看到。

### 需要时就介入

看板让我掌握全局。按 prefix + a 可以实时预览各个助手；想回答问题或调整方向时，我就打开它的 pane。

<p align="center"><img src="docs/mission-board.png" width="640" alt="main agent 与实时任务看板并排显示"></p>

### 回到熟悉的工作区

我用 tmux-agents main-sequence 重新打开各个项目，接上 main 的对话、看板和 shell。工作过程中，窗口顺序和当前 main 对话会随时保存。

离开桌面后，我通过 Tailscale 在手机上打开只读网页看板，继续查看进展。我也会在 main 的 Claude 对话中运行 `/rc`，通过 Claude Code Remote Control 在手机上指挥团队。[设置手机看板](docs/guides/missions.md#phone-board)。

<p align="center"><img src="docs/web-board-phone.png" width="220" alt="在手机上查看任务进展"></p>

## 更多资料

以下三个命令处于实验阶段，仅用模拟代理测试过，行为可能变化。

- [用 `tmux-agents run AGENT [ARGS...]` 在 tmux 外接收推送、查看连接、屏幕和状态](docs/guides/mcp.md#run)。
- [用 `tmux-agents attach [--input] NAME` 旁观或接管运行中的代理](docs/guides/mcp.md#attach)。
- [MCP 配置](docs/guides/mcp.md)：适用于 Claude Desktop、Claude Code 和 Codex。

- [使用指南](docs/guide.md)：任务、消息、导航和命令。
- [配置](docs/reference/configuration/README.md)：快捷键、角色和 Codex 账号。
- Agent 支持：Claude 和 Codex 支持完整功能；你的编程 agent 可以通过 tmux-agents-roles 技能，轻松[配置对其他 agent 的支持](docs/guides/agents.md)。
- [性能](docs/guides/performance.md)：popup 打开慢时的排查方法。

## 参与贡献

`main` 是稳定分支。请从 `dev` 创建分支，并将 pull request 的目标设为 `dev`。

团队工具使用[项目基准分支](docs/reference/configuration/projects.md#project-base-branch)，默认为 `main`；本仓库在 `.tmux-agents.conf` 中设为 `dev`。

非常欢迎参与贡献：报告 bug、修正文档、添加功能，或为[其他 agent 实现完整支持](docs/guides/agents.md#contributing-full-support)。

- 较大的改动请先开 issue 讨论，再提交 PR。
- 阅读 [AGENTS.md](AGENTS.md) 中的测试规则：测试使用独立的 tmux socket 和 stub agent，不能使用你的 tmux server，也不能启动真实的 Claude 或 Codex 会话。
- 提交 PR 前先构建二进制，再运行 Rust 检查和测试：

```sh
(cd rust && cargo build --release)
/bin/bash ci/rust.sh
for t in tests/*.sh; do /bin/bash "$t" </dev/null || echo "FAILED $t"; done
python3 ci/docs.py
```

- 使用 conventional commits，例如 `feat(scope): ...`、`fix(scope): ...` 或 `docs(scope): ...`。
- README 的每次改动都要同步两个语言版本；`ci/docs.py` 会检查它们是否一致。

## 许可证

MIT，见 [LICENSE](LICENSE)。
