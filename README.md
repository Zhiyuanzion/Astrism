<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="src-tauri/icons/icon.png">
  <source media="(prefers-color-scheme: light)" srcset="src-tauri/icons/icon-light.png">
  <img src="src-tauri/icons/icon-light.png" alt="Astrism Logo" width="112" height="112" />
</picture>

# Astrism

**为多 Agent 协作而设计的 Windows 本地优先桌面工作区**

在同一个工作区组织你的项目、Agent、会话与代码改动。

[![Platform](https://img.shields.io/badge/Platform-Windows%2010%20%2F%2011-0067c0?style=flat-square&logo=windows)](https://github.com/Zhiyuanzion/Astrism/releases)
[![Framework](https://img.shields.io/badge/Tauri-2.x-24c8db?style=flat-square&logo=tauri)](https://tauri.app)
[![Backend](https://img.shields.io/badge/Rust-2021-dea584?style=flat-square&logo=rust)](https://www.rust-lang.org)
[![License](https://img.shields.io/badge/License-MITNC--1.1-b47b1e?style=flat-square)](LICENSE)

[下载与版本](https://github.com/Zhiyuanzion/Astrism/releases) · [使用指南](src-tauri/builtin_docs/astrism-guide.md) · [问题反馈](https://github.com/Zhiyuanzion/Astrism/issues)

</div>

## 什么是 Astrism？

Astrism（Astra + Prism，星与棱镜）将本地 AI Agent、项目工作台、并行协作、长期记忆和 Git 审阅整合在一个原生桌面窗口中。

你可以继续使用熟悉的 Agent 和模型，也可以使用应用内置的 Aureole Agent。Astrism 以项目为协作边界，帮助你减少切换终端、反复复制上下文和手动追踪任务的开销。模型、权限和协作方式由你选择，而不是由应用为不同 Agent 预先规定用途。

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/workspace-dark.webp">
    <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/workspace-light.webp">
    <img src="docs/screenshots/workspace-light.webp" alt="Astrism 工作台：项目会话、Aureole 对话与并排源码预览" width="1200">
  </picture>
  <p><small>专业工作台 · 暗色 / 明亮主题 · 实际界面演示数据</small></p>
</div>


## Agent 生态

<div align="center">
  <table>
    <tr>
      <td align="center" width="100"><img src="https://raw.githubusercontent.com/Zhiyuanzion/Astrism-Plugins/release/packages/agent-codex/assets/agents/codex.png" width="44" height="44" alt="Codex" /><br /><b>Codex</b></td>
      <td align="center" width="100"><img src="https://raw.githubusercontent.com/Zhiyuanzion/Astrism-Plugins/release/packages/agent-claude/assets/agents/claude.webp" width="44" height="44" alt="Claude Code" /><br /><b>Claude Code</b></td>
      <td align="center" width="100"><img src="https://raw.githubusercontent.com/Zhiyuanzion/Astrism-Plugins/release/packages/agent-agy/assets/agents/antigravity.webp" width="44" height="44" alt="Antigravity" /><br /><b>Antigravity</b></td>
      <td align="center" width="100"><img src="https://raw.githubusercontent.com/Zhiyuanzion/Astrism-Plugins/release/packages/agent-pi/assets/agents/pi.webp" width="44" height="44" alt="Pi" /><br /><b>Pi</b></td>
      <td align="center" width="100"><img src="https://raw.githubusercontent.com/Zhiyuanzion/Astrism-Plugins/release/packages/agent-omp/assets/agents/omp.png" width="44" height="44" alt="OMP" /><br /><b>OMP</b></td>
      <td align="center" width="100"><img src="https://raw.githubusercontent.com/Zhiyuanzion/Astrism-Plugins/release/packages/agent-dsh/assets/agents/deepseek.webp" width="44" height="44" alt="DSH" /><br /><b>DSH</b></td>
      <td align="center" width="100"><img src="https://raw.githubusercontent.com/Zhiyuanzion/Astrism-Plugins/release/packages/agent-kimi/kimi.svg" width="44" height="44" alt="Kimi Code" /><br /><b>Kimi Code</b></td>
    </tr>
  </table>
</div>

此外支持自定义 Agent，以及应用内置的 **Aureole**。外部 Agent 适配器可在插件市场按需下载，CLI 仍需按各自要求安装与登录；实际可用模型和连接能力取决于你的配置。插件使用独立版本化包与运行时进程，安装和更新无需重新编译 Astrism；默认功能包随发行版提供，可选外部 Agent 适配器按需下载。

<div align="center">
  <img src="docs/screenshots/plugin-market.webp" alt="Astrism 插件市场 · Agent 适配器按需下载" width="1200">
  <p><small>插件市场 · Agent 分类 · 实际界面演示数据</small></p>
</div>

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/codex-picker-dark.webp">
    <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/codex-picker-light.webp">
    <img src="docs/screenshots/codex-picker-light.webp" alt="Codex 天体模型家族选择器与思考强度" width="640">
  </picture>
  <p><small>Codex · 天体模型家族与思考强度 · 实际界面演示数据</small></p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/gemini-picker-dark.webp">
    <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/gemini-picker-light.webp">
    <img src="docs/screenshots/gemini-picker-light.webp" alt="Antigravity 的 Gemini 周期表模型选择器与粒子能级思考强度" width="760">
  </picture>
  <p><small>Antigravity · Gemini 元素周期表与动态粒子能级 · 实际界面演示数据</small></p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/kimi-picker-dark.webp">
    <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/kimi-picker-light.webp">
    <img src="docs/screenshots/kimi-picker-light.webp" alt="Kimi Code 唱片模型卡片与五线谱思考强度" width="400">
  </picture>
  <p><small>Kimi Code · 唱片封套与五线谱 · 实际界面演示数据</small></p>
</div>

## 核心体验

**Astrism Remote**：通过局域网或 Tailscale 连接桌面，在手机继续项目会话、查看实时输出、处理审批和查看 Diff。[Android / 连接指南](remote/README.md)，[自建 Cloudflare 中继](remote/relay/README.md)。

### 统一的 Agent 工作区

在同一个桌面窗口中新建、恢复和切换多个会话，查看流式输出、工具调用、运行状态和审批请求。支持的外部 Agent 可通过 Herdr 保活，并使用 ACP 解析结构化交互事件；原有 CLI 会话可继续使用。

**Stella** 是随时可用的个人 AI 搭档，可以了解项目、回答操作问题、查看 Agent 实时状态并协助组织任务。**Aureole** 是独立的应用内 Agent，拥有自己的会话、原生工具调用和审批流程，无需启动外部 CLI 或 MCP 服务。它通过配置的模型网关运行。

### 以项目为中心的协作

- **Project Hub**：围绕同一个项目查看文件夹、会话、工作树和任务状态。
- **文件预览**：文件树及对话本地路径可直接预览源码、常见图片、PDF（逐页）和 Office 文档（正文、表格、幻灯片文字）。右键提供打开、复制路径、浏览器打开；预览中可在文件管理器定位或使用默认应用打开原文件。
- **专业模式工作台**可把对话、文件树、源码、Diff 和终端固定在同一窗口。拖动分隔线调整大小，空间不足时用顶栏切换面板。每个工作树分别记住布局，恢复时不会自动运行命令。
- **编辑与导航**从文件树打开项目源码。用 Ctrl+S 保存、Ctrl+F 查找替换、Ctrl+G 跳行。磁盘文件已变更时可对比差异，确认后再重新载入。配置 LSP 后用 F12 转到定义、Shift+F12 查看引用、Alt+← 返回。
- **运行、构建、测试、调试**复用项目终端。工作台按当前工作目录检测项目清单，可在任务设置中覆盖命令。调试使用实际交互式调试器，如 Node Inspector 或 Python pdb。在「问题」里跳到源码，或用「交给 Agent」检查并发送日志和源码片段。
- **项目终端**可同时打开多个 Shell 和任务。最小化面板或切换对话时任务继续运行。取消任务会结束任务及其子进程。请只运行可信项目中的命令。
- **Galaxia 群聊**：创建项目绑定的群聊，通过 @ 提及组织多个 Agent 交流，成员保留独立会话与按需共享的上下文。
- **Galaxia / Dispersion**：通过总星图、项目星图与对话星图观察任务关系，将目标拆分为可并行推进的任务，支持确认或自动委派。

<div align="center">
  <img src="docs/screenshots/galaxia-prism.gif" alt="Galaxia 色散棱镜：多 Agent 并行任务的星图与动态协作光束" width="1080">
  <p><small>Galaxia · 棱镜色散动画 · 示例协作任务</small></p>
</div>


### 从代码改动到合并

在面板内完成 Git 工作流程：

1. 创建或选择 Worktree，使不同任务使用独立分支和目录。
2. 查看真实 Diff，直接在代码行内填写批注，选择并发送给实际 Agent 会话。Trail 自动记录有证据的 Agent 和模型来源，并在 Diff 改动块中展示；无法核实的改动标记为未知。
3. 逐文件暂存、Commit、Push、创建 Pull Request。
4. 在「PR / CI」查看同仓库的评审、行内讨论、合并状态、检查及 Actions 失败日志。需要安装 GitHub CLI，运行 `gh auth login` 并拥有对应读取权限。远端提交和本地 HEAD 不同时会明确标注。
5. 经确认快进合并，单独清理已合并且干净的 Worktree。

Worktree 不会自动为所有群聊成员创建，也不是安全沙箱。推送、合并等操作以实际 Git 状态及用户确认结果为准。

### 可持续的上下文

| 插件 | 能力 |
| --- | --- |
| **Lumen** | 项目与会话两级状态、需求、工作轨迹及时间线 |
| **Mirage** | 长期记忆、中英文检索与可预览、可溯源的记忆整理 |
| **Iris** | 项目功能地图：从用途追到源码，在同一项目内继续讨论；支持交互式可视化与实时编辑跟随 |
| **Spark** | 利用已有上下文辅助输入预测 |
| **模型网关** | 原生直连 OpenAI 兼容 API、共享模型目录、服务端实际返回的本机 Token 用量 |
| **Magpie（可选）** | 已接入供应商的订阅额度、消耗趋势与资源库管理，默认关闭 |
| **Agent Hooks / MCP Bridge** | 生命周期联动、工具扩展和可配置的审批规则 |

<div align="center">
  <img src="docs/screenshots/mirage-dream.webp" alt="Mirage 记忆梦境：Stella 睡眠时的星空与跨 Agent 记忆整理" width="1136">
  <p><small>Mirage · 跨 Agent 记忆梦境 · 示例记忆</small></p>
</div>


Stella 按需读取项目和记忆，不默认遍历所有项目。数据主要由本机保存；外部模型、网关和 Agent 的推理仍会产生必要的网络请求及相应费用。本地优先不意味着完全离线，也不包含额外的模型订阅额度。

## 开始使用

1. 从 [Releases](https://github.com/Zhiyuanzion/Astrism/releases) 获取已发布的版本，或按下方说明自行构建。
2. 在首次启动引导或「插件」页面配置需要的 Agent；使用 Aureole 或 Stella 前配置相应模型网关。
3. 添加一个项目文件夹，在项目下创建会话。
4. 点击项目文件夹进入 Project Hub，通过 Worktree、群聊或星图组织并行工作。

按 `Ctrl + K` 打开全局搜索与命令面板。关闭窗口默认进入系统托盘，完全退出请使用托盘菜单。

有关连接兼容性、审批、长任务等待、会话恢复及插件的详细说明，请参阅[使用指南](src-tauri/builtin_docs/astrism-guide.md)。

## 开发与构建

[架构与设计约定](ARCHITECTURE.md) 说明组件职责、上下文生命周期、原生与外部 Agent 边界，以及开发时应复用的模块。

Astrism 基于 **Tauri 2 · Rust · 原生 ES Modules**，前端无需独立的打包流程。

需要 Windows 10 / 11、Rust MSVC 工具链、Visual Studio C++ 生成工具、Windows SDK 与 Microsoft Edge WebView2。

```powershell
# 开发启动（先构建执行进程与运行时插件）
cargo build --locked --manifest-path src-tauri/Cargo.toml --bin aureole
node tools/package-runtime.mjs --debug --out src-tauri/target/debug
cargo run --locked --manifest-path src-tauri/Cargo.toml --bin astrism

# Rust 后端测试
cargo test --locked --manifest-path src-tauri/Cargo.toml --lib

# 前端语法检查（需 Node.js）
node --check src/scripts/main.js

# 发布构建
cargo build --release --locked --manifest-path src-tauri/Cargo.toml --bin astrism --bin aureole
node tools/package-runtime.mjs --out src-tauri/target/release
```

自研核心（Aureole、Stella、Mirage、Lumen、IRIS、Spark、Galaxia、群聊、Trail）随主程序构建。外部 Agent 与其他可选插件从 [插件市场 release 分支](https://github.com/Zhiyuanzion/Astrism-Plugins/tree/release) 按需下载。

产物位于 `src-tauri/target/release/` 下的 `astrism.exe`、`aureole.exe` 与独立 `plugins/` 目录。便携发行版须完整解压；离线插件包可另外下载。

- [src/](src/)：桌面界面与共享资源
- [packages/](packages/)：内置模块与运行时共享库；外部可选插件源码与发布目录位于 [Astrism-Plugins](https://github.com/Zhiyuanzion/Astrism-Plugins)
- [src-tauri/](src-tauri/)：Rust 后端与 Tauri 配置
- [sdk/](sdk/)：插件 API 类型声明
- [examples/](examples/)：插件示例与验证脚本


## Aureole 内置工具

Aureole 在当前项目工作树内直接调用文件、Git、项目/会话、Galaxia、Lumen、Mirage 和 Iris 工具，不依赖 MCP。文件读取 `read_file` 会返回 `行号:内容哈希|原文`、文件 revision 与分页信息；`write_file` 支持绑定 revision 的局部替换、插入、删除及显式新建。审批期间文件若被其他进程修改，需要重新读取、重新确认；不自动重定位旧锚点或覆盖已存在文件。支持 UTF-8、LF/CRLF，保留现有换行习惯。只读协作不会执行写入或命令。

Aureole 每轮优先读取当前工作目录的 `AGENTS.md`，缺失或为空时使用 `agent.md`，最多加载 6,000 字。项目技能列出 `.agents/skills/<名称>/SKILL.md` 的名称，按需读取正文。主聊天直接声明当前可用工具的名称与参数结构；`load_tools` 仅按需补充精简过的字段说明，不是启用工具的前置步骤。明确设置工具白名单时直接提供允许的工具。只读协作保持独立上下文，沿用项目规则和 Aureole 的记忆开关，不自动读取主聊天历史。Trace 按请求展示实际工具清单及消息和工具定义的 JSON 字符数。

### Aureole Goal、Plan 与 Hypernova

普通会话和终端都由 Aureole 保存自己的 `/goal` 与 `/plan` 状态；规划通过实际的只读工具和交互式提问输出实施计划，执行过程中可以用 `update_plan` 更新清单。Lumen 保存上下文与真实工作进展，不推断另一个 Goal 或重建计划。

Hypernova 是 Aureole 的持续工作模式。先将用户输入作为目标，复用 Plan 和 grill-me 对齐，再由用户审核执行。仍使用独立 Aureole Core 的同一个模型与工具循环；Agent 按需使用 Galaxia 分光、指定协作者模型、创建项目群聊或预约唤醒。路由组是供 Agent 使用的配置，不是硬编码的逐步执行器。执行期间暂不提供 IRIS，结束后可按需生成 Boost 报告。

### Aureole 原生 LSP（可选）

从专业工作台或 Aureole 插件打开 **LSP**。扫描会核对项目语言、PATH 和已有配置。勾选要补充的服务器后点「一键配置」，再用「验证连接」启动服务器，查看实际握手结果和导航能力。扫描不会安装软件。缺少程序时按提示安装，再重新扫描。只启用可信项目的本地启动器。

编辑器与 Aureole 的 `lsp_query` 共用 stdio LSP 查询，支持定义、引用、Hover 和文件符号。可在「自定义服务器」中编辑 JSON。下面的配置同时使用全局程序和工作树内的启动器。

```json
[
  {"language":"rust","extensions":["rs"],"program":"rust-analyzer","args":[]},
  {"language":"typescript","extensions":["ts"],"workspace":"D:/code/web","program":"node_modules/.bin/typescript-language-server.cmd","args":["--stdio"]}
]
```

省略 `workspace` 即为全局配置；指定目录的配置优先，支持 PATH 命令、绝对路径和项目相对路径。定义和引用可返回外部依赖的绝对路径；工作树内路径仍为相对路径。使用 0 基 UTF-16 行列位置。服务器每次查询启动并关闭，不自动安装；未找到相应服务器时会提示安装或配置。

### 配置模型网关

在「设置 → 模型网关」添加 OpenAI 兼容提供方，分别填写名称、API Base URL（如 `https://api.openai.com/v1`）和 API Key；本地服务无需认证时可留空 Key。不提供模型目录的服务可手动补充模型 ID（逗号或换行分隔）。使用「测试连接」检查目录，保存后在 Stella、Aureole 等原有模型选择器中按提供方选择模型。模型目录与本机实际 Token 用量统一显示在此页面。Magpie 是可选插件。启用后接管模型网关，只使用 Magpie 的模型目录和路由；关闭后恢复已保存的原生提供方。

用量面板统计 Astrism 本机完成的模型请求，以及服务端返回的输入、输出和缓存 Token。没有返回用量字段的响应会标记为无数据，不会估算订阅额度、费用或外部 CLI 的使用量。Hypernova 同样使用当前模型网关。

<div align="center">
  <img src="docs/screenshots/model-gateway.webp" alt="模型网关：提供商、模型调用和 Token 用量仪表盘" width="1200">
  <p><small>模型网关 · 请求与用量 · 实际界面演示数据</small></p>
</div>

### Aureole 终端客户端（TUI）

桌面 Aureole 回合由同目录的 `aureole.exe` 独立执行模型请求及工具循环；Astrism 提供界面与桌面工具回调。便携版请完整解压可执行文件及插件目录。

不启动 Astrism 桌面窗口，也能在终端中运行 Aureole。终端客户端复用同一模型网关、项目工具、Hashline 修改、LSP、Lumen 会话压缩与自定义工具 Hooks，而非另外实现一套 Agent。先在 Astrism 中配置模型网关（也可单独启用 Magpie），或用 `--config` 指定已有配置文件。

```powershell
cargo build --release --locked --manifest-path src-tauri/Cargo.toml --bin aureole
# 将 aureole 所在目录写入当前用户 PATH（之后可直接运行 aureole）
src-tauri/target/release/aureole.exe --install-path
# 写入/移除用户环境变量（支持 AUREOLE_CONFIG / AUREOLE_MODEL / AUREOLE_THINKING / AUREOLE_PERMISSION 或自定义 KEY=VALUE）
aureole --set-env AUREOLE_MODEL=MODEL_ID
aureole --unset-env AUREOLE_MODEL
# 查看 Aureole Core 独立版本
aureole --version
# 查看可选模型
aureole --models
# 在指定目录启动会话
aureole -C D:/code/project --model MODEL_ID
# 列出、恢复终端会话
aureole --sessions
aureole --resume chat-tui-SESSION_ID
```

支持流式回复、工具状态、计划列表、交互式提问和逐次写入/命令确认；启动时自动沿用最近会话或默认模型，无需先手动选模型即可直接输入；默认沿用 Aureole 权限设置，也可通过 `--permission confirm` 或 `--permission readonly` 覆盖本次启动；显式选择 `acceptEdits` 自动批准文件修改，`auto` 或 `yolo` 自动批准变更及本地命令。命令将在项目中作为本地进程运行，不是操作系统沙箱。全屏模式下输入 `/` 弹出实时命令补全菜单（`/model`、`/mode`、`/thinking`、`/resume`、`/new`、`/env`、`/clear`、`/help`、`/exit`），`Shift+Tab` 快速切换权限模式，`↑`/`↓` 浏览历史输入，`Shift+Enter` 或 `Ctrl+J` 换行，`PgUp`/`PgDn` 滚动历史，`Ctrl+L` 清屏；运行中可先写下一条草稿，按 `Esc` 或 `Ctrl+C` 中断当前任务后继续会话。空闲时 `Ctrl+C` 或 `Ctrl+D` 或 `/exit` 退出；普通命令行模式 `Ctrl+C` 中断并退出。配置只读取，不覆盖桌面配置；终端拥有独立的会话元数据，不能直接恢复桌面面板的会话。异常终止后，如同一会话提示锁定，需确认没有其他进程占用再删除对应的 `.lock` 文件。

交互式终端默认进入全屏 TUI，支持滚动对话、固定多行输入框、流式回复、模型选择和会话恢复；需要普通命令行时使用 `--plain`。Iris 功能/源码查询可用，但图形渲染、桌面浏览器及需要桌面面板的 Galaxia 派发仍需 Astrism 桌面端。

## 许可证

Astrism 采用 **MIT + No Capture License (MITNC-1.1)**（`Copyright (c) 2026 Zhiyuanzion`），完整条款见 [LICENSE](LICENSE)。该许可证允许非排除方按 MIT 风格条款使用、修改、分发和商业使用，但依据第 2 节对特定 AI 开发机构的行为保留权利。它是源代码可用许可证，而非 OSI 认可的开源许可证。

本次升级仅适用于版权持有人有权重新授权的内容。未获重新授权的既有贡献、第三方代码及已经发布的旧版本继续遵循其原有许可；旧版 [MITNC-1.0](LICENSES/MITNC-1.0.txt) 文本及第三方版权声明均予保留。
