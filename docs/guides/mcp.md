# MCP for Claude Desktop, Claude Code and Codex / MCP 配置

> Experimental: tested with stub agents; behaviour may change.
> 实验性功能，仅用模拟代理测试过，行为可能变化。

Run `tmux-agents mcp` with Python 3.9+ on PATH. The client starts one stdio process per session. It only responds to calls. MCP-only sessions must poll for mail.

确保 PATH 中有 Python 3.9 或更高版本。客户端为每个会话启动一个 `tmux-agents mcp` 标准输入输出进程。服务只响应调用，纯 MCP 会话需轮询收件箱。

## Claude Desktop

Merge this entry into `claude_desktop_config.json` and restart Desktop. Replace the absolute command path, socket and peer name. Desktop has a short PATH, so include the directories containing tmux and Python. Get the socket inside the target session with `tmux display-message -p '#{socket_path}'`. Omit TMUX and the peer list for an isolated client.

将以下配置合并到 `claude_desktop_config.json` 后重启 Desktop。替换命令的绝对路径、套接字路径和对方名字。Desktop 的 PATH 较短，请包含 tmux 和 Python 所在的目录。在目标会话中运行 `tmux display-message -p '#{socket_path}'` 可查套接字路径。独立使用时可省略 TMUX 和连接名单。

```json
{
  "mcpServers": {
    "tmux-agents": {
      "command": "/Users/me/.local/bin/tmux-agents",
      "args": ["mcp"],
      "env": {
        "PATH": "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin",
        "TMUX": "/path/to/socket,0,0",
        "TMUX_AGENTS_MCP_PEERS": "main"
      }
    }
  }
}
```

Call `register` with `{"name":"desk"}` before notes, mail or writes. Desktop only pulls messages. Poll `inbox` for replies.

读便签、收发消息或写任务前，先调用 `register` 并传入 `{"name":"desk"}`。Desktop 只支持主动拉取，请轮询 `inbox` 查看回复。

## Claude Code

