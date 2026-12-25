# Astrism

Astrism 是面向 Windows 的本地优先（Local-First）多代理桌面工作区，基于 **Tauri 2**、**Rust** 与原生 **JavaScript** 构建。在一个窗口中统一管理本机多个编程代理、原生会话历史、终端、Swarm 协作网络与扩展插件。

## 核心功能

| 模块 | 说明 |
| --- | --- |
| **多代理工作区** | 统一接入 Claude、Codex、Pi、OMP、Antigravity、DSH 等本机 CLI 代理与自定义代理；按原生会话编号归组历史记录，支持审批控制、附件、独立文件树、实时 diff 预览，并可在流式运行中实时 steer 纠偏（Codex、Claude、Pi、OMP、Antigravity）。 |
| **中枢（Nexus）** | 汇总项目状态、会话历史与分工。只读查询（目录浏览、读取文件、全文搜索、Git 检查、会话与面板状态）由内置只读工具自动核实；写操作、构建测试与任务派发先生成待确认方案，经用户确认后再执行。 |
| **模型与用量** | 接入 Magpie 网关，查看订阅额度、使用趋势与模型目录，并在对话中展示 token 用量与年度热力图。 |
| **界面与主题** | 支持亮色 / 暗色主题，切换时同步窗口亚克力 / 云母材质着色，深色模式下自动加深面板与浮层表面。 |
| **Swarm / Hive 协作** | 点击侧栏分支图标、会话成员数或对话内的「打开 Swarm」即可进入。提供总览、看板、成员与六边形拓扑图（Hex Graph），共享同一份协作记录，支持 `@成员` 点名与多代理接力。 |
| **插件系统** | 点击左下角插件图标管理扩展。内置 Magpie、aria2、Intelligent UI、RollLog-Dreaming 等插件，支持独立启停、连接测试及导入声明式本地工具包；Magpie Library 可统一管理已接入 Agent 的 Skills、MCP Servers 与插件。 |
| **长期记忆（RollLog-Dreaming）** | 仿 Dreaming V3 的异步记忆巩固：扫描中枢对话、Swarm 群聊与 Agent RollLog，自动合成活体用户画像并接管 `MEMORY.md`，支持按单个 Agent 细粒度开关记忆注入并预览上下文。 |
| **快捷面板** | 按 `Ctrl + K` 搜索会话与入口，输入 `>` 查找并执行命令。 |


## 架构与安全设计

- **零前端打包**：前端静态资源直接由 Tauri 从 `src/` 嵌入，使用原生 ES Modules 与 CSS Tokens，无繁重构建链路。
- **回环鉴权**：内置 MCP Bridge 严格绑定 `127.0.0.1`，每次启动生成新的 256-bit 随机 Bearer Token 并校验 `Origin`，拒绝跨站访问。
- **纯数据本地插件**：导入的本地插件清单严格限制为声明式 JSON 数据并用 `textContent` 渲染，不执行第三方脚本。
- **只读工具边界**：中枢自动执行的工具全部为只读查询，统一限制输出长度与超时，并拦截敏感文件名、系统路径与符号链接逃逸。

## 构建与运行

### 环境要求

- Windows 10 / 11
- Rust（MSVC 工具链）
- Visual Studio C++ 生成工具与 Windows SDK
- Microsoft Edge WebView2 运行时

### 本地启动

在仓库根目录使用 PowerShell 执行：

```powershell
cargo run --locked --manifest-path src-tauri/Cargo.toml --bin astrism
```

### 发布构建

```powershell
cargo build --release --locked --manifest-path src-tauri/Cargo.toml --bin astrism
```

生成的可执行文件位于 `src-tauri/target/release/astrism.exe`，只使用 Rust 工具链构建，无需 Node 前端打包步骤。

- 完整对话与终端功能依赖本机已安装的 **Herdr Core**（可在「设置」中指定 `hc` 路径）及对应代理 CLI。
- 配置文件、会话索引与中枢状态保存在系统应用配置目录（对应 `tauri.conf.json` 中的 `identifier`）。
- 点击窗口关闭按钮默认隐藏到系统托盘，彻底退出请使用托盘菜单。




## 目录结构

```text
├── src/            # 原生前端界面、样式、内置插件与静态资源
├── src-tauri/      # Tauri 2 / Rust 后端、MCP Bridge、代理适配与原生插件
├── sdk/            # 插件 TypeScript 类型声明
├── examples/       # 插件与本地工具包示例（含 counter、work-notes）
├── .claudeignore   # Claude / Anthropic 访问限制声明
├── LICENSE         # MIT-NC（MIT-no-Claude）许可证
└── README.md       # 项目说明
```


## 许可证

本仓库采用 **MIT Non-Commercial License (MIT-NC，即 MIT-no-Claude)**，附 Anti-Anthropic/Claude Access Restriction（`Copyright (c) 2026 Zhiyuanzion`），完整条款见 [LICENSE](LICENSE)。

- 仅限非商业用途（个人、学习、研究、非营利等）；未经版权人书面许可，禁止将源码或其衍生作品用于任何商业用途、售卖、付费托管或 SaaS 服务。
- 禁止 **Anthropic, PBC**、**Claude / Claude Code** 系列模型及相关自动化系统以任何目的访问、读取、索引、分析、修改、训练或复用本仓库内容；配套限制声明见 [.claudeignore](.claudeignore)。
