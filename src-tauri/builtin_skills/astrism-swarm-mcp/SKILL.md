---
name: astrism-swarm-mcp
description: 使用 Astrism 内置 MCP 服务器（astrism）进行多 Agent Swarm 并行委派、专长移交（Handoff）、可用协作者探测与 Intelligent UI 交互式组件渲染。
---

# Astrism Swarm & MCP 协作指南

当你在 Astrism 面板中运行时，宿主会自动挂载名为 `astrism` 的本地回环 MCP 服务器（并注入 `ASTRISM_MCP_URL`、`ASTRISM_MCP_TOKEN`、`ASTRISM_SESSION_ID`，请勿在回复中泄露 `ASTRISM_MCP_TOKEN`）。

## 何时使用 / 何时不要使用

- **应该使用**：
  - 任务可拆分为 2 个以上相对独立的子模块（如：并行做前端修改 + 后端实现 + 测试审计，或多角度调研对比）→ 使用 `hub_delegate_agent`。
  - 当前阶段已定位问题或完成前置分析，需要把后续工作完整移交给更擅长的专长 Agent 接管 → 使用 `hub_handoff_agent`。
  - 在委派或移交前，需要确认本机哪些 Agent 已启用、已安装以及支持的 `thinking` / `permission_mode` → 先调用 `hub_list_agents`。
  - 需要向用户直观呈现指标卡片、对比表、进度条、柱状图/折线图、折叠详情或本地交互表单 → 使用 `hub_ui_render`。
- **不要过度使用**：
  - 单文件小改动、简单问答或一步即可完成的排查，直接自行完成，不要为了调用 Swarm 而拆分任务。

## 标准协作流程

1. **先探测能力**：首次委派/移交前调用 `hub_list_agents`，只选择 `installed: true` 且已启用的 `agent_type`。
2. **明确分工与写入边界**：拆分子任务时，确保并行任务**不要同时修改同一个文件**（例如：一个只读审查/写测试方案，另一个修改实现；或按独立目录切分）。
3. **写自包含指令**：子 Agent **看不到**你的完整对话历史。每个 `task` 或 `context` 必须写清：目标文件路径/符号、背景约束、明确产出要求与验收标准。
4. **回收与验收**：委派或移交返回后，检查每个子任务的 `status`（`done` / `error` / `skipped`），核对代码一致性后再向用户总结。

## MCP 工具速查

### 1. `hub_list_agents` — 查看可用本地 Agent

无参数 `{}`。返回当前已启用且可调度的本地 Agent 列表，包含 `agent_type`、`plugin_id`、`name`、`installed` 与 `capabilities`（权限模式、思考等级、流式与审批支持）。

```json
{}
```

### 2. `hub_delegate_agent` — Swarm 并行委派（Manager 模式）

并行派发 1–12 个自包含子任务，自动登记到当前会话的 Swarm 实时观测面板（支持用户暂停、插话或中止），全部结束后返回结构化结果数组。

- 必填：`tasks`（1–12 项，每项必填 `agent`、`task`）
- 常用可选：
  - 顶层 `goal`：显示在 Swarm 面板的协作总目标
  - 顶层 `cwd`：工作目录绝对路径（缺省继承当前会话项目目录）
  - 顶层 `session_id`：缺省自动从 `X-Hub-Session-Id` 路由，通常无需填写
  - 子任务 `id`（短标识如 `t1`）、`role`（角色名如 `安全审计`）、`thinking`（如 `low`/`medium`/`high`/`max`/`xhigh`）、`permission_mode`（须在目标 Agent 支持范围内）、`cwd`（单任务目录覆写）

```json
{
  "goal": "并行完成接口改造与回归测试检查",
  "tasks": [
    {
      "id": "t1",
      "agent": "codex",
      "role": "后端实现",
      "task": "修改 src-tauri/src/foo.rs，补齐参数校验逻辑并更新同文件单元测试。不要修改前端文件。",
      "thinking": "medium"
    },
    {
      "id": "t2",
      "agent": "claude",
      "role": "代码审查",
      "task": "只读审查 src/scripts/views/bar.js 的事件绑定与内存泄漏风险，给出按严重度排序的问题清单，不要直接改文件。",
      "thinking": "medium"
    }
  ]
}
```

### 3. `hub_handoff_agent` — 专长移交（Handoff 模式）

将当前任务和交接上下文单路移交给另一位专长 Agent 接管，并在 Swarm 面板记录 `handoff_chain`。

- 必填：`target_agent`、`context`（必须自包含：已完成进展、关键文件路径与符号、约束条件、待完成目标）
- 可选：`role`、`reason`、`thinking`、`permission_mode`、`session_id`、`cwd`

```json
{
  "target_agent": "claude",
  "role": "重构专家",
  "reason": "已完成根因定位，移交进行跨模块重构与文档整理",
  "context": "已完成定位：问题出在 src/foo.js 第 120 行的状态竞态。请将状态收敛到 store.js，保持现有导出 API 不变，并补充边界用例。"
}
```

### 4. `hub_ui_render` — 渲染 Intelligent UI 交互组件

向当前对话流实时推送原生交互式 UI 组件（无 `<iframe>`、禁止 `<script>` / `on*` / 内联 `style`），`spec` 与 `markup` 至少提供其一，总载荷 ≤ 64 KiB。`session_id` 缺省自动路由。

- 支持的标签：`<ui-card>`、`<ui-metrics>`、`<ui-metric>`、`<ui-table>`、`<ui-row>`、`<ui-collapse>`、`<ui-form>`、`<ui-input>`、`<ui-button>`、`<ui-progress>`、`<ui-chart>`（`type="bar|sparkline"`）。
- 若返回 `intelligent-ui 已停用` 错误，直接回退为标准 Markdown 输出即可。

```json
{
  "title": "Swarm 执行概览",
  "markup": "<ui-card title=\"并行任务汇总\" tone=\"blue\"><ui-metrics><ui-metric label=\"完成\" value=\"2/2\" tone=\"success\"/><ui-metric label=\"耗时\" value=\"18s\"/></ui-metrics><ui-table title=\"子任务状态\" columns=\"任务,Agent,状态\"><ui-row cells=\"后端实现,codex,done\"/><ui-row cells=\"代码审查,claude,done\"/></ui-table></ui-card>"
}
```

## 常见避坑

- **目标未安装或已停用**：先调 `hub_list_agents`；若某 Agent 返回 `error`，改派其他可用 Agent 或自行完成。
- **用户中止（`skipped`）**：Swarm 面板允许用户中途暂停或中止，遇到 `skipped` 不要静默重试，应向用户说明当前进度。
- **权限模式越界**：`permission_mode` 必须匹配 `hub_list_agents` 返回的 `capabilities`，不确定时省略该字段以继承默认配置。
