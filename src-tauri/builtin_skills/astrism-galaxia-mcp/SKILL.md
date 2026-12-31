---
name: astrism-galaxia-mcp
description: 使用 Astrism 内置 MCP 服务器（astrism）进行 Galaxia 多 Agent 并行色散委派（Dispersion）、专长移交（Handoff）、Lumen 项目状态查询、Mirage 混合记忆检索、Iris 三档可视化渲染与 Trail 文件修改实时追踪。
---

# Astrism Galaxia & MCP 协作指南

当你在 Astrism 面板中运行时，宿主会自动挂载名为 `astrism` 的本地回环 MCP 服务器（并注入 `ASTRISM_MCP_URL`、`ASTRISM_MCP_TOKEN`、`ASTRISM_SESSION_ID`，请勿在回复中泄露 `ASTRISM_MCP_TOKEN`）。

## 何时使用 / 何时不要使用

- **应该使用**：
  - 任务可拆分为 2 个以上相对独立的子模块（如：并行做前端修改 + 后端实现 + 测试审计，或多角度调研对比）→ 使用 `galaxia_disperse`。
  - 当前阶段已定位问题或完成前置分析，需要把后续工作完整移交给更擅长的专长 Agent 接管 → 使用 `galaxia_handoff`。
  - 在委派或移交前，需要确认本机哪些 Agent 已启用、已安装以及支持的 `thinking` / `permission_mode` → 先调用 `galaxia_list_agents`。
  - 需要了解当前项目的 Git 状态、活跃需求、工作轨迹与架构缓存 → 调用 `lumen_get_state`。
  - 在上下文压缩时（且 Lumen 未设为纯模型填充模式）→ 主动调用 `lumen_update_state` 更新项目级或会话级 Lumen。
  - 需要检索跨会话的历史偏好、约定、决策或项目经验 → 调用 `mirage_search`。
  - **修改任何代码或配置文件前** → **必须先调用 `iris_edit_intent`** 上报目标文件路径、行号范围与修改原因，驱动 Trail 在右侧面板实时跟随、定位并展示修改理由。
  - 需要向用户直观呈现指标卡片、对比表、进度条、柱状图/折线图、可筛选/可勾选交互面板或沙箱可视化 → 使用 `iris_render`。
- **不要过度使用**：
  - 单文件小改动、简单问答或一步即可完成的排查，直接自行完成，不要为了调用 Galaxia 而拆分任务。

## 标准协作流程

1. **先读上下文**：按需调用 `lumen_get_state` 获取项目现状，调用 `mirage_search` 检索历史约束；委派前先调 `galaxia_list_agents`。
2. **明确分工与写入边界**：用 `galaxia_disperse` 拆分子任务时，为每个任务标注 `files_boundary`，确保并行任务**不要同时修改同一个文件**。不确定时可传 `preview_only: true` 先生成色散预览。
3. **写自包含指令**：子 Agent 看不到你的完整对话历史。每个 `task` 或 `context` 必须写清：目标文件路径/符号、背景约束、明确产出要求与验收标准。
4. **改文件前上报意图**：在编辑文件之前，务必先调用 `iris_edit_intent`（传入 `path`、`line_start`、`line_end`、`reason`）。
5. **回收与验收**：委派或移交返回后，检查每个子任务的 `status`（`done` / `error` / `skipped`），核对代码一致性后再向用户总结。

## MCP 工具速查（共 8 个）

### 1. `galaxia_list_agents` — 查看可用本地 Agent

无参数 `{}`。返回当前已启用且可调度的本地 Agent 列表，包含 `agent_type`、`plugin_id`、`name`、`installed` 与 `capabilities`（权限模式、思考等级、流式与审批支持）。

```json
{}
```

### 2. `galaxia_disperse` — Dispersion 色散并行委派

并行派发 1–12 个自包含子任务，自动登记到当前会话的 Galaxia 实时观测面板（支持暂停、插话、中止或预览确认），全部结束后返回结构化结果数组。传 `preview_only: true` 时仅校验并返回预览，不实际启动子 Agent。

- 必填：`tasks`（1–12 项，每项必填 `agent`、`task`）
- 常用可选：
  - 顶层 `goal`：显示在 Galaxia 面板的协作总目标
  - 顶层 `cwd`：工作目录绝对路径（缺省继承当前会话项目目录）
  - 顶层 `session_id`：缺省自动从 `X-Hub-Session-Id` 路由
  - 顶层 `preview_only`：设为 `true` 仅生成色散计划预览，不执行
  - 子任务 `id`、`role`、`files_boundary`（字符串数组，声明写入文件边界）、`thinking`、`permission_mode`、`cwd`

```json
{
  "goal": "并行完成接口改造与回归测试检查",
  "preview_only": false,
  "tasks": [
    {
      "id": "t1",
      "agent": "codex",
      "role": "后端实现",
      "files_boundary": ["src-tauri/src/foo.rs"],
      "task": "修改 src-tauri/src/foo.rs，补齐参数校验逻辑并更新同文件单元测试。不要修改前端文件。",
      "thinking": "medium"
    },
    {
      "id": "t2",
      "agent": "claude",
      "role": "代码审查",
      "files_boundary": [],
      "task": "只读审查 src/scripts/views/bar.js 的事件绑定与内存泄漏风险，给出按严重度排序的问题清单，不要直接改文件。",
      "thinking": "medium"
    }
  ]
}
```

### 3. `galaxia_handoff` — 专长移交

将当前任务和交接上下文单路移交给另一位专长 Agent 接管，并在 Galaxia 面板记录 `handoff_chain`。

- 必填：`target_agent`、`context`
- 可选：`role`、`reason`、`thinking`、`permission_mode`、`session_id`、`cwd`

