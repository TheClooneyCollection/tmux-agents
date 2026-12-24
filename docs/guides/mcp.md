# MCP for Claude Code and Codex / MCP 配置

Run `tmux-agents mcp` with Python 3.9+ on PATH. The client starts one stdio process per session. It only responds to calls. There is no channel or automatic wake-up outside tmux.

确保 PATH 中有 Python 3.9 或更高版本。客户端为每个会话启动一个 `tmux-agents mcp` 标准输入输出进程。服务只响应调用，未启用频道，tmux 外的会话不会自动唤醒。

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

## Codex

Add this table to [Codex configuration](https://developers.openai.com/codex/mcp/) in `~/.codex/config.toml`. Verify the identity before sending, especially with a shared app server.

把下表加入 [Codex 配置](https://developers.openai.com/codex/mcp/) `~/.codex/config.toml`。发送前核对身份，尤其是多个会话共用 app server 时。

```toml
[mcp_servers.tmux-agents]
command = "tmux-agents"
args = ["mcp"]
env_vars = ["TMUX", "TMUX_PANE", "TMUX_AGENTS_NAME", "TMUX_AGENTS_MCP_PEERS", "XDG_STATE_HOME"]
```

## Messaging / 收发消息

1. Call `whoami`. If supplied, `TMUX_PANE` and `TMUX_AGENTS_NAME` must identify the same live entry. Check the returned name against your pane. Stop on a mismatch.
2. With both hints absent, call `register` with `{"name":"desk"}`. A live name is taken. To connect, set `TMUX_AGENTS_MCP_PEERS=main` in the registering server's environment before launch. Use space-separated live names. The default is isolated. Share the same `TMUX` socket and state home to reach panes, omitting `TMUX_PANE` only for a separate MCP-only client. Clients without `TMUX` share the separate `direct` namespace.
3. Call `send` with `{"from":"desk","to":"main","kind":"request","text":"Check the build"}`. Use `reply`, `notice` or `note` for answers, announcements or quiet notes. A pane receives normal terminal delivery or quiet notes. A pane without MCP cannot reply to an MCP-only sender.
4. Call `inbox` with `{}` to read, then with `{"ack":"m0123456789ab"}` using the returned ID to acknowledge. Reading leaves mail pending. Replying consumes one pending request from that peer. Re-register the same name after the old process exits to recover unread mail.

1. 调用 `whoami`。若提供了 `TMUX_PANE` 和 `TMUX_AGENTS_NAME`，两者必须指向同一在线身份。核对返回的名字和窗格名，不一致时停止发送。
2. 两项都未设置时，调用 `register` 并传入 `{"name":"desk"}`。不能占用在线名字。默认没有连接。启动前在注册方的服务进程环境中设置 `TMUX_AGENTS_MCP_PEERS=main`，多个在线名字用空格分隔。要联系窗格，请共用同一 `TMUX` 套接字和状态目录。仅在独立的纯 MCP 客户端中省略 `TMUX_PANE`。未设置 `TMUX` 的客户端共用独立的 `direct` 命名空间。
3. 调用 `send`，例如 `{"from":"desk","to":"main","kind":"request","text":"Check the build"}`。回复、通知、静默便签分别用 `reply`、`notice`、`note`。窗格沿用终端投递或静默便签。未配置 MCP 的窗格无法回复纯 MCP 发件人。
4. 调用 `inbox` 并传入 `{}` 读取，随后用返回的 ID 确认，例如 `{"ack":"m0123456789ab"}`。仅阅读会保留待收消息。回复会确认来自该对方的一条待处理请求。旧进程退出后用同名重新注册可取回未读邮件。
