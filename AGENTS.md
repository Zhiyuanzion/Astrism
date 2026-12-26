# Astrism (`panel`) 工程与架构规范

本文档面向所有参与 `d:\code\panel` 开发的 Agent 与工程师，定义模块划分、插件化、窗口交互、Hook 管道与校验规范。

## 1. 核心命名与职责边界

| 模块名 | 职责定位 | 后端位置 | 前端位置 |
| :--- | :--- | :--- | :--- |
| **Stella** | 主 Bot / 总控协调者（读 Agent 列表、读 Lumen、发起 Galaxia/Dispersion） | `src-tauri/src/commands/stella.rs` | `src/scripts/views/stella.js` |
| **Galaxia** | 多 Agent 集群协作与三级星图可视化 | `src-tauri/src/commands/stella/galaxia.rs` | `src/plugins/galaxia/`, `src/scripts/views/galaxia-starmap.js`, `galaxia.js` |
| **Dispersion** | 色散任务拆解与委派（支持 `confirm` 预览确认与 `auto` 自动模式） | `src-tauri/src/commands/stella/galaxia/dispersion.rs` | `src/scripts/views/galaxia-dispersion.js`、`src/scripts/views/galaxia-starmap.js` |
| **Lumen** | 双层状态系统（项目级 + 会话级：项目现状、用户需求、工作轨迹、架构缓存） | `src-tauri/src/plugins/lumen.rs` | `src/plugins/lumen/`, `src/scripts/views/lumen-popovers.js` |
| **Mirage** | 长期记忆与零依赖中英文混合 BM25 检索 | `src-tauri/src/plugins/mirage.rs` | `src/plugins/mirage/` |
| **Spark** | 输入预测（全局 `Efficient` 基于 Lumen + 精简结果 / `Boost` 完整上下文） | `src-tauri/src/plugins/spark.rs` | `src/plugins/spark/` |
| **Iris** | 三档可视化（`Light`/`Standard`/`Boost` 沙箱）+ 实时编辑跟随 + 项目组件架构图 | `src-tauri/src/commands/project_arch.rs`, `mcp_bridge.rs` | `src/plugins/iris/`, `project-files.js`, `iris-arch.js` |
| **Native** | 独立应用内 Agent：Magpie 原生工具循环、独立会话、逐次审批，不依赖 Herdr/MCP | `src-tauri/src/commands/native_agent.rs`、`native_plugin_tools.rs` | `src/plugins/agent-native/`、现有会话界面 |

### 模块入口与子文件

- Herdr 的 `herdr.js` 负责装配会话视图。`herdr-messages.js`、`herdr-stream.js`、`herdr-suggestions.js`、`herdr-models.js` 分别负责消息渲染、流式更新、斜杠命令与提及、模型选择。后端子模块位于 `commands/herdr/`。
- Astrism 随构建内嵌 [产品与使用指南](src-tauri/builtin_docs/astrism-guide.md)，Stella 通过 `query_astrism_guide` 按主题只读查询；更新界面入口、代理能力或运行语义时同步更新相关主题，避免把产品通用说明当作实时状态。
- Stella 的 `stella.js` 保留主工作区及原有导出，抽屉、弹窗和协作房间分别位于 `stella-drawer.js`、`stella-dialogs.js` 和 `stella-room.js`。后端房间和任务调度位于 `commands/stella/rooms.rs` 与 `missions.rs`。
- Galaxia 的 `galaxia.js` 负责视图交互，看板和拓扑位于 `galaxia-boards.js` 与 `galaxia-topology.js`。后端规划、执行、色散和 MCP 委派位于 `commands/stella/galaxia/`。
- `src/styles/main.css` 按层叠顺序引入各模块样式，修改样式时请定位到对应子文件。

## 2. 插件化与公共服务复用规范

1. **所有新增能力优先插件化**：遵循 Hub Plugin API v1（`src/plugins/<id>/manifest.js` + `index.js`），并在 `src/plugins/registry.js` 注册。
2. **克制独立侧栏页面**：辅助型或配置型插件（如 `spark`、`lumen`、`iris`、`galaxia`）**不声明 `"view"` 权限**，统一收敛在「插件」页设置抽屉与上下文嵌入式入口，避免侧栏膨胀。
3. **强制复用模型列表与公共服务**：
   - 任何需要选择模型的插件字段，一律声明 `picker: "gateway-model"`，并在自定义窗口中复用 `getService("modelGateway")?.models` 与 `createPopoverSelect`，严禁手写裸输入框或私自维护模型枚举。
   - 多 Agent 协作一律复用 **Galaxia**（`galaxia-starmap.js`、`galaxia.rs` 与 `galaxia_*` MCP 工具），禁止另起炉灶重复造轮子。