```json
{
  "target_agent": "claude",
  "role": "重构专家",
  "reason": "已完成根因定位，移交进行跨模块重构与文档整理",
  "context": "已完成定位：问题出在 src/foo.js 第 120 行的状态竞态。请将状态收敛到 store.js，保持现有导出 API 不变，并补充边界用例。"
}
```

### 4. `lumen_get_state` — 读取项目 Lumen 状态

读取当前项目的 Lumen 状态（`project_status`、`user_requirements`、`work_trail`、`arch_cache`）以及压缩后的提示词摘要。

- 可选：`cwd`（缺省自动继承当前会话项目目录）

```json
{}
```

### 5. `lumen_update_state` — 更新项目/会话 Lumen 状态

由 Agent 主动维护项目级（`scope: "project"`）或会话级（`scope: "session"`）Lumen 状态。若用户在 Lumen 设置中选择了 `model`（指定模型自动填充）模式，工具会跳过写入并返回提示；请仅在 `agent`（默认）或 `both` 模式下写入。

- 可选：
  - `scope`：`"project"`（默认）或 `"session"`
  - `cwd`：项目目录绝对路径（缺省继承当前会话项目目录）
  - `session_id`：会话 ID（缺省自动读取 `X-Hub-Session-Id`）
  - `summary`：跨会话滚动项目压缩上下文（目的、主要功能及实现、架构、决策约定、缺口；保留不变内容），或本次会话接续摘要；没有实质变化时省略
  - `goal`：仅 `scope: "session"` 有效，会话核心目标
  - `requirements`：数组 `{ id?, title, detail?, status: "active" | "done" | "paused" }`（按 `id` 或标题忽略大小写匹配更新，否则新增）
  - `trail_entry`：`{ title, detail?, files?, kind?: "git"|"edit"|"chat"|"galaxia"|"manual", actor? }`
  - `files`：仅 `scope: "session"` 有效，追加关联文件路径

```json
{
  "scope": "session",
  "goal": "完成 Lumen 双模式自动填充",
  "summary": "已实现 MCP 写入工具与模型合成接口，等待回归测试",
  "requirements": [
    { "title": "支持 Agent 自行更新 Lumen", "status": "done" }
  ],
  "trail_entry": {
    "title": "新增 lumen_update_state 工具",
    "files": ["src-tauri/src/mcp_bridge.rs"],
    "kind": "edit"
  }
}
```

### 6. `mirage_search` — Mirage 长期记忆混合检索

在 Mirage 长期记忆中进行本地零依赖混合检索（中英文混合分词 + BM25 + 时间衰减 + 置顶/置信度加权）。

- 必填：`query`
- 可选：`scope`（如 `global` / `codex` / `claude` / `stella`）、`category`、`limit`（1–50，默认 10）

```json
{
  "query": "Dispersion 确认模式 约定",
  "limit": 8
}
```

### 7. `iris_render` — 渲染 Iris 三档可视化组件

向当前对话流实时推送 Iris 可视化组件，总载荷 ≤ 256 MiB。支持三档渲染：
- `light`（默认）：原生声明式 `<ui-*>` 轻量组件或 `ui-spec` JSON（禁止 `<script>`、`<iframe>`、`on*`、内联 `style`）
- `standard`：增强交互组件（可筛选/排序表格、Tab、清单、表单），按 `session_id + widget_id` 持久化状态
- `boost`：受限沙箱 HTML（通过 `html` 参数传入），前端在 `<iframe sandbox="allow-scripts">` 严格 CSP 中渲染并通过 `postMessage` 桥接主题与动作

- 可选：`tier`（`"light" | "standard" | "boost"`）、`widget_id`、`title`、`spec`、`markup`、`html`、`session_id`
- `spec`、`markup`、`html` 至少提供其一；若返回插件 `iris` 已停用，直接回退为标准 Markdown 输出。

```json
{
  "tier": "light",
  "title": "Galaxia 执行概览",
  "markup": "<ui-card title=\"并行任务汇总\" tone=\"blue\"><ui-metrics><ui-metric label=\"完成\" value=\"2/2\" tone=\"success\"/><ui-metric label=\"耗时\" value=\"18s\"/></ui-metrics><ui-table title=\"子任务状态\" columns=\"任务,Agent,状态\"><ui-row cells=\"后端实现,codex,done\"/><ui-row cells=\"代码审查,claude,done\"/></ui-table></ui-card>"
}
```

### 8. `iris_edit_intent` — 修改文件前意图上报

**在修改任何文件之前**调用此工具上报修改目标与原因，驱动 Trail 在右侧文件面板自动打开文件、跳转高亮行号并展示修改原因浮条，同时写入 Lumen 工作轨迹并标记架构缓存为 dirty。

- 必填：`path`（目标文件路径）
- 可选：`line_start`、`line_end`（1-based 行号）、`reason`（简要说明为何修改）、`agent`、`session_id`、`cwd`

```json
{
  "path": "src-tauri/src/mcp_bridge.rs",
  "line_start": 1005,
  "line_end": 1075,
  "reason": "重命名 hub_ui_render 为 iris_render 并支持 tier 与 html 载荷",
  "agent": "codex"
}
```

## 常见避坑

- **目标未安装或已停用**：先调 `galaxia_list_agents`；若某 Agent 返回 `error`，改派其他可用 Agent 或自行完成。
- **用户中止（`skipped`）**：Galaxia 面板允许用户中途暂停或中止，遇到 `skipped` 不要静默重试，应向用户说明当前进度。
- **权限模式越界**：`permission_mode` 必须匹配 `galaxia_list_agents` 返回的 `capabilities`，不确定时省略该字段以继承默认配置。
