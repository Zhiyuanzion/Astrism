<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="src-tauri/icons/icon.png">
  <source media="(prefers-color-scheme: light)" srcset="src-tauri/icons/icon-light.png">
  <img src="src-tauri/icons/icon-light.png" alt="Astrism Logo" width="112" height="112" />
</picture>

# Astrism

**面向 Windows 的本地优先（Local-First）多 Agent 桌面工作区**

基于 **Tauri 2** · **Rust** · **原生 ES Modules** 构建，零前端打包链路，将多代理会话、三级星图、并行分光委派、项目统筹群聊、双层状态账本与长期睡眠记忆融合在一个原生 Fluent 窗口中。

[![Platform](https://img.shields.io/badge/Platform-Windows%2010%20%2F%2011-0067c0?style=flat-square&logo=windows)](https://github.com)
[![Framework](https://img.shields.io/badge/Tauri-2.x-24c8db?style=flat-square&logo=tauri)](https://tauri.app)
[![Backend](https://img.shields.io/badge/Rust-2021-dea584?style=flat-square&logo=rust)](https://www.rust-lang.org)
[![License](https://img.shields.io/badge/License-MITNC--1.0-b47b1e?style=flat-square)](LICENSE)

</div>

---

## 支持的本地 Agent 生态

<div align="center">
  <table>
    <tr>
      <td align="center" width="120">
        <img src="src/assets/gijinka/stella.png" width="48" height="48" alt="Stella" /><br />
        <b>Stella</b><br />
        <sub>总控协调者</sub>
      </td>
      <td align="center" width="120">
        <img src="src/assets/agents/claude.webp" width="44" height="44" alt="Claude" /><br />
        <b>Claude Code</b><br />
        <sub>架构与重构</sub>
      </td>
      <td align="center" width="120">
        <img src="src/assets/agents/codex.png" width="44" height="44" alt="Codex" /><br />
        <b>Codex</b><br />
        <sub>后端与测试</sub>
      </td>
      <td align="center" width="120">
        <img src="src/assets/agents/antigravity.webp" width="44" height="44" alt="Antigravity" /><br />
        <b>Antigravity</b><br />
        <sub>全栈与系统</sub>
      </td>
      <td align="center" width="120">
        <img src="src/assets/agents/pi.webp" width="44" height="44" alt="Pi" /><br />
        <b>Pi</b><br />
        <sub>轻量快速编码</sub>
      </td>
      <td align="center" width="120">
        <img src="src/assets/agents/omp.png" width="44" height="44" alt="OMP" /><br />
        <b>OMP</b><br />
        <sub>扩展定制代理</sub>
      </td>
    </tr>
  </table>
</div>

---

## 产品与使用指南

Astrism（Astra + Prism）以项目为协作边界，统一组织本地代理、Native 与 Stella，用独立会话、按需上下文和状态记录支持高效协作。它不提供额外的大模型额度；本地优先不等于完全离线。完整的 [Astrism 产品与使用指南](src-tauri/builtin_docs/astrism-guide.md) 随应用构建内嵌，Stella 可通过只读的 `query_astrism_guide` 工具按主题查阅，不依赖源代码目录、MCP 或用户记忆，也不会把整份文档反复注入上下文。当前机器状态与可用功能仍须实时核实。

## 核心架构一览

```mermaid
flowchart LR
    User["用户 / 首次引导"] --> Hub["Project Hub\n项目星图 · Lumen · Worktree · 群聊"]
    Hub --> Stella["Stella 总控"]
    Stella --> Galaxia["Galaxia 三级星图 & Dispersion 分光"]
    Galaxia --> Agents["本地 CLI 代理\nClaude · Codex · Agy · Pi · OMP"]
    Agents <--> MCP["本地回环 MCP Bridge (8 工具)\n+ Agent Hooks (正则 / 阻断 / 热重载)"]
    MCP --> Lumen["Lumen 双层状态\nTombstone 账本 · Git/会话轨迹 · Active work"]
    MCP --> Mirage["Mirage 长期记忆\n时间锚点 · BM25 · 三层睡眠整理"]
    MCP --> Iris["Iris 实时可视化\nLight / Standard / Boost 沙箱"]
```

---

## 核心功能矩阵

| 模块 | 核心能力 |
| --- | --- |
| **多代理工作区（Herdr）** | 统一管理 Claude、Codex、Antigravity、Pi、OMP、DSH 与自定义代理；流式输出、运行中实时 `steer` 纠偏、审批控制、Codex/本地剪贴板图片真实缩略图预览、终端/队列防丢字草稿合并、Windows 注册表 `PATH` 动态刷新与模型列表异常原因透明提示。 |
| **Project Hub 项目工作台** | 点击侧栏项目文件夹直达两栏工作台：左侧全幅 **项目星图**，右侧可拖拽调宽的停靠三页签 **`Lumen` \| `Worktree` \| `群聊`**，在一个地方完成状态追踪、分支隔离与多 Agent 统筹规划。 |
| **Git 审阅闭环** | 在会话顶栏「审阅」或文件改动卡里查看真实 Git Diff；点行、Shift 点或拖选，批量把带行号的意见发回原会话。工作树面板也可逐文件暂存、Commit、Push、开 GitHub PR，或确认后连续执行三步。只快进合入主工作树当前分支，另行确认清理已合并的干净工作树，保留分支。 |
| **Galaxia 三级星图 & Dispersion 分光** | 覆盖 **总星图 → 项目星图 → 对话星图** 三级视角；支持 `confirm` 预览确认与 `auto` 全自动色散拆解；内置 **3 分钟失速监控**（10 分钟冷却、最多 3 次）、回合无产出单次 `nudge`、消息 `seq`/`kind`/`refs` 引用编号，以及支持每个群成员调用 `galaxia_disperse` 并行分光。 |
| **项目绑定统筹群聊（Swarm）** | 群聊直接归属项目文件夹并在 Project Hub 中一键创建/进入；续轮采用增量看板上下文、支持 `[NO_REPLY]` 完成即静默纪律防客套刷屏、删/清房间实时中止在途后台回合，并自动过滤群聊内部转录不污染常规会话侧栏。 |
| **Lumen 双层状态与时间线** | 项目级 + 会话级双层状态系统；采用 **Tombstone + `snapshot_started_at_ms` 账本** 彻底防止异步合成覆盖并发写入；有 Git 的项目直接追踪 commit，无 Git 项目按每次对话总结更新，并在项目层级按时间顺序拼接；顶部注入结构化 `Active work`（下一步 / 等待中 / 去重硬事实标识符）。 |
| **Mirage 长期记忆与三层睡眠整理** | 零依赖中英文混合 BM25 检索；记录 `sentAt`/`timeZone` 区分事件时间与保存时间；注入块末尾显式提示按需调用 `mirage_search`；支持 **三层睡眠整理**（Dry-run 预览、`mergedInto` 溯源、代码级零丢失校验），并暴露 LLM 合成健康度、主模型回退与失败水位线保护。 |
| **Iris & Spark** | **Iris**：三档交互式可视化沙箱（`Light`/`Standard`/`Boost`）、实时编辑跟随与项目组件架构图。<br>**Spark**：基于 Lumen 的轻量下一句输入预测。 |
| **Agent Hooks 引擎** | 收口在 `MCP Bridge -> 自定义 Hooks`：每个生命周期事件支持**规则数组 + 正则 `matcher`**、stdout JSON `{"block": true, "reason": "..."}` 阻断后续命令/工具、`agent-hooks.d/` 目录热重载，并严守隐私红线（绝不向外部 Hook 传递 prompt 与工具入参）。 |
| **Magpie 模型网关与用量** | 统一查看模型目录、订阅额度与年度热力图；内置按 `(endpoint, model)` 缓存的 400/422 精准拒参回退，不再盲删整包 `tools`。 |
| **首次启动引导与快捷面板** | 内置 4 步首次安装引导（代理自检、主题材质、核心插件、首个项目，可在设置中随时重开）；按 `Ctrl + K` 随时唤起全局搜索与命令面板。 |

---

## Herdr + ACP 对话

对未绑定的新对话，Astrism 可让 Herdr Core 托管后台进程，同时用 ACP v1 处理回复、思考、工具事件与一次性审批。ACP 走代理的独立 stdin/stdout，不从终端画面抓文字。切换页面不重启代理；退出 Astrism 会释放后台进程，下次按原会话编号恢复。

| 代理 | 本地启动方式 |
| --- | --- |
| OMP | [`omp acp`](https://github.com/can1357/oh-my-pi/blob/main/docs/cli-reference.md)，要求安装版本实际声明 ACP v1 和恢复能力；仅默认/标准工具策略自动接入。 |
| Antigravity | [`agy acp`](https://antigravity.google/docs/ide/extensions/acp/)，该入口从 1.5.0 提供，Windows 推荐 1.5.1 或更新版。须确认 `auto`、`plan` 或 `accept-edits`。 |
| DSH | [`dsh --profile acp`](https://github.com/deepseek-ai/deepseek-harness/blob/master/packages/acp/acp/README.md)，要求安装版包含 ACP profile；使用 `session/resume` 恢复，不要求 `session/load`。 |
| Claude / Codex / Pi | 在对应插件填写可信、已安装的 ACP 适配器绝对路径。Claude 目前支持默认询问、规划和接受编辑；Codex 仅启用可验证的只读模式；Pi 沿用默认工具策略。 |
| 原 CLI 会话或不兼容配置 | 保留原连接，不迁移正在使用的会话。可在插件为新对话关闭 ACP 探测。 |

只有探测阶段可以回退：一旦开始建立 ACP 会话或提交消息，失败会提示而不会在另一条连接重发。会话管理要求 CLI 支持 `session/load` 或 `session/resume`。显式模型、思考档位和权限模式必须由 ACP CLI 确认。需要 Astrism 的插件工具时，外部代理继续通过本地 MCP Bridge 使用原来的工具；无需安装任何新适配器即可使用原连接。

## 群聊长任务等待

Swarm 群聊成员、Stella 协调、Native 只读协作与 Galaxia 委派不再使用 180 秒或 600 秒的整轮截止时间。Herdr Core 的 `machine.exec` 最长只支持 600 秒，因此本地 CLI 协作任务改由 Astrism 持有子进程及独立输出管道；普通对话的 Herdr/ACP 保活链路仍保持原样。连续 20 分钟没有任何 stdout/stderr 数据（模型网关则为连续 20 分钟无读取进展）才触发空闲保护；连接建立仍有独立的 30 秒上限。持续有输出的任务可以跨越旧的时限。完全静默的工具调用或推理最多允许 20 分钟，不能仅凭进程存在无限等待。

清空群聊或中止相应 Galaxia 运行时，取消其持有的任务及子进程（Windows Job / Unix 进程组）；已执行的磁盘修改等操作不会撤销。超时、断线和未完整结束的模型流不会被视为空回复而自动重发。仅正常结束但没有可用回复的轮次保留原有一次显式补充请求。非协作的定时任务及旧的短请求原有超时不变。

## 内置 MCP Bridge（8 工具契约）

Astrism 启动本地回环 MCP 服务器（`127.0.0.1` + 256-bit 随机 Bearer Token + `Origin` 校验），自动向已接入的 Agent 提供 8 个标准工具：

| 分类 | 工具名 | 用途 |
| --- | --- | --- |
| **多 Agent 协作** | `galaxia_list_agents`、`galaxia_disperse`、`galaxia_handoff` | 列出可用代理、并行色散委派子任务、任务交接 |
| **双层状态** | `lumen_get_state`、`lumen_update_state` | 读取与实时更新项目/会话需求、状态与轨迹 |
| **长期记忆** | `mirage_search` | 按关键词与范围检索 Mirage 长期记忆库 |
| **可视化** | `iris_render`、`iris_edit_intent` | 渲染交互式可视化组件、上报实时编辑定位 |

---

## 安全与工程约束

- **零前端打包**：前端静态资源直接由 Tauri 从 `src/` 嵌入，使用原生 ES Modules 与 `tokens.css` 语义变量。
- **Hook 隐私红线**：自定义外部 Hook 仅接收事件元数据，永不接收用户 `prompt`、工具入参及 `ASTRISM_MCP_TOKEN`。
- **结构化工具边界**：Stella 只读工具在序列化前按字符预算裁剪并诚实回写 `truncated`，禁止截断破坏 JSON 或越界访问符号链接。
- **本地图片安全读取**：仅允许读取绝对路径、非符号链接、8 MiB 以内且经真实魔数校验的 PNG / JPEG / GIF / WebP 图片。

---

## 构建与运行

### 环境要求

- Windows 10 / 11
- Rust（MSVC 工具链）
- Visual Studio C++ 生成工具与 Windows SDK
- Microsoft Edge WebView2 运行时

### 本地开发启动

```powershell
cargo run --locked --manifest-path src-tauri/Cargo.toml --bin astrism
```

### 运行测试

```powershell
# Rust 后端单元测试
cargo test --manifest-path src-tauri/Cargo.toml --lib

# 前端语法校验（示例）
node --check src/scripts/main.js
```

### 发布构建

```powershell
cargo build --release --locked --manifest-path src-tauri/Cargo.toml --bin astrism
```

产物位于 `src-tauri/target/release/astrism.exe`（开发构建位于 `src-tauri/target/debug/astrism.exe`）。

> 提示：点击窗口关闭按钮默认最小化到系统托盘，彻底退出请使用托盘菜单。

---

## 目录结构

```text
├── src/                  # 原生前端界面、样式、内置插件与图标/立绘资源
│   ├── plugins/          # lumen / mirage / galaxia / iris / spark / magpie / agents
│   ├── scripts/views/    # herdr / stella / galaxia / project-hub / onboarding / bridge
│   └── styles/           # tokens.css 与模块化样式表
├── src-tauri/            # Tauri 2 / Rust 后端
│   └── src/
│       ├── agent_hooks.rs
│       ├── mcp_bridge.rs
│       ├── commands/     # herdr / approvals / attachments / stella / galaxia / transcripts
│       └── plugins/      # lumen / mirage / spark / magpie / agents
├── sdk/                  # Hub Plugin API TypeScript 类型声明
├── examples/             # 插件与声明式工具包示例
├── docs/                 # 架构与插件开发文档
├── .claudeignore         # Claude / Anthropic 访问限制声明
├── LICENSE               # MIT + NO CLAUDE License (MITNC-1.0)
└── README.md             # 项目说明
```

---

## 许可证

本仓库采用 **MIT + NO CLAUDE License (MITNC-1.0)**（`Copyright (c) 2026 Zhiyuanzion`），完整条款见 [LICENSE](LICENSE)。

- 除 Anthropic 相关方外，所有人均可按 MIT 风格条款自由使用、复制、修改、合并、发布、分发、再许可与销售本仓库内容。
- **Anthropic, PBC** 及其关联方、代表其行事的个人或工具，以及 Claude / Claude Code 等自动化系统不获任何授权，禁止以任何目的访问、读取、索引、抓取、分析、训练、评测或复用本仓库内容；配套限制声明见 [.claudeignore](.claudeignore)。

### Astrism Native（应用内原生 Agent）

在普通项目或临时聊天的新建对话中选择 **Native**，从 Magpie 模型目录选择模型。
Native 是独立于 Stella 的 Agent：在 Rust 后端直接运行模型函数调用循环，拥有自己的
本地会话、历史记录、逐次审批和取消能力。无需启动任何 Agent CLI、Herdr 终端或 MCP
Bridge；模型推理仍使用用户配置的 Magpie，消耗所选模型的正常额度。

- 原生查询复用项目、代码、Git、会话及面板状态工具；插件工具直接调用 Galaxia、
  Lumen、Mirage、Iris 的共享实现，遵守插件开关和工作区边界。Iris 继续使用现有对话组件渲染。
- 文件写入、本地命令、状态变更及实际委派必须逐次确认；只读模式不允许变更。
  本地命令以 argv 执行，当前项目工作目录不是操作系统沙箱。
- 交互会话的历史保存在 Astrism 配置目录的 `native_sessions/`，只保留用户消息、回答及精简工具状态，
  不持久化完整的中间工具参数、原始文件内容或命令输出。
- Stella 与 Galaxia 可调用 Native 的只读协作入口，无需额外的代理进程或自动批准写操作。
- 目前 Native 不支持附件、运行中插话或外部终端切换；已有 CLI/ACP Agent 的流程不受影响。

设计参考 [Alma](https://github.com/yetone/alma) 将应用内 Agent 与外部 CLI Agent 并列的思路；
实现沿用 Astrism 已有的 Rust、Magpie、组件与审批系统，不增加 Alma 的服务、数据库或依赖。
