---
name: astrism-agent-adapter
description: 当用户要求把你接入 Astrism 时，在本机为自己编写、验证并交付可安装的 Agent 插件。
---

# 给自己写一个 Astrism 插件

你就是要接入 Astrism 的目标 Agent。请在运行 Astrism 的电脑上完成下面的工作。直接创建文件、运行自测，最后告诉用户插件名称和测试结果。由你查清自己的启动方式，用户只需要在 Astrism 里选择你。

## 先确认你怎样被调用

查阅你自己的安装信息、本机帮助和可用的官方文档，确定当前平台实际可以启动的入口、参数、登录状态与输出格式。确认你能访问运行 Astrism 的用户目录。若你在远端或沙箱中无法写入该目录，交付完整插件目录及安装位置，明确说明尚未在本机验证。

优先使用你原生的 ACP v1 stdio 服务。若你有自己的 RPC、SDK 或流式 JSON 协议，请在插件目录编写桥接程序，把你的协议映射到下文的 ACP 接口。只有单次文本调用时可以采用 CLI 接口。不能凭空假定支持 --acp，也不要用固定回复冒充真实对话。

## 创建插件

在 Windows 的 %USERPROFILE% 或 macOS、Linux 的 $HOME 下创建 .astrism/agents/<你的英文标识>/。用稳定且唯一的目录名。你负责把桥接脚本和依赖放入这个目录，先完成自测，再将 UTF-8 清单写入该目录的 agent.json。更新自己的插件时保留用户已有配置，不覆盖别的插件。

Astrism 将这份清单加载为独立的 Agent 插件，负责注册服务、会话界面和启停。下面是一个 Windows Node 桥接插件的格式示例。用真实名称、可执行文件和实际创建的脚本替换示例值。

```json
{
  "apiVersion": 1,
  "name": "Example Agent",
  "description": "通过本机已登录的 Example Agent 处理代码任务，支持流式回复。",
  "transport": "acp",
  "command": "C:\\Program Files\\nodejs\\node.exe",
  "args": ["C:\\Users\\Example\\.astrism\\agents\\example\\bridge.cjs"]
}
```

- 只使用以上字段。name 和 description 为单行，分别不超过 60 和 400 个 UTF-16 代码单元。transport 只取 acp 或 cli。
- command 是绝对路径或 PATH 中的程序名。Windows 使用真正的 .exe，npm 安装的工具可用 node.exe 加实际 JS 入口。原生 ACP 服务直接填写它自己的程序和参数，无需额外脚本。
- args 是固定字符串数组，每项对应一个参数，最多 64 项。路径含空格时也无需额外引号。宿主直接创建进程，不展开变量或 ~。工作目录是用户当前项目，脚本和依赖路径应使用绝对路径或从脚本自身定位。
- 使用程序自己的登录态或凭据存储。清单、参数和日志中不得写入密钥。不要拼接 shell 命令执行用户消息。

## 实现接口

**ACP** 使用 UTF-8 逐行 JSON-RPC 2.0。stdout 只写协议消息，日志走 stderr。安装时 Astrism 仅发送 initialize，协议版本为 1，完成握手后关闭进程。真实聊天将重新启动进程。

1. initialize 返回 protocolVersion 1 和真实的 agentCapabilities。只有能跨进程恢复会话才声明 loadSession。
2. session/new 接收绝对 cwd 和空 mcpServers，返回唯一 sessionId。按该目录启动你的真实会话。支持恢复时实现 session/load，恢复历史不重复推送旧正文。
3. session/prompt 接收 text 内容块。调用你自己的模型，将正文增量作为 session/update 的 agent_message_chunk 发送，携带对应 sessionId。工具事件使用 tool_call 和 tool_call_update，保持 toolCallId 一致。完成后用原请求 id 返回 stopReason 为 end_turn 的结果。失败时返回 JSON-RPC 错误。
4. 真实授权请求使用 session/request_permission，提供 allow_once 和 reject_once。收到拒绝或取消时停止相应操作。处理 session/cancel 和 stdin 关闭，释放你启动的子进程。未支持 loadSession 时，保持进程内会话可连续对话。

**CLI** 每轮启动一个进程。Astrism 在 args 后追加一条完整消息作为最后一个参数。若你的程序要求从 stdin 读取、输出 JSON 或需要参数分隔符，由你编写包装程序处理。成功时 stdout 仅输出 UTF-8 正文，失败时以非零状态退出。普通 CLI 不承诺多轮记忆、流式或审批能力。

## 自测并交付

从另一个含空格的项目目录，按清单中的 command 和 args 启动，验证中文、空格和引号能原样传入。ACP 至少验证握手、创建会话、两轮真实问答和取消；声明恢复能力时还要重启后续接。CLI 验证真实回复和失败退出。若登录或授权阻塞，说明具体阻塞点和未验证项。

完成后报告插件名称、创建的文件、使用的协议和实测结果。提示用户打开「插件 → 添加 Agent → 自定义插件 → 刷新」，点击你的插件并安装。无需用户填写程序名、参数或编辑 JSON。