## 3. 右侧停靠侧栏与空间布局规范

1. **辅助与协作模块一律做成右侧停靠侧栏（Right-Side Docked Drawer）**：
   - **Lumen（项目级 / 会话级）**、**Galaxia 实时协作（含对话星图与项目星图）**、**项目文件与 Iris 架构图** 等信息模块，统一停靠在 `.harness-workspace` 右侧（参考 `#swarm-panel` 样式：圆角 12px、支持拖拽调宽、与主对话并排展示、不遮挡主对话），**禁止**做成局促小气泡或另弹全屏遮罩模态窗口。
   - 所有右侧停靠侧栏**必须**配备统一的 44px 顶栏（标题 + 快捷操作 + 刷新 + `×` 关闭按钮），并支持 **`Esc` 快捷键关闭**、退出时恢复原焦点；同一时刻右侧多个同类侧栏（如 `#lumen-panel` 与 `#swarm-panel`）互斥显示，避免挤压主对话。
2. **三级星图与 Project Hub 分层整合规范（复用 Galaxia）**：
   - **总星图（Stella 界面顶栏「✦ 总星图」切换）**：中心 Stella → 外圈所有项目（带 `← 退出星图` 与 `Esc` 返回 Stella 对话）；
   - **Project Hub（点击侧栏项目文件夹行进入）**：点击项目文件夹图标与名称打开 Project Hub 视图（主画布 = 全幅 **项目星图**，右侧停靠侧栏 = **`Lumen` | `Worktree`** 双页签，支持拖拽调宽与收起）；点击左侧折叠箭头（chevron）仅展开/收起对话列表。文件夹列表上方**不再放置**多余工具栏按钮（零 `.project-toolbar`）；
   - **对话星图（对话顶栏「Galaxia」进入）**：直接整合在右侧 **Galaxia 侧栏** 中展示，中心主代理 → 外圈子代理与 Dispersion 委派，**不再单独弹窗**。
3. **侧栏与对话区克制规范**：
   - 项目文件夹行保持纯净（仅折叠箭头 + 图标 + 名称 + `more` + 新建对话），不额外堆叠工具栏按钮行；
   - 对话正文与输入框保持纯净，不堆砌低频设置按钮（Spark 等零对话 UI 占位）。

## 4. 统一 Hook 管道与 MCP 注入规范

1. **所有上下文注入与生命周期联动收口在 `src-tauri/src/agent_hooks.rs`**：
   - `TurnStart`（`build_turn_context_hooks`）：统一注入 **Iris** 契约 + **全部 8 个 MCP 工具说明** + **Lumen** 状态 + **Mirage** 按问检索记忆。
   - `ToolCall`（`tool_with_args`）：统一触发外部自定义 Hook（不泄露 prompt 与工具参数）+ 内置 **Iris 实时编辑跟随**（`"iris-edit-intent"`）+ **Lumen 工作轨迹与架构标脏**。
   - `SessionStart` / `TurnEnd` / `SessionEnd`：统一驱动 Lumen 会话初始化、Git 刷新、按 `fill_mode` 自动模型填充及会话归档。
2. **自定义 Hooks 入口**：收敛在 `MCP Bridge` 视图的 `自定义 Hooks` 页签，不单独占侧栏按钮。
3. **Native 与 MCP 共享插件工具实现**：8 个插件工具的 schema、校验和执行统一在 `native_plugin_tools.rs`，MCP 仅负责 HTTP/JSON-RPC 传输；Native 不通过 MCP 发请求。原生调用必须绑定真实会话、项目工作树，且变更经当前对话逐次审批。
4. **内置 MCP 8 工具契约**（`astrism` 本地回环服务器）：
   - `galaxia_list_agents`、`galaxia_disperse`、`galaxia_handoff`
   - `lumen_get_state`、`lumen_update_state`
   - `mirage_search`
   - `iris_render`、`iris_edit_intent`
   - 任何新增或修改 MCP 工具必须同步更新 `src-tauri/src/mcp_bridge.rs`、`src-tauri/builtin_skills/astrism-galaxia-mcp/SKILL.md`、`src/scripts/views/bridge.js` 与对应单测。

