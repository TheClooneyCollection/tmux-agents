# tmux-agents

[English](README.md) | 简体中文

让 Claude 和 Codex agent 在 tmux pane 中运行，随时查看、发消息，也能关闭后重开对话。

- **看见过程。** [实时预览子 agent](docs/guide.md#watch-and-navigate)，回答提示，或中途给它指示。
- **协同工作。** [连接 agent](docs/guide.md#connecting-agents)，跨 pane 或项目派任务、收回复。
- **随时继续。** 关闭助手后，可以[重开保存的对话](docs/guide.md#close-and-reopen)。

Claude 和 Codex 支持完整功能；其他 agent 提供[有限支持](docs/agents.md)。

## 截图

<p align="center">
  <img src="docs/message-request.png" width="49%" alt="Claude 发出的请求出现在 Codex 的 pane 里">
  <img src="docs/message-reply.png" width="49%" alt="Codex 的回复回到 Claude 的 pane">
</p>

<p align="center">Claude 请 Codex 做 review，回复作为一条新消息回来。</p>

<p align="center">
  <img src="docs/agent-list.png" width="49%" alt="agent 列表：子 agent 的状态、父 agent，以及选中项的实时预览">
  <img src="docs/popup.png" width="49%" alt="从列表里用 popup 打开一个隐藏的 Codex 子 agent">
</p>

<p align="center"><code>prefix + a</code> 列出你的子 agent，带实时预览。用 popup 打开一个，就能回答它或者给它指示。</p>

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

## 配置

见[设置与默认值](docs/configuration.md)，包括快捷键、chain 角色和 Codex 账号。

## 快速上手

在 tmux 的 shell 中运行：

```sh
tmux-agents start claude
```

对它说“开一个 Codex 子 agent 给 parser 加测试”。按 `prefix + a` 查看进度，Enter 打开其 pane，`prefix + d` 返回。说“tmux-agents quick start”可以让它带你走一遍。

## 常见使用场景

- **找人 review：** “连接 codex，让它 review 当前 diff”。见[连接 agent](docs/guide.md#connecting-agents)。
- **团队协作：** “start the chain”。main agent 和你对话，designer 和你制定计划，获批后 interface 派发 worker。见[启动 chain](docs/guide.md#starting-agents)。
- **项目命令：** `prefix + C-s` 选择或运行命令；`prefix + S` 打开 shell。见 [shell pane](docs/guide.md#shell-panes)。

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

agent 会替你运行消息和助手管理命令。每个命令都支持 `--help`；详见[命令参考](docs/guide.md#commands)。实现细节见 [DESIGN.md](DESIGN.md)。

## 许可证

MIT，见 [LICENSE](LICENSE)。
