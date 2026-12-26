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

## 界面与视觉预览

> Astrism 原生支持 Windows 11 **Mica / Acrylic** 亚克力毛玻璃与 **浅色 / 深色 / 跟随系统** 主题：浅色模式下色散画布采用通透日光背景与 `#FFFFDA` 白金色光束，深色模式保留深邃夜空与白光棱镜。

<div align="center">
  <table>
    <tr>
      <td align="center" width="25%">
        <img src="src/assets/posters/antigravity.jpg" alt="Antigravity Workspace" width="100%" /><br />
        <sub><b>Antigravity</b></sub>
      </td>
      <td align="center" width="25%">
        <img src="src/assets/posters/codex.jpg" alt="Codex Workspace" width="100%" /><br />
        <sub><b>Codex</b></sub>
      </td>
      <td align="center" width="25%">
        <img src="src/assets/posters/pi.jpg" alt="Pi Workspace" width="100%" /><br />
        <sub><b>Pi</b></sub>
      </td>
      <td align="center" width="25%">
        <img src="src/assets/posters/omp.jpg" alt="OMP Workspace" width="100%" /><br />
        <sub><b>OMP</b></sub>
      </td>
    </tr>
  </table>
</div>

---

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
| **Galaxia 三级星图 & Dispersion 分光** | 覆盖 **总星图 → 项目星图 → 对话星图** 三级视角；支持 `confirm` 预览确认与 `auto` 全自动色散拆解；内置 **3 分钟失速监控**（10 分钟冷却、最多 3 次）、回合无产出单次 `nudge`、消息 `seq`/`kind`/`refs` 引用编号，以及支持每个群成员调用 `galaxia_disperse` 并行分光。 |
| **项目绑定统筹群聊（Swarm）** | 群聊直接归属项目文件夹并在 Project Hub 中一键创建/进入；续轮采用增量看板上下文、支持 `[NO_REPLY]` 完成即静默纪律防客套刷屏、删/清房间实时中止在途后台回合，并自动过滤群聊内部转录不污染常规会话侧栏。 |
| **Lumen 双层状态与时间线** | 项目级 + 会话级双层状态系统；采用 **Tombstone + `snapshot_started_at_ms` 账本** 彻底防止异步合成覆盖并发写入；有 Git 的项目直接追踪 commit，无 Git 项目按每次对话总结更新，并在项目层级按时间顺序拼接；顶部注入结构化 `Active work`（下一步 / 等待中 / 去重硬事实标识符）。 |
| **Mirage 长期记忆与三层睡眠整理** | 零依赖中英文混合 BM25 检索；记录 `sentAt`/`timeZone` 区分事件时间与保存时间；注入块末尾显式提示按需调用 `mirage_search`；支持 **三层睡眠整理**（Dry-run 预览、`mergedInto` 溯源、代码级零丢失校验），并暴露 LLM 合成健康度、主模型回退与失败水位线保护。 |
| **Iris & Spark** | **Iris**：三档交互式可视化沙箱（`Light`/`Standard`/`Boost`）、实时编辑跟随与项目组件架构图。<br>**Spark**：基于 Lumen 的轻量下一句输入预测。 |
| **Agent Hooks 引擎** | 收口在 `MCP Bridge -> 自定义 Hooks`：每个生命周期事件支持**规则数组 + 正则 `matcher`**、stdout JSON `{"block": true, "reason": "..."}` 阻断后续命令/工具、`agent-hooks.d/` 目录热重载，并严守隐私红线（绝不向外部 Hook 传递 prompt 与工具入参）。 |
| **Magpie 模型网关与用量** | 统一查看模型目录、订阅额度与年度热力图；内置按 `(endpoint, model)` 缓存的 400/422 精准拒参回退，不再盲删整包 `tools`。 |
| **首次启动引导与快捷面板** | 内置 4 步首次安装引导（代理自检、主题材质、核心插件、首个项目，可在设置中随时重开）；按 `Ctrl + K` 随时唤起全局搜索与命令面板。 |

---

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