## 5. 现有可复用 UI 基础设施（强制优先复用）

新增或改造前端界面前，先核对以下现成组件与工具，**严禁重复造轮子或使用丑陋的浏览器原生控件**：

| 能力 | 现成组件 / API | 位置 | 强制规范 |
| :--- | :--- | :--- | :--- |
| **下拉选择器** | `mountPopoverSelect(hostEl, { value, options, searchable, dropDirection, onChange })` | `src/scripts/popover-select.js` | **禁止**使用裸原生 `<select>`（插件设置页 `type: "select"` 与 `picker: "gateway-model"` 均已自动挂载 `mountPopoverSelect`） |
| **确认 / 提示弹窗** | `showConfirmDialog(...)`、`showAlertDialog(...)` | `src/scripts/ui-utils.js` | **禁止**调用 `window.confirm` / `window.alert` / `window.prompt` |
| **右键 / 浮层菜单** | `createContextMenuController()` | `src/scripts/ui-utils.js` | 统一复用焦点与定位管理，不手写裸绝对定位菜单 |
| **分段切换器** | `.theme-segmented` + `.theme-seg-btn` | `src/styles/composer-settings.css` | 二选一 / 三选一档位切换优先复用 |
| **平滑折叠与搜索高亮** | `attachSmoothHeight()`、`renderHighlightedMatch()`、`formatShortDateTime()`、`formatRelativeCountdown()` | `src/scripts/ui-utils.js` | 时间、高亮与折叠过渡统一复用 |
| **模型目录选择器** | `picker: "gateway-model"` / `getService("modelGateway")?.models` + `mountPopoverSelect` | `src/scripts/views/plugins.js`、`src/plugins/magpie/` | 严禁手写模型输入框或私自硬编码模型列表 |
| **矢量图标库** | `glyph(name, size)`、`icon(name, size)`、`iconButton(...)` | `src/scripts/plugins/packages.js`、`src/scripts/views/library-groups.js` | 新增插件图标统一登记在 `customLogos`，保证明暗双主题与 `currentColor` 一致 |
| **右侧停靠侧栏** | `#swarm-panel` / `.swarm-resizer`、`#lumen-panel`、`mountProjectLumenInto()` | `src/styles/galaxia-panel.css`、`src/scripts/views/lumen-popovers.js` | 所有右侧抽屉复用统一圆角 12px、44px 顶栏、拖拽调宽与互斥关闭规范 |
| **三级星图与项目主页** | `mountGalaxiaStarmap()`、`renderProjectHub()` | `src/scripts/views/galaxia-starmap.js`、`src/scripts/views/project-hub.js` | 统一复用星图引擎，不在其他页面另写拓扑图 |
| **头像与拟人立绘** | `matchAgentGijinka()`、`installHeadPortraits()`、`DEFAULT_CHIEF_AVATAR` | `src/scripts/views/gijinka-card.js`、`src/scripts/store.js` | 头像与拟人卡统一走登记表 |
| **对话渲染与公式** | `initChatDisplay()`、`latex-math.js`、`src/plugins/iris/` | `src/scripts/chat-display.js`、`src/scripts/latex-math.js` | Markdown、代码块、LaTeX 与 Iris 组件渲染统一复用 |
| **设计 Token** | `--surface-*`、`--ink*`、`--line*`、`--blue*`、`--gold`、`--success`、`--danger` | `src/styles/tokens.css` | 禁止硬编码纯黑/纯白导致暗色主题失效 |

## 6. 开发与验证基线

- 前端：全部改动 JS 文件须通过 `node --check`。
- 后端：须通过 `cargo test --manifest-path src-tauri/Cargo.toml --lib` 与 `cargo build --manifest-path src-tauri/Cargo.toml`。
- 样式：所有新增样式必须使用 `src/styles/tokens.css` 语义变量，保证明暗双主题清晰可读。
- Windows 兼容：`.bat`/`.cmd` 使用 CRLF；进程调用避免弹出黑窗（`CREATE_NO_WINDOW`）；CI 仅每日定时构建（`schedule`）与手动 `workflow_dispatch`。
