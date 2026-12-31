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
  "args": ["C:\\Users\\Example\\.astrism\\agents\\example\\bridge.cjs"],
  "models": [
    { "id": "example-pro", "label": "Example Pro", "sub": "默认", "thinking": ["low", "high"] },
    { "id": "example-fast", "label": "Example Fast", "thinking": [] }
  ],
  "permissions": [
    { "value": "default", "label": "默认模式", "hint": "每次工具操作请求确认", "danger": false },
    { "value": "yolo", "label": "完全自动", "hint": "不再请求确认", "danger": true, "confirmMessage": "确认允许 Example Agent 自动执行所有操作？" }
  ]
}
```

- 必填字段为 `apiVersion`(=1)、`name`、`description`、`transport`、`command`。未知顶层字段不会导致校验失败（可放自定义元数据）。name 和 description 为非空单行，分别不超过 60 和 400 个 UTF-16 代码单元，不得含控制字符。transport 只取 `acp` 或 `cli`。
- 可选 `models` 声明静态模型目录。**ACP 自定义插件不会通过运行时探测会话来自动补全模型目录**：声明了 `models` 下拉才显示这些模型；不提供静态目录时请**省略 `models` 字段**（不要写 `[]`，空数组会在安装和目录读取时报错）。
  - 只要出现 `models` 就必须是非空数组，元素为非空 `id` 字符串或对象 `{"id":"...","label":"...","sub":"...","thinking":["low","high"]}`。`id` 不得为空、不得重复；`label`、`sub` 若给出必须是字符串；`thinking` 若给出必须是字符串数组（不支持思考档位时给 `[]`，元素为非空字符串）。
  - 声明的 `id` 和 `thinking` 值必须与 ACP 会话 `configOptions` 中实际提供的选项值一致。`thinking` 缺省时模型详情里不限制档位。
- 可选 `permissions` 声明权限模式下拉，元素为 `{"value":"default","label":"默认模式","hint":"说明","danger":false}`（`value` 和 `label` 必须是非空字符串；高风险项设 `danger:true` 并附 `confirmMessage` 提示文案）。`value` 会**原样作为 ACP 的 mode ID** 传给会话（例如 `default`、`acceptEdits`、`auto`、`dontAsk`、`yolo`），必须是你 ACP 服务真实支持的 mode ID，不要写只有 UI 认识而 ACP 不认识的别名。留空数组或不提供则不展示自定义权限下拉；保留值 `inherit`、`standard` 会被忽略不传入 ACP。
- 可选 `transcripts` 声明 Agent 自己落盘的会话转录存储，让 Astrism 侧边栏历史与重开后的面板对话能读取历史消息：`{"format":"claude","root":"~/.qoder-cn/projects"}`。
  - 目前 `format` 仅支持 `"claude"`（Claude 风格 JSONL：每行含 `type:"user"|"assistant"`、`sessionId`、`cwd`、`timestamp` 和 `message.content` 数组），且该对象**只允许 `format` 和 `root` 两个字段**（多写字段会校验报错）。格式不匹配时不要声明。
  - `root` 必须是绝对路径或以 `~/` 开头的用户目录路径（如 `~/.qoder-cn/projects`），转录文件按 `<root>/<项目目录>/<sessionId>.jsonl` 存放（文件名须等于 sessionId，程序内 `sessionId` 字段一致）。未声明 `transcripts` 时不会扫描该目录；续聊仍需你的 ACP 服务支持 `session/load`（握手时 `loadSession: true`）。
- command 是绝对路径或 PATH 中的程序名。Windows 使用真正的 .exe，npm 安装的工具可用 node.exe 加实际 JS 入口。原生 ACP 服务直接填写它自己的程序和参数，无需额外脚本。
- args 是固定字符串数组，每项对应一个参数，最多 64 项（单项不超过 4096 字符且不含 NUL）。路径含空格时也无需额外引号。宿主直接创建进程，不展开变量或 ~。工作目录是用户当前项目，脚本和依赖路径应使用绝对路径或从脚本自身定位。
- 使用程序自己的登录态或凭据存储。清单、参数和日志中不得写入密钥。不要拼接 shell 命令执行用户消息。

## 实现接口

**ACP** 使用 UTF-8 逐行 JSON-RPC 2.0。stdout 只写协议消息，日志走 stderr。安装时 Astrism 仅发送 initialize（protocolVersion=1）完成握手后关闭进程；模型目录来自清单 `models`，安装探测不会替你发现模型。真实聊天将重新启动进程（或 attach 到 Herdr 保活 Relay）。

1. `initialize` 返回 `protocolVersion: 1` 和真实的 `agentCapabilities`。只有能跨进程恢复会话才声明 `loadSession`。若支持 HTTP MCP 工具桥，声明 `mcpCapabilities.http: true`。
2. `session/new` 接收绝对 `cwd` 和 `mcpServers`（当你的 `mcpCapabilities.http == true` 时可能非空，包含 Astrism 的 MCP 桥服务，需能正常挂载；否则为空数组），返回唯一 `sessionId`。按该目录启动你的真实会话。支持恢复时实现 `session/load`（恢复时校验返回的 `sessionId` 与请求一致），恢复历史不重复推送旧正文。
3. **模型、思考档位与权限模式的配置项（ACP `configOptions` 契约）**：
   - `session/new`（及 `session/load`）返回结果的 `configOptions` 数组中，用 `{"type":"select","id":"...","category":"model","currentValue":"...","options":[{"value":"...","name":"..."}]}` 公布模型选择；思考档位用 `category: "thought_level"`（或 `id: "reasoning_effort"`）；权限模式可用 `category: "mode"` 的 `configOptions`，或用 `modes` 里的 `currentModeId` 和 `availableModes`。
   - 每次收到 `session/set_config_option`（参数 `{sessionId, configId, value}`，`configId` 就是你该选项的 `id`，`value` 是选中的选项值）时，真实切换后端模型/档位，并在响应里返回**更新后的完整 `configOptions`**（`currentValue` 等于刚设置的 `value`）。Astrism 会核对该 `currentValue`，不一致即报错。
   - **失败关闭（无兜底、无静默跳过）**：如果用户选中了 `models` / `permissions` 里的值或会话指定了思考档位，而你的 `configOptions` 没有对应 `category`、选项值匹配不到（模型支持精确值或唯一后缀匹配，思考档位需精确匹配），或设置后 `currentValue` 不等于目标值，Astrism 会**直接报错且不发送消息（`未发送消息`）**。权限模式优先走 `category: "mode"` 的 `configOptions`，没有时尝试 `session/set_mode`（须在 `modes.availableModes` 中且响应/通知确认 `currentModeId` 变为目标值），否则同样报错终止。
   - **自定义 ACP 失败绝不回退 CLI**：自定义 `agent.json` 插件走 `transport: "acp"` 时，启动失败、配置确认失败或 prompt 失败都会作为错误直接呈现给用户，不会改用 `cli` 重新发送同一消息（内置托管 Agent 的探测期兼容策略不适用于自定义插件）。
4. `session/prompt` 接收 text 内容块（若收到图片块但 `promptCapabilities.image` 不为 true 会提前报错）。调用你自己的模型，将正文增量作为 `session/update` 的 `agent_message_chunk` 发送，携带对应 `sessionId`。工具事件使用 `tool_call` 和 `tool_call_update`，保持 `toolCallId` 一致。完成后用原请求 id 返回 `stopReason` 为 `end_turn` 的结果。失败时返回 JSON-RPC 错误。
5. 真实授权请求使用 `session/request_permission`，提供 `allow_once` 和 `reject_once`。收到拒绝或取消时停止相应操作。处理 `session/cancel` 和 stdin 关闭，释放你启动的子进程。未支持 `loadSession` 时，保持进程内会话可连续对话。配置变更若也会通过 `session/update` 推送，请同步发送 `config_option_update` 更新本地缓存的 `configOptions`。

**CLI** 每轮启动一个进程。Astrism 在 args 后追加一条完整消息作为最后一个参数。若你的程序要求从 stdin 读取、输出 JSON 或需要参数分隔符，由你编写包装程序处理。成功时 stdout 仅输出 UTF-8 正文，失败时以非零状态退出。普通 CLI 不承诺多轮记忆、流式或审批能力。

## 自测并交付

从另一个含空格的项目目录，按清单中的 command 和 args 启动，验证中文、空格和引号能原样传入。ACP 至少验证握手、创建会话、两轮真实问答和取消；声明 `loadSession` 时还要重启后续接。CLI 验证真实回复和失败退出。若登录或授权阻塞，说明具体阻塞点和未验证项。

此外，对清单里声明的**每一个 `models[i].id`、每一个非空 `thinking` 档位和每一个 `permissions[i].value`** 逐一自测 `session/set_config_option` / `session/set_mode` 往返：确认你的 ACP 服务在 `configOptions`（或 `modes.availableModes`）里公开了完全匹配的 `category`/`id` 与选项值，且设置响应里的 `currentValue`（或 `currentModeId`）等于目标值。任何一项对不上，安装后用户选中该项都会报 `未发送消息` 错误，必须先在插件侧修好再交付。

完成后报告插件名称、创建的文件、使用的协议和实测结果。提示用户打开「插件 → 添加 Agent → 自定义插件 → 刷新」，点击你的插件并安装。无需用户填写程序名、参数或编辑 JSON。
