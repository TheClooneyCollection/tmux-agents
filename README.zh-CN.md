<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/aurora-header-dark.png">
    <img src="docs/brand/aurora-header-light.png" alt="tmux-agents" width="640">
  </picture>
</p>

<p align="center"><b>让多个编程 agent 组成团队推进任务，每段对话都能在 tmux 中查看。</b></p>

<p align="center">
  <a href="https://github.com/TheClooneyCollection/tmux-agents/actions/workflows/ci.yml"><img src="https://github.com/TheClooneyCollection/tmux-agents/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="https://github.com/TheClooneyCollection/tmux-agents/releases/latest"><img src="https://img.shields.io/github/v/release/TheClooneyCollection/tmux-agents" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/TheClooneyCollection/tmux-agents" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/tmux-3.2%2B-1BB91F?logo=tmux&logoColor=white" alt="tmux 3.2+">
</p>

[English](README.md) | 简体中文

**目录：** [核心理念](#核心理念) · [截图](#截图) · [运行团队](#运行团队) · [安装](#安装) · [快速上手](#快速上手) · [配置](#配置) · [常见使用场景](#常见使用场景) · [快捷键](#快捷键) · [命令](#命令) · [参与贡献](#参与贡献)

- **带领团队。** 与 main agent 对话，由它协调[任务及其负责人](docs/guide.md#project-missions)，并按[角色配置](docs/guide.md#sub-agents)选用 worker、reviewer、runner 和 researcher。
- **掌握任务进展。** [实时看板](docs/guide.md#mission-board)展示每个任务标记的 agent、模型、状态和进度：`tmux-agents board --watch`。
- **随时介入。** [预览助手](docs/guide.md#watch-and-navigate)、回答提示，或[打开 agent 的 pane](docs/guide.md#opening-an-agent)给它指示。
- **接上之前的工作。** 查看[团队状态](docs/guide.md#status-and-resuming)、交换[静默进度便笺](docs/guide.md#how-messages-flow)，并[重开保存的对话](docs/guide.md#close-and-reopen)。

Claude 和 Codex 支持完整功能；其他 agent 提供[有限支持](docs/agents.md)。非常欢迎参与贡献，见[参与贡献](#参与贡献)。

## 核心理念

- **默认安静，随时可追溯。** [看板](docs/guide.md#mission-board)展示每个任务及其 agent 树；历史、已完成的任务和隐藏的 agent 都只需一个按键。
- **看得见，管得住。** 每个 agent 都在真实的 tmux pane 中，通过 [`prefix + a`](docs/guide.md#watch-and-navigate) 就能查看，随时打开、回答或调整方向。
- **运行成本低。** main agent 只负责高层协调，其余工作交给按任务选用合适模型的[角色 agent](docs/guide.md#sub-agents)，进度通过[静默便笺](docs/guide.md#how-messages-flow)传递，无需发送完整回复。
- **本地、纯文件。** 持久化状态保存在磁盘文件中，工具是运行在 tmux 之上的脚本：没有数据库，也无需单独管理服务。可选的网页看板只在你主动启用时监听端口。

## 截图

<p align="center">
  <img src="docs/mission-board.png" width="640" alt="任务看板：任务、带任务标记的 agent、模型、状态和最新进度">
</p>

<p align="center">在左侧 pane 与 main agent 对话，右侧 pane 的实时看板同步跟进团队的各项任务。</p>

<details>
<summary>更多截图：agent 之间的消息、agent 列表和网页看板</summary>

<p align="center">
  <img src="docs/message-request.png" width="360" alt="Claude 发出的请求出现在 Codex 的 pane 里">
  <img src="docs/message-reply.png" width="360" alt="Codex 的回复回到 Claude 的 pane">
</p>

<p align="center">Claude 请 Codex 做 review，回复作为一条新消息回来。</p>

<p align="center">
  <img src="docs/agent-list.png" width="360" alt="agent 列表：子 agent 的状态、父 agent，以及选中项的实时预览">
  <img src="docs/popup.png" width="360" alt="从列表里用 popup 打开一个隐藏的 Codex 子 agent">
</p>

<p align="center"><code>prefix + a</code> 列出你的子 agent 和隐藏成员，带实时预览；成员以 <code>member of</code> 标明所属 agent。用 popup 打开一个，就能回答它或者给它指示。</p>

<p align="center">
  <img src="docs/web-board.png" width="480" alt="桌面上的只读网页任务看板">
  <img src="docs/web-board-phone.png" width="180" alt="手机上的只读网页任务看板">
</p>

<p align="center">只读网页看板：桌面视图，以及通过 Tailscale 访问的手机视图。</p>

</details>

## 运行团队

启动团队，再打开看板：

```sh
tmux-agents start chain
tmux-agents board --watch
```

选择项目、Running 或 All projects；URL 会保留当前范围、布局和打开的任务详情，可分享链接，也可用浏览器前进／后退恢复。

网页看板提供 **List**（列表）、**Lanes**（状态分栏）和 **Timeline**（代理时间线），共用浅色／深色主题；代理以表情头像与简称展示；任务详情包含目标、Team 成员时间线筛选和可直接阅读的文档。

用 `mission add/set --doc PATH` 注册已有文档，用 `--worktree PATH` 指定工作树；两者均从当前目录解析路径。[任务指南](docs/guide.md#project-missions)说明路径存储和删除方式。网页文档无法打开时会解释原因，并提供返回任务详情的链接。

done agent 默认折叠。未完成的任务若所有 agent 都已 done，仍显示最近活动的 agent。在 watch 中按 `d`，或在网页勾选 **Show done agents** 即可全部展开。

在 watch 中按 `r`（或使用 `--running`）查看各项目正在推进的工作：working、needs-you、permission 和 message-waiting 状态的 agent，以及它们的祖先节点。任务仅在带任务标记的 agent 或 owner 树中有活动 agent 时显示；只有空闲 agent 的项目会隐藏。

在手机上查看只读看板（需要 Python 3）：

```sh
tmux-agents board --serve 8765
tailscale serve --bg http://127.0.0.1:8765
```

在第一条命令中加入 `--watch` 可同时打开终端看板；底部会显示服务地址，退出 watch 时也会停止服务器。在另一个终端运行第二条命令，然后用手机打开 Tailscale 输出的 HTTPS 地址。看板仅绑定 `127.0.0.1`（默认端口 `8765`）；tmux-agents 不会自行运行 Tailscale。详见[看板视图与历史](docs/guide.md#mission-board)和 [Tailscale Serve 文档](https://tailscale.com/docs/reference/tailscale-cli/serve)。

chain 就是你的团队：一个你直接对话的 main agent，加上它按角色派出的助手。

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/hero-w03-dark.png">
    <img src="docs/brand/hero-w03-light.png" width="480" alt="main agent 把工作派给三个助手 agent，并收到它们的回复">
  </picture>
  <br><sub><b>任务中控：一个 main 统筹，助手各司其职</b></sub>
</p>

## 安装

对 Claude Code 或 Codex 说：

> 按照 https://github.com/TheClooneyCollection/tmux-agents/blob/main/skills/tmux-agents-setup/SKILL.md 帮我安装 tmux-agents

### 手动安装

需要 tmux 3.2+ 和 bash；agent 列表和命令选择器还需要 fzf。

```sh
git clone https://github.com/TheClooneyCollection/tmux-agents.git
cd tmux-agents
./install.sh            # 先加 --dry-run 看看它会做什么
```

按照安装脚本打印的步骤配置 tmux、PATH 和 Claude 权限。详细步骤及 skills CLI 安装方式见[安装与升级](docs/guide.md#installation)。

### 如果 popup 打开很慢

让 agent “查一下 tmux-agents 为什么慢”，或按[性能指南](docs/performance.md)排查。

## 快速上手

在 tmux 中：

1. 运行 `tmux-agents start chain`，它会为团队打开一个新窗口，main agent 已在里面就绪。
2. 在另一个 pane 运行 `tmux-agents board --watch`，让实时看板一直开着。
3. 告诉 main 你的目标，例如“给 parser 加测试，并安排 review”，在看板上看它建立任务、派出助手。
4. 按 `prefix + a` 预览某个助手，或打开它给出指示。

用 `tmux-agents start main` 在当前 pane 启动配置的 main，或用 `tmux-agents start main -- --resume ID` 恢复 Claude 会话。按角色启动时使用配置的 agent 和参数，名称固定为 `<project>-<role>`；`--name NAME` 可覆盖名称，`-- ARGS` 可替换角色参数。要指定 agent，使用 `tmux-agents start AGENT --role ROLE`。

用 `tmux-agents chain-config --args` 查看配置的角色和模型参数。详见[启动方式](docs/guide.md#starting-agents)。

每天重开项目及其 main agent 时，运行 `tmux-agents main-sequence`，它会[自动保存窗口顺序与当前 main 对话](docs/guide.md#project-launchers)，恢复后在每个 main 旁边显示项目看板和 shell。运行 `tmux-agents main-sequence diff` 可只读对比保存的配置与当前会话组。

## 配置

见[设置与默认值](docs/configuration.md)，包括快捷键、chain 角色和 Codex 账号。

## 常见使用场景

- **带领团队：** “规划 parser 重写，并让 worker 补上测试”。main 会建立任务并交给助手，用 `tmux-agents board --watch` 跟进。见[项目任务](docs/guide.md#project-missions)。
- **找人 review：** “连接 codex，让它 review 当前 diff”。见[连接 agent](docs/guide.md#connecting-agents)。
- **重开项目工作区：** 按配置的顺序打开团队、shell 和命令窗口。见[项目启动器](docs/guide.md#project-launchers)。
- **跟进 CI：** `tmux-agents ci --watch` 汇总 GitHub Actions 结果。见[检查 CI](docs/guide.md#checking-ci)。
- **项目命令：** `prefix + C-s` 选择或运行命令；`prefix + S` 打开 shell。见 [shell pane](docs/guide.md#shell-panes)。

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/hero-s01-dark.png">
    <img src="docs/brand/hero-s01-light.png" width="360" alt="四个 agent 团队，各由一组 tmux pane 组成，彼此传递消息">
  </picture>
  <br><sub><b>agent 乱局：会话四散，消息乱飞</b></sub>
</p>

## 快捷键

| 按键 | 操作 |
| --- | --- |
| `prefix + a` | agent 列表，带实时预览 |
| `prefix + A` | 连接 pane |
| `prefix + C-s` | 选择或输入命令 |
| `prefix + S` | 打开 shell popup |
| `prefix + d` | 离开 popup，pane 继续运行；在列表中则关闭列表 |

列表里：`enter` 打开 agent，`ctrl-o` 跳到其 pane，`ctrl-x` 关闭它。更多操作见[导航](docs/guide.md#watch-and-navigate)和[状态标记](docs/guide.md#states-and-worked-time)。

## 命令

`tmux-ask` 和 `tmux-spawn` 的消息只选一种来源：位置参数、stdin 或 `--message-file`。位置参数与非空 stdin 同时提供会报错；空 stdin 可以使用，仍打开但尚无数据的管道不会导致等待。仅使用 stdin 时，输入必须在两秒内结束；输入在获取队列锁前读取，获取锁等待超过五秒会报错。见[任务说明传递](docs/agents.md#sending-the-first-task)。

agent 会替你运行消息和助手管理命令。每个命令都支持 `--help`；详见[命令参考](docs/guide.md#commands)。实现细节见 [DESIGN.md](DESIGN.md)。

## 参与贡献

`main` 是稳定分支，只推进到发布标签；唯一例外是由人类明确指定直接落到 `main` 的纯文档改动（README、skills、docs/）。这些改动通过 `git merge --ff-only` 落到 `main`，随后将 `dev` rebase 到 `main`。Agent 不得自行选择这条例外路径。开发在 `dev` 上进行；请从 `dev` 创建分支，并将 pull request 的目标设为 `dev`。

非常欢迎各种贡献：报告 bug、修正文档、新功能，或者[为其他 agent 提供完整支持](docs/agents.md#contributing-full-support)。

- 较大的改动请先开 issue 讨论，再提 PR。
- 测试规则见 [AGENTS.md](AGENTS.md)：测试在独立的 tmux socket 上用 stub agent 运行，不碰你自己的 tmux server，也不启动真实的 Claude 或 Codex 会话。
- 提 PR 前跑一遍测试：

```sh
for t in tests/*.sh; do /bin/bash "$t" </dev/null || echo "FAILED $t"; done
python3 ci/docs.py
```

- 提交信息使用 conventional commits，例如 `feat(scope): ...`、`fix(scope): ...` 或 `docs(scope): ...`。
- 修改 README 时，两种语言都要同步改；`ci/docs.py` 会检查两份是否一致。

## 许可证

MIT，见 [LICENSE](LICENSE)。