Use [Claude Code project scope](https://code.claude.com/docs/en/mcp) or merge the equivalent entry into `.mcp.json`.

使用 [Claude Code 项目配置](https://code.claude.com/docs/en/mcp)，或将下方等效条目合并到 `.mcp.json`。

```sh
claude mcp add --transport stdio --scope project tmux-agents -- tmux-agents mcp
```

```json
{
  "mcpServers": {
    "tmux-agents": { "type": "stdio", "command": "tmux-agents", "args": ["mcp"] }
  }
}
```

On first launch, review the folder trust prompt first. Claude Code then asks you to approve the new MCP server from `.mcp.json`. The default, **Continue without**, skips it. Review the command and approve the server if you trust it, then check `/mcp`.

首次启动时，先确认是否信任项目目录。Claude Code 随后会询问是否批准 `.mcp.json` 中的新 MCP 服务。默认选项 **Continue without** 会跳过该服务。核对命令，确认可信后批准，再用 `/mcp` 检查。

## Codex

Add this table to [Codex configuration](https://developers.openai.com/codex/mcp/) in `~/.codex/config.toml`. Verify the identity before sending, especially with a shared app server.

把下表加入 [Codex 配置](https://developers.openai.com/codex/mcp/) `~/.codex/config.toml`。发送前核对身份，尤其是多个会话共用 app server 时。

```toml
[mcp_servers.tmux-agents]
command = "tmux-agents"
args = ["mcp"]
env_vars = ["TMUX_AGENTS_NAME", "TMUX_AGENTS_SOCK", "TMUX_AGENTS_MCP_PEERS", "TMUX_AGENTS_MCP_DISPATCH", "XDG_STATE_HOME"]
```

Keep the exact `[mcp_servers.tmux-agents]` heading in your active Codex home `config.toml`. Managed launches and shell wrappers pin `TMUX`, `TMUX_PANE` and `TMUX_AGENTS_ID` directly in this server's env. On `untrusted_pane` check the heading and active home, then relaunch in a fresh pane.

在当前 Codex 主目录的 `config.toml` 中保留 `[mcp_servers.tmux-agents]` 表头。托管启动和 shell 包装器直接为该服务设置 `TMUX`、`TMUX_PANE` 和 `TMUX_AGENTS_ID`。遇到 `untrusted_pane` 时核对表头和主目录，再从新窗格启动。

Resolve the folder trust prompt interactively first. For headless runs that cannot answer tool prompts, set `default_tools_approval_mode = "approve"` under `[mcp_servers.tmux-agents]` only if you trust all enabled tools, including writes. To limit access, use [per-tool approval settings](https://developers.openai.com/codex/config-reference/) instead.

首次运行时先交互确认目录信任。无界面运行无法回应工具授权提示。仅在信任所有已启用工具（包括写操作）时，才在 `[mcp_servers.tmux-agents]` 下设置 `default_tools_approval_mode = "approve"`。如需限制权限，请[逐个配置工具授权](https://developers.openai.com/codex/config-reference/)。

## Board and missions / 看板与任务

The sh and fish wrappers pin the pane ID but do not assign an agent name. In an unnamed pane even `whoami` and `board` return `unnamed_pane`. Quit Codex and run `tmux-agents start codex` from the pane shell. MCP `register` is for separate clients outside the pane.

sh 和 fish 包装器会固定窗格 ID，但不会为 agent 命名。在未命名的窗格中，连 `whoami` 和 `board` 也会返回 `unnamed_pane`。请退出 Codex，在该窗格的 shell 中运行 `tmux-agents start codex`。MCP 的 `register` 仅供窗格外的独立客户端使用。

In a pane, the server checks `TMUX_AGENTS_ID` against the live pane on every call. With `TMUX_PANE` set, a missing or mismatched ID blocks even read-only calls. On `untrusted_pane`, check the active Codex home and table heading or Claude's ID forwarding, then relaunch in a fresh pane. A name alone cannot claim a pane. Outside tmux, a wrapper uses its registered name and Unix socket.

在窗格中，每次调用都会核对 `TMUX_AGENTS_ID` 与当前窗格身份。设置了 `TMUX_PANE` 时，ID 缺失或不匹配会导致只读调用也被拒绝。遇到 `untrusted_pane` 时，核对当前 Codex 主目录和表头，或检查 Claude 是否传递了 ID，再从新窗格启动。仅凭名字无法绑定窗格。tmux 外的包装器使用注册名和 Unix 套接字。

- With neither `TMUX_PANE` nor `TMUX_AGENTS_NAME` set, anonymous clients can call `board` with `{"project":"/path/to/repo","all":true}`, `mission` with `{"project":"/path/to/repo","id":"M1","log":5}` or `agent_status` with `{"name":"main"}`. All board and mission tools use the pane directory by default. Without a pane, supply a project directory on every call.
- A bound caller can preview its own or a connected peer's screen with `agent_status` and `lines` from 1 to 20. Zero skips the preview. Read `notes` with `{"since":"2h","keep_unread":true}` to preserve the cursor. By default reading marks notes read.
- Use `mission_add`, `mission_set`, `mission_log` and `mission_done` as the bound author. Review changes in the client approval prompt. Only set `TMUX_AGENTS_MCP_DISPATCH=1` before launch if you want `mission_send` to dispatch work, which can start panes and branches.

- 未设置 `TMUX_PANE` 和 `TMUX_AGENTS_NAME` 时，匿名客户端可用 `board` 查看看板、用 `mission` 查看任务和日志、用 `agent_status` 查看状态。参数示例见上文。看板和所有任务工具默认使用窗格当前目录。没有绑定窗格时，每次都要用 `project` 指定项目目录。
- 绑定身份后，`agent_status` 的 `lines` 设为 1 至 20 可预览自己或已连接对方的屏幕，设为 0 跳过预览。读取 `notes` 默认标记已读。传入 `{"since":"2h","keep_unread":true}` 可查看最近两小时的便签并保留未读状态。
- `mission_add`、`mission_set`、`mission_log` 和 `mission_done` 均以绑定身份写入，请在客户端确认操作。派发可能启动窗格并建立分支。如需启用 `mission_send`，启动服务前设置 `TMUX_AGENTS_MCP_DISPATCH=1`。

Only `whoami`, `board`, `mission` and `agent_status` are marked read-only. `notes` can mark notes read and `inbox` can acknowledge mail. On success, `mission_set`, `mission_log` and `mission_done` return a one-line confirmation in `text`, also available in `structuredContent` on supported clients.

只有 `whoami`、`board`、`mission` 和 `agent_status` 标为只读。`notes` 可将便签标为已读，`inbox` 可确认收件。`mission_set`、`mission_log` 和 `mission_done` 成功后会在 `text` 中返回一行确认信息，支持 `structuredContent` 的客户端也可从中读取同一信息。

## Messaging / 收发消息

1. Call `whoami`. If supplied, `TMUX_PANE` and `TMUX_AGENTS_NAME` must identify the same live entry. Check the returned name against your pane. Stop on a mismatch.
2. For a separate client, run `unset TMUX_AGENTS_NAME TMUX_PANE` before launching the server, then call `register` with `{"name":"desk"}`. A live name is taken. To connect, set `TMUX_AGENTS_MCP_PEERS=main` in the registering server's environment before launch. Use space-separated live names. The default is isolated. Share the same `TMUX` socket and state home to reach panes, omitting `TMUX_PANE` only for a separate MCP-only client. Clients without `TMUX` share the separate `direct` namespace.
3. Call `send` with `{"from":"desk","to":"main","kind":"request","text":"Check the build"}`. Use `reply`, `notice` or `note` for answers, announcements or quiet notes. A pane receives normal terminal delivery or quiet notes. A connected pane can send to the live mailbox by name or agent ID, for example `tmux-ask --from main --reply desk "Done"`.
4. Call `inbox` with `{}` to read, then with `{"ack":"m0123456789ab"}` using the returned ID to acknowledge. Reading leaves mail pending. Replying consumes one pending request from that peer. Re-register the same name after the old process exits to recover unread mail.

1. 调用 `whoami`。若提供了 `TMUX_PANE` 和 `TMUX_AGENTS_NAME`，两者必须指向同一在线身份。核对返回的名字和窗格名，不一致时停止发送。
2. 独立客户端启动服务前先执行 `unset TMUX_AGENTS_NAME TMUX_PANE`，再调用 `register` 并传入 `{"name":"desk"}`。不能占用在线名字。默认没有连接。启动前在注册方的服务进程环境中设置 `TMUX_AGENTS_MCP_PEERS=main`，多个在线名字用空格分隔。要联系窗格，请共用同一 `TMUX` 套接字和状态目录。仅在独立的纯 MCP 客户端中省略 `TMUX_PANE`。未设置 `TMUX` 的客户端共用独立的 `direct` 命名空间。
3. 调用 `send`，例如 `{"from":"desk","to":"main","kind":"request","text":"Check the build"}`。回复、通知、静默便签分别用 `reply`、`notice`、`note`。窗格沿用终端投递或静默便签。已连接的窗格可用名字或代理 ID 向在线邮箱发送消息，例如 `tmux-ask --from main --reply desk "Done"`。
4. 调用 `inbox` 并传入 `{}` 读取，随后用返回的 ID 确认，例如 `{"ack":"m0123456789ab"}`。仅阅读会保留待收消息。回复会确认来自该对方的一条待处理请求。旧进程退出后用同名重新注册可取回未读邮件。

## Run

> Experimental: tested with stub agents; behaviour may change.
> 实验性功能，仅用模拟代理测试过，行为可能变化。

Use `tmux-agents run AGENT [ARGS...]` in the foreground for push delivery. In two terminals outside tmux, start the first command before the second. Replace the executable names as needed.

在 tmux 外打开两个终端，依次运行下面两条命令。按需替换可执行文件名。`tmux-agents run AGENT [ARGS...]` 在前台运行，负责推送消息。

```sh
TMUX_AGENTS_NAME=desk tmux-agents run claude
TMUX_AGENTS_NAME=helper TMUX_AGENTS_MCP_PEERS=desk tmux-agents run codex
```

The default name is the executable basename. Set `TMUX_AGENTS_NAME` to a different name for a second instance of the same agent. The child inherits the registered name and socket. From helper, use `tmux-ask --from helper desk "Check the build"`. From desk, use `tmux-ask --reply helper "Passed"`. Wrapped recipients receive requests, replies and `--note` as terminal input. MCP send uses the same mailbox. Keep the agent at a trusted prompt.

默认名称取自可执行文件名。启动同一代理的第二个实例时，用 `TMUX_AGENTS_NAME` 指定不同的名字。子进程继承注册名和套接字路径。helper 可执行 `tmux-ask --from helper desk "Check the build"`，desk 可用 `tmux-ask --reply helper "Passed"` 回复。包装器会将请求、回复和 `--note` 送入终端。MCP send 共用同一邮箱。请确保当前是可信的输入提示。

Use `tmux-agents list` or `tmux-agents board` in the same namespace. Delivery waits for keyboard inactivity (`TMUX_ASK_IDLE_SECS`, default 8), then pastes and submits after `TMUX_ASK_ENTER_DELAY` seconds (default 0.5). Restart with the same name to recover pending mail. An interruption before acknowledgment can repeat a paste.

在同一命名空间运行 `tmux-agents list` 或 `tmux-agents board` 查看代理。键盘闲置 `TMUX_ASK_IDLE_SECS` 秒（默认 8）后粘贴，再等 `TMUX_ASK_ENTER_DELAY` 秒（默认 0.5）提交。同名重启可恢复待投递消息。确认前中断可能导致重复粘贴。

From helper, run `tmux-peek desk 40` for the last 40 logical lines or `tmux-agents status desk` for a five-row preview. The wrapper keeps 500 rows of scrollback in memory and joins soft wraps for peek. Resizing does not reflow existing text. Synchronized output can delay a preview by up to one second.

在 helper 中运行 `tmux-peek desk 40` 可查看最近 40 个逻辑行，运行 `tmux-agents status desk` 可预览末尾五行。包装器在内存中保留 500 行历史，peek 会拼接自动折行。调整窗口大小不会重排已有文本。同步输出期间，预览最多等待一秒。

The tmux picker includes wrappers across windows. Use `tmux-peers` to see configured connections from either side. For `claude` and `codex`, the wrapper estimates working or idle from visible spinner text. Custom prompts and UI changes can affect detection.

tmux 的选择器会在各窗口列出包装代理。连接双方都可以用 `tmux-peers` 查看已配置的连接。包装器根据屏幕上的忙碌提示判断 `claude` 和 `codex` 是否正在工作。自定义提示符或界面变化可能影响判断。

On each launch of an executable named `claude` or `codex`, the first paste waits for an empty prompt, including after restart. Dim suggestions are allowed. Resolve folder trust yourself. Later messages and custom executables use the idle check alone.

可执行文件名为 `claude` 或 `codex` 时，每次启动或重启后的首次粘贴都会等到提示符处没有输入。暗显的建议不算输入。请自行处理目录信任确认。后续消息和自定义可执行文件只检查键盘是否闲置。

## Attach

> Experimental: tested with stub agents; behaviour may change.
> 实验性功能，仅用模拟代理测试过，行为可能变化。

In another terminal under the same user and namespace, watch a trusted `run` session by name. You see the current screen (text, dim styling and cursor), then live terminal output. Press Ctrl-] to disconnect and leave the wrapper running.

用相同的用户和命名空间打开另一个终端，按名称旁观可信的 `run` 会话。先显示当前屏幕的文字、暗显样式和光标，再实时显示终端输出。按 Ctrl-] 断开连接，包装器会继续运行。

```sh
tmux-agents attach desk
tmux-agents attach --input desk
```

The first command is read-only. Only the newest `--input` connection can send keys and resize the session among attached clients. Earlier clients stay read-only even after it exits. Reconnect with `--input` to take control again. The original terminal can still type. Both keyboards delay mail delivery and wait for a paste and its Enter to finish.

第一条命令只读。连接的客户端中，只有最新的 `--input` 客户端能输入和调整窗口大小。它退出后，旧客户端仍然只读。要重新接管，请用 `--input` 再次连接。原终端仍可输入。两端按键都会推迟邮件投递，投递期间的按键会等到粘贴并回车后才转发。
