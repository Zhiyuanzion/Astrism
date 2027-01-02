import { serviceFor } from "./plugins/services.js";
import { resolveAgentDef } from "../plugins/agents/shared.js";
import { DEFAULT_CHIEF_AVATAR, readLocalConfig, writeLocalConfig } from "./store.js";

const tauriGlobal = () => window.__TAURI__;
export const isTauriEnv = () => Boolean(tauriGlobal()?.core?.invoke);

const mockEventListeners = new Map();

let mockTerminalSequence = 0;
let mockTerminalWatch = null;
const mockState = {
  folders: [
    { id: 1, name: "demo-game", path: "D:\\code\\demo-game", git_branch: "main", default_agent_type: "pi", alias: null },
    { id: 2, name: "example-app", path: "D:\\code\\example-app", git_branch: "master", default_agent_type: "codex", alias: null },
  ],
  agents: [
    { agent_type: "pi", name: "Pi", available: true, enabled: true },
    { agent_type: "codex", name: "Codex", available: true, enabled: true },
    { agent_type: "antigravity", name: "Antigravity", available: true, enabled: true },
    { agent_type: "omp", name: "OMP", available: true, enabled: true },
  ],
  automations: [
    { id: "auto-1", name: "每日依赖检查", cron: "0 9 * * *", enabled: true, last_status: "ok" },
  ],
  tasks: [
    { id: "task-1", title: "补全 Harness 单元测试", status: "in_progress", folder_id: 1 },
    { id: "task-2", title: "排查 aria2 secret 配置", status: "pending", folder_id: 2 },
  ],
  canvases: [
    { id: "board-1", title: "系统架构草图", updated_at: "2026-12-07T18:00:00Z" },
  ],
  agentSessions: [],
  mcpStatus: {
    state: "running",
    listening: true,
    socket_path: "\\\\.\\pipe\\herdr-panel-50160",
    tool_groups: [
      { key: "delegation", enabled: true },
      { key: "feedback", enabled: true },
      { key: "ask", enabled: true },
      { key: "sessions", enabled: true },
      { key: "automations", enabled: false },
    ],
  },
  skills: [
    { id: "skill-ui", name: "game-ui-design", scope: "global" },
    { id: "skill-research", name: "deep-research", scope: "global" },
  ],
  sessions: [
    {
      id: "t11",
      title: "活跃终端 (pwsh)",
      agent: "pwsh",
      model: null,
      status: "idle",
      project: "D:\\code\\demo-game",
      is_live: true,
      updated_at: "12-08 10:15",
      labels: {},
    },
    {
      id: "t12",
      title: "Refactor auth middleware",
      agent: "codex",
      model: "gpt-6.2-sol",
      status: "working",
      project: "D:\\code\\demo-game",
      is_live: true,
      updated_at: "12-08 09:40",
      labels: { agent: "codex" },
      read_text: "请检查认证中间件并跑通单元测试\n已完成检查：10/10 单元测试通过。auth_middleware 的 token 解析与超时逻辑均已覆盖。\n",
    },
    {
      id: "t13",
      title: "临时验证正则与 JSON 转换",
      agent: "pi",
      model: "opencode-zen-free/seaglass-alpha-free",
      status: "idle",
      project: "D:\\code\\chat-sessions",
      is_live: true,
      updated_at: "12-07 18:20",
      labels: { agent: "pi" },
    },
    {
      id: "t8",
      title: "TAC 试验记录分析",
      agent: "agy",
      model: "gemini-4-neon",
      status: "finished (exited)",
      project: "D:\\code\\example-app",
      is_live: false,
      updated_at: "12-06 11:20",
      labels: { agent: "agy" },
    },
  ],
  conversationDetail: {
    id: "01a24f27-f2bb-7250-9bbd-1bf25b2a71b8",
    title: "Refactor auth middleware & verify prefill",
    agent_type: "pi",
    model: "opencode-zen-free/seaglass-alpha-free",
    total_turns: 2,
    turns: [
      {
        id: "turn-0",
        role: "user",
        timestamp: "2026-12-07T12:50:10Z",
        blocks: [
          { type: "text", block_type: "text", text: "检查认证中间件并跑通单元测试", is_error: false },
        ],
      },
      {
        id: "turn-1",
        role: "assistant",
        timestamp: "2026-12-07T12:55:24Z",
        blocks: [
          {
            block_type: "thinking",
            text: "先定位 middleware 目录与已有测试文件，确认 cargo test 命令正常。\n检查 JWT 解析边界和过期时间容差。",
            is_error: false,
          },
          {
            block_type: "tool_use",
            tool_use_id: "t0",
            tool_name: "read_file",
            input_preview: "{\"path\":\"src/middleware/auth.rs\"}",
            is_error: false,
          },
          {
            block_type: "tool_result",
            tool_use_id: "t0",
            output_preview: "pub fn verify_token(token: &str) -> Result<Claims, AuthError> { ... }",
            is_error: false,
          },
          {
            block_type: "tool_use",
            tool_use_id: "t1",
            tool_name: "edit_file",
            input_preview: "{\"path\":\"src/middleware/auth.rs\"}",
            is_error: false,
          },
          {
            block_type: "tool_result",
            tool_use_id: "t1",
            output_preview: "Applied 1 edit to src/middleware/auth.rs",
            is_error: false,
          },
          {
            block_type: "tool_use",
            tool_use_id: "t2",
            tool_name: "bash",
            input_preview: "{\"command\":\"cargo test --workspace\"}",
            is_error: false,
          },
          {
            block_type: "tool_result",
            tool_use_id: "t2",
            output_preview: "test result: ok. 10 passed; 0 failed",
            is_error: false,
          },
          {
            block_type: "text",
            text: "已完成检查：**10/10** 单元测试通过。`auth_middleware` 的 token 解析与超时逻辑均已覆盖。",
            is_error: false,
          },
        ],
      },
    ],
  },
  stella: {
    chief_name: "Stella",
    chief_avatar: DEFAULT_CHIEF_AVATAR,
    brain_model: "",
    brain_reasoning_effort: null,
    brain_agent: "antigravity",
    brain_terminal_id: null,
    messages: [],
    missions: [],
    memories: [
      {
        id: "mem-1",
        tag: "架构偏好",
        content: "改动后运行 cargo test 与 node --check，并记录验证范围。",
        pinned: true,
        created_at_ms: Date.now() - 3600_000,
      },
      {
        id: "mem-2",
        tag: "协作规范",
        content: "Galaxia 群聊中可通过 @codex / @antigravity / @pi / @omp 拉起成员接力回复。",
        pinned: true,
        created_at_ms: Date.now() - 2400_000,
      },
      {
        id: "mem-3",
        tag: "下载偏好",
        content: "aria2 默认线程设为 16，浏览器扩展需同步填入 rpc-secret。",
        pinned: false,
        created_at_ms: Date.now() - 1200_000,
      },
    ],
    schedules: [
      {
        id: "sched-1",
        name: "每日额度与磁盘巡检",
        kind: "agent",
        target: "antigravity",
        payload: "检查今日各模型额度消耗与工作区待办状态",
        interval_minutes: 1440,
        enabled: false,
        last_run_ms: null,
        next_run_ms: Date.now() + 86400_000,
        last_status: "待启用",
      },
    ],
    swarm_rooms: [
      {
        id: "room-main",
        title: "核心协作群",
        goal: "前后端协同联调与代码审查",
        project_dir: "D:\\code\\demo-game",
        relay_enabled: true,
        created_at_ms: Date.now() - 7200_000,
        updated_at_ms: Date.now() - 120_000,
        members: [
          { agent_type: "antigravity", display_name: "Antigravity", role: "", model: "gemini-4-neon", reasoning_effort: "medium", terminal_id: null, status: "waiting" },
          { agent_type: "codex", display_name: "Codex", role: "", model: "gpt-6.2-sol", reasoning_effort: "high", terminal_id: null, status: "waiting" },
          { agent_type: "pi", display_name: "Pi", role: "", model: "opencode-zen-free/seaglass-alpha-free", reasoning_effort: null, terminal_id: null, status: "waiting" },
        ],
        messages: [
          {
            id: "sm-1",
            sender_type: "agent",
            sender_name: "Antigravity",
            agent_type: "antigravity",
            content: "群聊消息板已就绪。各成员上下文独立，仅共用项目目录 `D:\\code\\demo-game`。@codex 请协助核对后端接口字段，@pi 准备回归脚本。",
            mentions: ["codex", "pi"],
            proactive: true,
            timestamp_ms: Date.now() - 300_000,
          },
          {
            id: "sm-2",
            sender_type: "agent",
            sender_name: "Codex",
            agent_type: "codex",
            content: "收到，已完成 `folderId` 与 `conversationId` 对齐检查，接口响应正常。",
            mentions: ["antigravity"],
            proactive: true,
            timestamp_ms: Date.now() - 120_000,
          },
        ],
      },
    ],
  },
  docs: {
    soul_md: "# SOUL.md — Stella 人格与准则\n\n- **身份**: Stella，个人 AI 搭档（私人参谋 + 工程协调者）。\n- **表达**: 结论先行、短句为主、中文汇报、技术标识符保留英文。\n- **边界**: 只在需要并行编排或修改系统状态时产出方案供确认；日常提问直接作答。",
    agents_md: "# 协作规则\n\n根据用户目标和已启用的成员安排协作。未指定职责时不按 Agent 类型分配工作。群聊中可用 @成员显示名 点名。",
    user_md: "# USER.md — 操作者档案\n\n- 偏好简洁中文汇报。\n- 下载工具: aria2 (:6800)，网关: Magpie (:3425)，控制面: Herdr。",
    memory_md: "# MEMORY.md — 自动同步长期记忆\n\n- [架构偏好] (置顶) 改动后运行 cargo test 与 node --check，并记录验证范围。\n",
    docs_dir: "Mock:/AppData/local.astrism/orchestrator",
  },
};

// Preview creation and later additions follow the same member defaults.
function appendPreviewGalaxiaMember(members, spec) {
  const requested = String(spec.agent_type || "").trim();
  if (!requested) return;
  const def = resolveAgentDef(requested);
  const type = def?.galaxiaAgentType || requested;
  const base = def?.name || type;
  let id = type;
  for (let n = 2; members.some(m => (m.id || m.agent_type).toLowerCase() === id.toLowerCase()); n++) {
    id = `${type}-${n}`;
  }
  let name = String(spec.display_name || "").trim();
  if (!name) {
    name = base;
    for (let n = 2; members.some(m => m.display_name.toLowerCase() === name.toLowerCase()); n++) {
      name = `${base} ${n}`;
    }
  }
  members.push({
    id, agent_type: type, display_name: name,
    role: String(spec.role || "").trim(),
    avatar: String(spec.avatar || "").trim() || null,
    model: String(spec.model || "").trim() || null,
    reasoning_effort: String(spec.reasoning_effort || "").trim() || null,
    terminal_id: null, status: "waiting",
  });
}

function emitMock(eventName, payload) {
  const set = mockEventListeners.get(eventName);
  if (!set) return;
  for (const cb of set) {
    cb({ payload });
  }
}

const previewTraces = [];
let previewId = 0;
function recordPreview(args, session, reply) {
  const prompt = String(args.prompt || "");
  const now = Date.now();
  previewTraces.unshift({
    id: "preview-" + (++previewId), caller:"chat", agent:session?.agent || "浏览器预览",
    transport:"浏览器模拟 · 未调用模型", status:"ok", started_at_ms:now,
    cwd:session?.cwd, prompt_preview:prompt.slice(0,180), prompt_chars:[...prompt].length,
    injected_chars:0, reply_chars:[...reply].length, duration_ms:0, stages:[],
  });
  if (previewTraces.length > 80) previewTraces.pop();
  emitMock("hub-agent-trace-updated", {});
}

function collaborationCommand(owner, command, params = {}) {
  return isTauriEnv() ? invokeCmd("plugin_invoke", {id:owner, command, params}) : invokeCmd(command, params);
}
async function invokeCmd(cmd, args = {}) {
  if (isTauriEnv()) {
    return tauriGlobal().core.invoke(cmd, args);
  }
  if (["herdr_stage_attachment", "herdr_read_attachment", "herdr_read_local_image", "herdr_save_attachment", "herdr_put_attachment"].includes(cmd) ||
      (["herdr_agent_send", "herdr_continue_agent_session"].includes(cmd) && args.attachments?.length)) {
    throw new Error("浏览器预览不能上传或读取本机附件，请使用 Panel 桌面客户端。");
  }
  switch (cmd) {
    case "project_files_save":
      throw Error("请在 Astrism 桌面客户端中保存项目源码。");
    case "project_editor_dirty":
      return null;
    case "project_lsp_discover":
    case "project_lsp_query":
      throw Error("请在 Astrism 桌面客户端中检查本地语言服务器。");
    case "project_terminal_commands":
    case "project_terminal_open":
    case "project_terminal_action":
      throw new Error("浏览器预览无法使用本机终端，请在 Astrism 桌面应用打开。");
    case "agent_engine_list_traces":
      return previewTraces.slice();
    case "agent_engine_clear_traces":
      previewTraces.length = 0;
      emitMock("hub-agent-trace-updated", {});
      return null;
    case "hub_mcp_info":
      return { running:false, preview:true, tools:["iris_render","galaxia_list_agents","galaxia_disperse","galaxia_handoff"], recent:[] };
    case "hub_agent_hooks":
      if (!args.rules) return {rules:{}, recent:[]};
      throw Error("请在桌面端配置本地 Hook");
    case "hub_review":
    case "hub_worktrees":
      throw Error("请在桌面端操作 Git 工作树");
    case "herdr_approvals_pending":
      return [];
    case "herdr_approval_resolve":
      throw new Error("浏览器预览没有连接本地审批通道。");
    case "hub_focus_window":
      return null;
    case "hub_copy_text":
      if (!navigator.clipboard?.writeText) throw Error("浏览器不支持复制，请使用桌面客户端");
      return navigator.clipboard.writeText(args.text);
    case "hub_get_window_state":
      return { maximized: false, focused: true };
    case "hub_pick_folder":
      return args.defaultDir ? String(args.defaultDir).trim() : "D:\\code\\selected-folder";
    case "hub_set_theme":
      return null;
    case "hub_load_config":
      return readLocalConfig();
    case "hub_save_config": {
      const merged = { ...readLocalConfig(), ...args.config };
      writeLocalConfig(merged);
      return merged;
    }
    case "model_gateway":
      return (await import("./views/model-gateway-preview.js")).gatewayPreview(args.action,args.params || {});
    case "plugin_list":
    case "plugin_configure":
    case "plugin_invoke":
      return (await import("../plugins/preview.js")).invokePreview(cmd,args);
    case "herdr_agent_list":
      return mockState.agentSessions;
    case "herdr_agent_create": {
      const now = Date.now();
      const session = {
        id: `chat-${now % 100000}`,
        agent: String(args.agent || "pi"),
        cwd: String(args.cwd || "D:\\code\\mock"),
        agent_session_id: `hub-${now % 1000000}`,
        model: args.model ?? null,
        thinking: args.thinking ?? null,
        title: args.title || `${args.agent} · mock`,
        created_ms: now,
        updated_ms: now,
      };
      mockState.agentSessions.unshift(session);
      return session;
    }
    case "herdr_agent_switch": {
      const source=mockState.agentSessions.find(s=>s.id===args.sessionId);
      if(!source)throw Error("会话不存在");
      const now=Date.now(),id="chat-switch-"+now;
      const session={...source,id,agent:args.agent,model:args.model,thinking:args.thinking,
        agent_session_id:"hub-"+id,created_ms:now,updated_ms:now,
        handoff:{previous_id:source.id,conversation_id:source.handoff?.conversation_id||source.id,sent:false}};
      mockState.agentSessions.unshift(session);
      return session;
    }
    case "herdr_agent_delete":
      mockState.agentSessions = mockState.agentSessions.filter((s) => s.id !== args.id);
      return null;
    case "herdr_list_ui_widgets":
      return [];
    case "herdr_agent_rename": {
      const s = mockState.agentSessions.find((x) => x.id === args.id);
      if (s) s.title = String(args.title || s.title);
      return null;
    }
    case "aureole_side_chat":
      return { reply: `[Mock] 旁聊：${String(args.prompt || "")}`, actual_model: args.model };
    case "herdr_agent_send": {
      const sid = args.sessionId;
      const sess = mockState.agentSessions.find((x) => x.id === sid);
      if (sess) { sess.model = args.model ?? sess.model; sess.thinking = args.thinking ?? sess.thinking; sess.updated_ms = Date.now(); }
      setTimeout(() => {
        emitMock("herdr-log", {
          session_id: sid,
          seq: null,
          kind: "prompt",
          content: String(args.prompt || ""),
          timestamp_ms: Date.now(),
        });
        emitMock("herdr-log", {
          session_id: sid,
          seq: null,
          kind: "assistant",
          content: `[Mock] 已收到：${String(args.prompt || "").slice(0, 40)}（模型 ${args.model || sess?.model || "默认"} / 思考 ${args.thinking || sess?.thinking || "默认"}）`,
          timestamp_ms: Date.now(),
          raw: { agent_meta: { model: args.model || "magpie/workbuddy/minimax-m3.1-flash", thinking: args.thinking || "low", cost: 0.0002, tools: [] } },
        });
      }, 400);
      const reply = `[Mock] 已收到：${String(args.prompt || "").slice(0, 40)}`;
      recordPreview(args,sess,reply);
      return { reply, actual_model: args.model || "magpie/workbuddy/minimax-m3.1-flash", actual_thinking: args.thinking || "low", cost_usd: 0.0002, tools: [], mode: "json" };
    }
    case "herdr_agent_slash_commands": {
      const a = String(args.agent || "").toLowerCase();
      const base = [
        { cmd: "/model", desc: "切换模型（面板处理）", panel: true, source: "panel" },
        { cmd: "/thinking", desc: "设置思考强度（面板处理）", panel: true, source: "panel" },
        { cmd: "/new", desc: "新建会话（面板处理）", panel: true, source: "panel" },
        { cmd: "/compact", desc: "压缩当前上下文", panel: false, usage: "/compact [instructions]", source: "builtin" },
      ];
      if (a.includes("claude")) {
        return [
          ...base,
          { cmd: "/review", desc: "审查当前代码变更", panel: false, source: "builtin" },
          { cmd: "/clear", desc: "清空当前会话上下文", panel: false, source: "builtin" },
          { cmd: "/cost", desc: "查看 Token 与费用统计", panel: false, source: "builtin" },
          { cmd: "/doctor", desc: "检查本机配置健康状态", panel: false, source: "builtin" },
          { cmd: "/workflow-authoring", desc: "工作流编写规范与模板", panel: false, source: "skill" },
        ];
      }
      if (a.includes("codex")) {
        return [
          ...base,
          { cmd: "/diff", desc: "查看工作区 diff", panel: false, source: "builtin" },
          { cmd: "/review", desc: "审查当前改动", panel: false, source: "builtin" },
          { cmd: "/approvals", desc: "查看审批策略", panel: false, source: "builtin" },
        ];
      }
      return [
        ...base,
        { cmd: "/session", desc: "查看当前会话统计", panel: false, source: "builtin" },
        { cmd: "/copy", desc: "复制上一条助手消息", panel: false, source: "builtin" },
        { cmd: "/export", desc: "导出会话", panel: false, usage: "/export [path]", source: "builtin" },
        { cmd: "/name", desc: "设置会话显示名", panel: false, usage: "/name [name]", source: "builtin" },
        { cmd: "/workflow-authoring", desc: "工作流编写技能", panel: false, source: "skill" },
      ];
    }
    case "herdr_agent_mentions": {
      const a = String(args.agent || "claude").toLowerCase();
      const items = [
        { id: "astrism", label: "astrism", kind: "mcp", desc: "内置回环 MCP 服务（Galaxia/UI）", source: "mcp" },
      ];
      if (a.includes("claude")) {
        items.unshift(
          { id: "context7", label: "context7", kind: "mcp", desc: "文档检索 MCP 服务", source: "claude.json" },
          { id: "workflow-authoring", label: "workflow-authoring", kind: "skill", desc: "工作流编写技能", source: "claude/skills" },
        );
      } else if (a.includes("codex")) {
        items.unshift(
          { id: "playwright", label: "playwright", kind: "mcp", desc: "浏览器自动化 MCP 服务", source: "codex/config.toml" },
          { id: "codex-review", label: "codex-review", kind: "skill", desc: "代码审查技能", source: "codex/skills" },
        );
      } else if (a.includes("omp")) {
        items.unshift(
          { id: "omp-hooks", label: "omp-hooks", kind: "extension", desc: "OMP 扩展", source: "omp/extensions" },
        );
      } else if (a.includes("pi")) {
        items.unshift(
          { id: "pi-subagents", label: "pi-subagents", kind: "extension", desc: "Pi 子代理扩展", source: "pi/extensions" },
        );
      }
      return { agent: a || "claude", items };
    }
    case "herdr_agent_catalog": {
      const def = resolveAgentDef(args.agent);
      const plugins = await (await import("../plugins/preview.js")).invokePreview("plugin_list", {});
      if (def && plugins.find(p => p.id === "agent-" + def.key)?.installed === false)
        throw new Error("请先在插件市场下载此适配器");
      const lv = ["off", "minimal", "low", "medium", "high", "xhigh", "max"];
      return {
        models: [
          { id: "magpie/workbuddy/minimax-m3.1-flash", label: "minimax-m3.1-flash", sub: "magpie · 1M", thinking: lv.slice(2) },
          { id: "magpie/workbuddy/minimax-m4", label: "minimax-m4", sub: "magpie · 1M", thinking: lv.slice(2) },
          { id: "magpie/workbuddy/deepseek-v4.1-flash", label: "deepseek-v4.1-flash", sub: "magpie · 300K", thinking: lv.slice(1) },
          { id: "magpie/codex/gpt-6.2-sol", label: "gpt-6.2-sol", sub: "magpie · 500K", thinking: lv.slice(3) },
          { id: "magpie/agy-cli/gemini-4-hydrogen", label: "gemini-4-hydrogen", sub: "magpie · 1M", thinking: lv.slice(3) },
          { id: "magpie/doubao-glm-5-3", label: "glm-5-3", sub: "magpie · 300K", thinking: lv.slice(3) },
        ],
        thinking_embedded: false,
        source: args.agent === "native" ? "Magpie · Aureole (mock)" : "pi --list-models (mock)",
      };
    }
    case "herdr_open_agent_native":
      throw new Error("浏览器预览模式无法唤起本地终端，请在 Tauri 桌面客户端中点击打开。");
    case "herdr_status":
      return {
        online: true,
        version: "0.1.21-mock",
        core_name: "mock-core",
        live: mockState.sessions.filter((s) => s.is_live).length,
        finished: 0,
      };
    case "herdr_list_terminals":
      return mockState.sessions.map(row => {
        row.instance_id ||= "preview-" + (++mockTerminalSequence);
        return {...row};
      });
    case "herdr_get_transcript":
      return { available: false, agent: "pi", activity: "", reason: "mock 预览无转录" };
    case "herdr_activity_scan":
      return [];
    case "herdr_list_agent_sessions":
    case "herdr_message_pages":
      return [];
    case "herdr_agent_history_delete":
      return null;
    case "herdr_list_agents": {
      const rows = [
        { agent_type: "pi", name: "Pi", available: true, enabled: true, executable: "pi", configured_model: "magpie/workbuddy/deepseek-v4.1-flash", configured_thinking: "max" },
        { agent_type: "codex", name: "Codex", available: true, enabled: true, executable: "codex", configured_model: "gpt-6.3-astra", configured_thinking: "high" },
        { agent_type: "antigravity", name: "Antigravity", available: true, enabled: true, executable: "agy", configured_model: "Gemini 4 Hydrogen (Low)", configured_thinking: null },
        { agent_type: "omp", name: "OMP", available: true, enabled: true, executable: "omp", configured_model: "magpie/workbuddy/glm-5.3-flash", configured_thinking: "high" },
        { agent_type: "claude", name: "Claude", available: true, enabled: true, executable: "claude", configured_model: null, configured_thinking: null },
        { agent_type: "dsh", name: "DSH", available: true, enabled: true, executable: "dsh", configured_model: null, configured_thinking: null },
        { agent_type: "kimi", name: "Kimi Code", available: true, enabled: true, executable: "kimi", transport: "acp", configured_model: null, configured_thinking: null },
        { agent_type: "native", name: "Aureole", available: true, enabled: true, executable: null, transport: "builtin", configured_model: "magpie/workbuddy/deepseek-v4.1-flash", configured_thinking: null },
      ];
      const plugins = await (await import("../plugins/preview.js")).invokePreview("plugin_list", {});
      return rows.map(row => {
        const plugin = plugins.find(p => p.id === "agent-" + resolveAgentDef(row.agent_type)?.key);
        return {...row, installed:plugin?.installed !== false,
          enabled:plugin?.enabled !== false, available:plugin?.installed !== false};
      });
    }
    case "herdr_set_agent_enabled": {
      const def = resolveAgentDef(args.agent);
      if (def) await (await import("../plugins/preview.js")).invokePreview("plugin_configure", {id:"agent-"+def.key,enabled:args.enabled});
      return { ok: true, agent: args.agent, enabled: args.enabled };
    }
    case "herdr_add_custom_agent":
      return { ok: true, id: String(args.name || "custom").toLowerCase().replace(/[^a-z0-9]+/g, "-") };
    case "herdr_remove_custom_agent":
      return { ok: true };
    case "herdr_get_agent_session":
      return { available: false, reason: "mock 预览无转录" };
    case "herdr_get_chat_transcript":
      return { available: false, reason: "mock 预览无转录" };
    case "herdr_continue_agent_session":
      recordPreview(args,null,"mock 回复");
      return { reply: "mock 回复", agent_session_id: "mock", mode: "text" };
    case "herdr_get_conversation": {
      const term = mockState.sessions.find((s) => s.id === args.terminal) || {};
      const text =
        term.read_text || `Mock 终端 ${term.id || "?"} 的屏幕+历史输出。\nPS D:\\>`;
      return {
        id: term.id || "t0",
        title: term.title || "Mock 终端",
        agent_type: term.agent || "agent",
        model: term.model ?? null,
        total_turns: 1,
        turns: [
          {
            id: "turn-0",
            role: "assistant",
            timestamp: term.updated_at ?? null,
            blocks: [
              {
                block_type: "text",
                text,
                tool_use_id: null,
                tool_name: null,
                input_preview: null,
                output_preview: null,
                is_error: false,
              },
            ],
          },
        ],
      };
    }
    case "herdr_subscribe_stream": {
      const sid = args.terminal;
      const raw = {instance_id: args.instanceId, watch_id: args.watchId};
      mockTerminalWatch = raw;
      setTimeout(() => {
        emitMock("herdr-log", {
          session_id: sid, raw,
          seq: 1,
          kind: "connected",
          content: `[Mock] 已连接 herdr 终端 ${sid}`,
          timestamp_ms: Date.now(),
        });
        emitMock("herdr-log", {
          session_id: sid, raw,
          seq: 2,
          kind: "assistant",
          content: "running cargo check --workspace (0 warnings)",
          timestamp_ms: Date.now(),
        });
      }, 150);
      return null;
    }
    case "herdr_unsubscribe_stream":
      if (mockTerminalWatch?.watch_id === args.watchId) mockTerminalWatch = null;
      return null;
    case "herdr_send_prompt": {
      const sid = args.terminal;
      const prompt = args.prompt;
      const raw = mockTerminalWatch;
      if (raw?.instance_id !== args.instanceId) return {status: "working", turn: 1, wait: null};
      setTimeout(() => {
        emitMock("herdr-log", {
          session_id: sid, raw,
          seq: Date.now(),
          kind: "assistant",
          content: `[Mock Agent 响应] 已收到指令: ${prompt}`,
          timestamp_ms: Date.now(),
        });
      }, 300);
      return { status: "working", turn: 1, wait: null };
    }
    case "herdr_run_agent": {
      const agent = String(args.agentType || "agent");
      const address = `t${(Date.now() % 90) + 10}`;
      mockState.sessions.unshift({
        id: address,
        title: `活跃终端 (${agent})`,
        agent,
        model: null,
        status: "live",
        project: args.workingDir || "D:\\code\\mock",
        is_live: true,
        updated_at: "刚刚",
        labels: { agent },
      });
      return { address };
    }
    case "herdr_running_turns":
      return [];
    case "herdr_cancel_turn":
      throw new Error("没有可停止的本地任务");
    case "herdr_interrupt":
    case "herdr_kill":
      return { ok: true };
    case "herdr_open_native":
      throw new Error("浏览器预览模式无法唤起本地终端，请在 Tauri 桌面客户端中点击打开。");
    case "herdr_rpc":
      return { ok: true };
    case "herdr_create_project": {
      const parent = String(args.parentDir || "").trim();
      const name = String(args.name || "").trim();
      if (!parent) throw new Error("父目录路径不能为空");
      if (!name || name === "." || name === ".." || /[\\/:*?"<>|]/.test(name)) {
        throw new Error("项目名称包含非法字符");
      }
      const sep = parent.includes("/") && !parent.includes("\\") ? "/" : "\\";
      const fullPath = `${parent.replace(/[\\/]+$/, "")}${sep}${name}`;
      if (mockState.folders.some((f) => String(f.path || "").toLowerCase() === fullPath.toLowerCase())) {
        throw new Error(`目标目录已存在: ${fullPath}`);
      }
      const initGit = args.initGit ?? true;
      return {
        path: fullPath,
        name,
        git_initialized: Boolean(initGit),
        git_branch: initGit ? "main" : null,
      };
    }
    case "herdr_ensure_temp_chat_dir":
      return "D:\\code\\chat-sessions";
    case "stella_load_state":
      return structuredClone(mockState.stella);
    case "stella_set_brain":
      if (args.brainModel !== undefined && args.brainModel !== null) {
        mockState.stella.brain_model = String(args.brainModel).trim();
        if (!mockState.stella.brain_model) mockState.stella.brain_reasoning_effort = null;
      }
      if (args.brainReasoningEffort !== undefined && args.brainReasoningEffort !== null) {
        const clean = String(args.brainReasoningEffort).trim();
        mockState.stella.brain_reasoning_effort = clean || null;
      }
      if (args.brainMode !== undefined && args.brainMode !== null) {
        const m = String(args.brainMode).trim().toLowerCase();
        mockState.stella.brain_mode = m === "chat" ? "chat" : "work";
      }
      if (args.brainAgent) mockState.stella.brain_agent = args.brainAgent;
      if (args.brainTerminalId !== undefined) mockState.stella.brain_terminal_id = args.brainTerminalId || null;
      return structuredClone(mockState.stella);
    case "stella_clear_chat":
      mockState.stella.messages = [];
      return structuredClone(mockState.stella);
    case "stella_interrupt_brain": return false;
    case "stella_ask_brain": {
      const userMsg = {
        id: `m-u-${Date.now()}`,
        role: "user",
        content: String(args.message || ""),
        plan: null,
        mission_id: null,
        timestamp_ms: Date.now(),
      };
      mockState.stella.messages.push(userMsg);
      const replyMsg = {
        id: `m-b-${Date.now() + 1}`,
        role: "nexus",
        content: `已收到你的目标：**${userMsg.content}**。\n\n以下是我为你拆解好的执行草案，你可以勾选、改派 Agent 或编辑指令后点击 **「确认派发」**：`,
        plan: {
          summary: userMsg.content.slice(0, 60),
          status: "draft",
          steps: [
            {
              id: `st-${Date.now()}-1`,
              title: "由 Codex 执行代码检查或实现",
              kind: "agent",
              target: "codex",
              payload: `针对目标「${userMsg.content}」检查相关代码并给出改动方案`,
              interval_minutes: null,
              enabled: true,
              status: "pending",
              ref_id: null,
              result: null,
              error: null,
            },
            {
              id: `st-${Date.now()}-2`,
              title: "记录本次核心偏好",
              kind: "memory",
              target: "任务偏好",
              payload: `曾统筹目标：${userMsg.content.slice(0, 80)}`,
              interval_minutes: null,
              enabled: false,
              status: "pending",
              ref_id: null,
              result: null,
              error: null,
            },
          ],
        },
        mission_id: null,
        timestamp_ms: Date.now() + 1,
      };
      mockState.stella.messages.push(replyMsg);
      emitMock("hub-stella-updated", mockState.stella);
      return {
        state: structuredClone(mockState.stella),
        message: structuredClone(replyMsg),
        connection_id: mockState.stella.brain_terminal_id,
      };
    }
    case "stella_dispatch_plan": {
      const plan = structuredClone(args.plan || { summary: "", steps: [], status: "dispatched" });
      plan.status = "dispatched";
      for (const step of plan.steps) {
        if (!step.enabled) {
          step.status = "skipped";
          continue;
        }
        if (step.kind === "memory") {
          const mem = {
            id: `mem-${Date.now()}`,
            tag: step.target || "记忆",
            content: step.payload || "",
            pinned: false,
            created_at_ms: Date.now(),
          };
          mockState.stella.memories.unshift(mem);
          step.status = "done";
          step.ref_id = mem.id;
        } else if (step.kind === "schedule") {
          const sched = {
            id: `sched-${Date.now()}`,
            name: step.title || "定时任务",
            kind: "agent",
            target: step.target || mockState.stella.brain_agent,
            payload: step.payload || "",
            interval_minutes: Math.max(1, Number(step.interval_minutes) || 60),
            enabled: true,
            last_run_ms: null,
            next_run_ms: Date.now() + Math.max(1, Number(step.interval_minutes) || 60) * 60_000,
            last_status: "已调度",
          };
          mockState.stella.schedules.unshift(sched);
          step.status = "done";
          step.ref_id = sched.id;
        } else {
          step.status = step.kind === "aria2" ? "done" : "dispatched";
          step.ref_id = mockState.sessions.find((s) => s.is_live && s.agent === step.target)?.id || "cdx-live-0001";
        }
      }
      const msg = mockState.stella.messages.find((m) => m.id === args.messageId);
      if (msg) msg.plan = plan;
      mockState.stella.missions.unshift({
        id: `mis-${Date.now()}`,
        goal: plan.summary || "Stella 调度任务",
        status: "active",
        steps: plan.steps,
        created_at_ms: Date.now(),
        updated_at_ms: Date.now(),
      });
      emitMock("hub-stella-updated", mockState.stella);
      return structuredClone(mockState.stella);
    }
    case "stella_cancel_plan": {
      const msg = mockState.stella.messages.find((m) => m.id === args.messageId);
      if (msg?.plan) msg.plan.status = "cancelled";
      return structuredClone(mockState.stella);
    }
    case "stella_add_memory": {
      mockState.stella.memories.unshift({
        id: `mem-${Date.now()}`,
        tag: args.tag || "笔记",
        content: args.content || "",
        pinned: Boolean(args.pinned),
        created_at_ms: Date.now(),
      });
      return structuredClone(mockState.stella);
    }
    case "stella_delete_memory": {
      mockState.stella.memories = mockState.stella.memories.filter((m) => m.id !== args.id);
      return structuredClone(mockState.stella);
    }
    case "stella_clear_memories": {
      mockState.stella.memories = [];
      return structuredClone(mockState.stella);
    }
    case "stella_toggle_memory_pin": {
      const mem = mockState.stella.memories.find((m) => m.id === args.id);
      if (mem) mem.pinned = !mem.pinned;
      return structuredClone(mockState.stella);
    }
    case "stella_upsert_schedule": {
      const idx = args.id ? mockState.stella.schedules.findIndex((s) => s.id === args.id) : -1;
      const item = {
        id: args.id || `sched-${Date.now()}`,
        name: args.name || "定时任务",
        kind: args.kind || "agent",
        target: args.target || "antigravity",
        payload: args.payload || "",
        interval_minutes: Math.max(1, Number(args.intervalMinutes) || 60),
        enabled: args.enabled !== false,
        last_run_ms: null,
        next_run_ms: Date.now() + Math.max(1, Number(args.intervalMinutes) || 60) * 60_000,
        last_status: "已创建",
      };
      if (idx >= 0) mockState.stella.schedules[idx] = item;
      else mockState.stella.schedules.unshift(item);
      return structuredClone(mockState.stella);
    }
    case "stella_delete_schedule": {
      mockState.stella.schedules = mockState.stella.schedules.filter((s) => s.id !== args.id);
      return structuredClone(mockState.stella);
    }
    case "stella_toggle_schedule": {
      const s = mockState.stella.schedules.find((x) => x.id === args.id);
      if (s) s.enabled = Boolean(args.enabled);
      return structuredClone(mockState.stella);
    }
    case "stella_run_schedule_now": {
      const s = mockState.stella.schedules.find((x) => x.id === args.id);
      if (s) {
        s.last_run_ms = Date.now();
        s.last_status = "已触发 (Mock)";
      }
      return structuredClone(mockState.stella);
    }
    case "stella_update_profile": {
      if (args.name && String(args.name).trim()) mockState.stella.chief_name = String(args.name).trim();
      if (args.avatar !== undefined && args.avatar !== null) mockState.stella.chief_avatar = String(args.avatar).trim();
      return structuredClone(mockState.stella);
    }
    case "stella_read_docs":
      return structuredClone(mockState.docs);
    case "stella_write_doc": {
      const map = { "SOUL.md": "soul_md", "AGENTS.md": "agents_md", "USER.md": "user_md", "MEMORY.md": "memory_md" };
      const k = map[args.docName];
      if (k) mockState.docs[k] = String(args.content ?? "");
      return structuredClone(mockState.docs);
    }
    case "hive_start":
    case "hive_message":
    case "galaxia_set_dispersion_mode":
    case "galaxia_confirm_dispersion":
    case "galaxia_reject_dispersion":
      throw new Error("浏览器预览不执行任务，请使用桌面版面板。");
    case "galaxia_create_room": {
      const modelMap = args.memberModels || {};
      const rawSpecs = Array.isArray(args.memberSpecs) && args.memberSpecs.length
        ? args.memberSpecs
        : (args.members || ["antigravity", "codex"]).map((m) => ({ agent_type: m, model: modelMap[m] || null }));
      const members = [];
      for (const spec of rawSpecs) appendPreviewGalaxiaMember(members, spec);
      const room = {
        id: `room-${Date.now()}`,
        title: String(args.title || "新协作群").trim(),
        goal: String(args.goal || "").trim(),
        project_dir: String(args.projectDir || mockState.folders[0]?.path || "").trim(),
        relay_enabled: true,
        created_at_ms: Date.now(),
        updated_at_ms: Date.now(),
        members,
        messages: [],
      };
      mockState.stella.swarm_rooms.unshift(room);
      return structuredClone(mockState.stella);
    }
    case "galaxia_delete_room": {
      mockState.stella.swarm_rooms = mockState.stella.swarm_rooms.filter((r) => r.id !== args.roomId);
      return structuredClone(mockState.stella);
    }
    case "galaxia_add_member": {
      const r = mockState.stella.swarm_rooms.find((x) => x.id === args.roomId);
      if (r) appendPreviewGalaxiaMember(r.members, {
        agent_type: args.agentType, display_name: args.displayName, role: args.role,
        avatar: args.avatar, model: args.model, reasoning_effort: args.reasoningEffort,
      });
      return structuredClone(mockState.stella);
    }
    case "galaxia_update_member": {
      const r = mockState.stella.swarm_rooms.find((x) => x.id === args.roomId);
      const m = r?.members.find((x) => (x.id || x.agent_type) === args.memberId || x.agent_type === args.memberId);
      if (m) {
        if (args.displayName != null && String(args.displayName).trim()) m.display_name = String(args.displayName).trim();
        if (args.role != null) m.role = String(args.role).trim();
        if (args.avatar !== undefined) m.avatar = String(args.avatar || "").trim() || null;
      }
      return structuredClone(mockState.stella);
    }
    case "galaxia_remove_member": {
      const r = mockState.stella.swarm_rooms.find((x) => x.id === args.roomId);
      if (r) {
        const idx = r.members.findIndex((m) => (m.id || m.agent_type) === args.agentType);
        if (idx >= 0) r.members.splice(idx, 1);
        else r.members = r.members.filter((m) => m.agent_type !== args.agentType);
      }
      return structuredClone(mockState.stella);
    }
    case "galaxia_set_member_model": {
      const r = mockState.stella.swarm_rooms.find((x) => x.id === args.roomId);
      const m = r?.members.find((x) => (x.id || x.agent_type) === args.agentType || x.agent_type === args.agentType);
      if (m) m.model = args.model ? String(args.model).trim() : null;
      return structuredClone(mockState.stella);
    }
    case "galaxia_set_member_reasoning": {
      const r = mockState.stella.swarm_rooms.find((x) => x.id === args.roomId);
      const m = r?.members.find((x) => (x.id || x.agent_type) === args.agentType || x.agent_type === args.agentType);
      if (m) {
        const clean = args.reasoningEffort != null ? String(args.reasoningEffort).trim() : "";
        m.reasoning_effort = clean || null;
      }
      return structuredClone(mockState.stella);
    }
    case "galaxia_set_project_dir": {
      const r = mockState.stella.swarm_rooms.find((x) => x.id === args.roomId);
      if (r) {
        r.project_dir = String(args.projectDir || "").trim();
        for (const m of r.members) m.terminal_id = null;
      }
      return structuredClone(mockState.stella);
    }
    case "galaxia_set_goal": {
      const r = mockState.stella.swarm_rooms.find((x) => x.id === args.roomId);
      if (r) {
        r.goal = String(args.goal || "").trim();
        r.updated_at_ms = Date.now();
      }
      return structuredClone(mockState.stella);
    }
    case "galaxia_toggle_relay": {
      const r = mockState.stella.swarm_rooms.find((x) => x.id === args.roomId);
      if (r) r.relay_enabled = Boolean(args.enabled);
      return structuredClone(mockState.stella);
    }
    case "galaxia_clear_room": {
      const r = mockState.stella.swarm_rooms.find((x) => x.id === args.roomId);
      if (r) {
        r.messages = [];
        for (const m of r.members) m.terminal_id = null;
      }
      return structuredClone(mockState.stella);
    }
    case "galaxia_post_message": {
      const r = mockState.stella.swarm_rooms.find((x) => x.id === args.roomId);
      if (r) {
        const content = String(args.content || "");
        r.messages.push({
          id: `sm-u-${Date.now()}`,
          sender_type: "user",
          sender_name: "你",
          agent_type: null,
          content,
          mentions: [],
          proactive: false,
          timestamp_ms: Date.now(),
        });
        const first = r.members.find((m) => content.toLowerCase().includes(`@${m.display_name.toLowerCase()}`)) || r.members[0];
        if (first) {
          r.messages.push({
            id: `sm-a-${Date.now() + 1}`,
            sender_type: "agent",
            sender_name: first.display_name,
            agent_type: first.agent_type,
            content: `[Mock · ${first.model || "默认模型"}] 在独立上下文中收到「${content.slice(0, 48)}」。${r.relay_enabled && r.members.length > 1 ? `@${r.members[1].display_name} 也来看看这部分细节！` : ""}`,
            mentions: [],
            proactive: false,
            timestamp_ms: Date.now() + 10,
          });
          if (r.relay_enabled && r.members.length > 1) {
            const second = r.members[1];
            r.messages.push({
              id: `sm-r-${Date.now() + 2}`,
              sender_type: "agent",
              sender_name: second.display_name,
              agent_type: second.agent_type,
              content: `[Mock 主动接力 · ${second.model || "默认模型"}] @${first.display_name} 收到，我已在共享目录检查并准备补充验证。`,
              mentions: [first.agent_type],
              proactive: true,
              timestamp_ms: Date.now() + 30,
            });
          }
        }
        r.updated_at_ms = Date.now();
      }
      return structuredClone(mockState.stella);
    }
    case "galaxia_proactive_ping": {
      const r = mockState.stella.swarm_rooms.find((x) => x.id === args.roomId);
      const m = r?.members.find((x) => x.agent_type === args.agentType);
      if (r && m) {
        r.messages.push({
          id: `sm-p-${Date.now()}`,
          sender_type: "agent",
          sender_name: m.display_name,
          agent_type: m.agent_type,
          content: `[主动发言 · ${m.display_name} / ${m.model || "默认模型"}] 已检查共享目录 \`${r.project_dir || "默认工作区"}\` 中的进度与看板上下文，独立上下文就绪，可随时协作。`,
          mentions: [],
          proactive: true,
          timestamp_ms: Date.now(),
        });
      }
      return structuredClone(mockState.stella);
    }
    case "iris_feature_catalog": {
      if(args.operation!=="list")throw Error("浏览器演示不读取真实的项目源码。");
      return {scope:{cwd:args.cwd,branch:"",head:"",view_id:"preview"},revision:"preview",features:[]};
    }
    case "iris_scan_project_arch": {
      const cwd = String(args.cwd || "d:\\demo-project");
      const useAi = Boolean(args.useAi);
      return {
        cwd,
        total_files: 34,
        total_loc: 4820,
        scanned_at_ms: Date.now(),
        ai_annotated: useAi,
        dirty: false,
        truncated: false,
        flow:{
          version:1,
          points:[
            ["load","src/scripts/views/iris-arch.js",731,"fn"],
            ["irisScanProjectArch","src/scripts/api.js",1149,"fn"],
            ["iris_scan_project_arch","src-tauri/src/commands/project_arch.rs",1194,"command"],
            ["load_project_state","src-tauri/src/plugins/lumen.rs",567,"fn"],
            ["scan_project_architecture","src-tauri/src/commands/project_arch.rs",879,"fn"],
            ["save_arch_cache","src-tauri/src/plugins/lumen.rs",2095,"fn"],
            ["读取文件","src-tauri/src/commands/project_arch.rs",898,"read"],
            ["walk_source_files","src-tauri/src/commands/project_arch.rs",134,"fn"],
            ["write_atomic","src-tauri/src/commands/mod.rs",25,"fn"]
          ].map(([name,file,line,kind])=>({name,file,line,kind})),
          links:[[0,1,746,"call"],[1,2,1150,"ipc"],[2,3,1208,"call"],[2,4,1220,"call"],[2,5,1229,"call"],[4,6,898,"read"],[4,7,885,"call"],[5,8,2111,"call"]].map(([from,to,line,kind])=>({from,to,line,kind}))
        },
        nodes: [
          {
            id: "src/scripts/views",
            name: "views",
            layer: "ui",
            dir: "src/scripts/views",
            files: ["src/scripts/views/project-files.js", "src/scripts/views/iris-arch.js"],
            file_count: 10,
            loc: 2100,
            summary: useAi ? "负责代码预览、实时跟随与组件架构可视化。" : "界面视图「views」（10 个文件）。",
            key_exports: ["openProjectFiles", "openCodePreview", "mountIrisArch"],
          },
          {
            id: "src/plugins/iris",
            name: "plugins/iris",
            layer: "plugin",
            dir: "src/plugins/iris",
            files: ["src/plugins/iris/index.js"],
            file_count: 4,
            loc: 620,
            summary: useAi ? "Iris 三档可视化插件渲染与状态持久化。" : "插件模块「plugins/iris」（4 个文件）。",
            key_exports: ["renderIrisWidget"],
          },
          {
            id: "src/scripts",
            name: "scripts",
            layer: "service",
            dir: "src/scripts",
            files: ["src/scripts/api.js", "src/scripts/main.js"],
            file_count: 6,
            loc: 840,
            summary: useAi ? "前端 Tauri IPC 桥接与事件分发中心。" : "服务与桥接「scripts」（6 个文件）。",
            key_exports: ["api"],
          },
          {
            id: "src-tauri/src/commands",
            name: "commands",
            layer: "backend",
            dir: "src-tauri/src/commands",
            files: ["src-tauri/src/commands/project_arch.rs", "src-tauri/src/commands/herdr.rs"],
            file_count: 8,
            loc: 910,
            summary: useAi ? "Rust 后端命令，处理会话流、文件预览与架构扫描。" : "后端逻辑「commands」（8 个文件）。",
            key_exports: ["iris_scan_project_arch", "scan_project_architecture"],
          },
          {
            id: "src-tauri/src/plugins",
            name: "plugins",
            layer: "plugin",
            dir: "src-tauri/src/plugins",
            files: ["src-tauri/src/plugins/lumen.rs", "src-tauri/src/plugins/mirage.rs"],
            file_count: 6,
            loc: 350,
            summary: useAi ? "Lumen 项目状态缓存与 Mirage 混合记忆检索。" : "插件模块「plugins」（6 个文件）。",
            key_exports: ["load_project_state", "save_arch_cache"],
          },
        ],
        edges: [
          { from: "src/scripts/views", to: "src/scripts", count: 7, relation: useAi ? "调用 IPC" : "调用服务" },
          { from: "src/scripts/views", to: "src/plugins/iris", count: 3, relation: useAi ? "渲染卡片" : "交互插件" },
          { from: "src/scripts", to: "src-tauri/src/commands", count: 9, relation: useAi ? "转发命令" : "转发请求" },
          { from: "src-tauri/src/commands", to: "src-tauri/src/plugins", count: 5, relation: useAi ? "读写缓存" : "驱动插件" },
        ],
      };
    }
    default:
      throw new Error(`未知命令: ${cmd}`);
  }
}

export const api = {
  projectTerminalCommands: args => invokeCmd("project_terminal_commands",args),
  projectTerminalOpen: (args,rows,cols,kind,command) => invokeCmd("project_terminal_open",{...args,rows,cols,kind,command}),
  projectTerminalAction: (sessionId, terminalId, action, extra={}) => invokeCmd("project_terminal_action", {sessionId, terminalId, action, ...extra}),
  browserPanel: (sessionId, action, extra={}) => invokeCmd("browser_panel",{sessionId,action,...extra}),
  bridgeStatus: () => invokeCmd("hub_mcp_info"),
  agentEngineListTraces: () => invokeCmd("agent_engine_list_traces"),
  agentEngineClearTraces: () => invokeCmd("agent_engine_clear_traces"),
  agentHooks: (rules = null) => invokeCmd("hub_agent_hooks", {rules}),
  reviewGit: (cwd, action, args = {}) => invokeCmd("hub_review", {cwd, action, ...args}),
  worktrees: (cwd, action = "list", path = null, branch = null, expected = null) => invokeCmd("hub_worktrees", {cwd, action, path, branch, expected}),
  pendingApprovals: () => invokeCmd("herdr_approvals_pending"),
  resolveApproval: (sessionId, key, allow, session = false) => invokeCmd("herdr_approval_resolve", { sessionId, key, allow, session }),
  loadConfig: () => invokeCmd("hub_load_config"),
  copyText: (text) => invokeCmd("hub_copy_text", { text }),
  saveConfig: (config) => invokeCmd("hub_save_config", { config }),
  modelGateway: (action, params = {}) => invokeCmd("model_gateway", { action, params }),
  pluginList: () => invokeCmd("plugin_list"),
  pluginConfigure: (id, {enabled = null, settings = null}) =>
    invokeCmd("plugin_configure", {id,enabled,settings}),
  pluginInvoke: (id, command, params = {}) => invokeCmd("plugin_invoke", {id,command,params}),
  pluginPackageCatalog: (online = false) => invokeCmd("plugin_package_catalog", { online }),
  pluginPackageList: () => invokeCmd("plugin_package_list"),
  pluginPackageInstall: (source) => invokeCmd("plugin_package_install", { source }),
  pluginPackageBundleManifest: (input) => invokeCmd("plugin_package_bundle_manifest", input),
  pluginPackageInstallBundle: (input) => invokeCmd("plugin_package_install_bundle", input),
  pluginPackageFetch: (url) => invokeCmd("plugin_package_fetch", { url }),
  pluginPackageRemove: (id) => invokeCmd("plugin_package_remove", { id }),
  pluginPackageSetEnabled: (id, enabled) => invokeCmd("plugin_package_set_enabled", { id, enabled }),
  remoteStatus: () => invokeCmd("remote_status"),
  remoteStart: (address, port) => invokeCmd("remote_start", {address, port}),
  remoteStop: () => invokeCmd("remote_stop"),
  remoteRelayStart: (url, hostKey) => invokeCmd("remote_relay_start", {url, hostKey}),
  remoteRelayStop: () => invokeCmd("remote_relay_stop"),
  remoteSetProjects: projects => invokeCmd("remote_set_projects", {projects}),
  herdrAgentList: (cachedOnly = false) => invokeCmd("herdr_agent_list", { cachedOnly }),
  herdrAgentFork: (sessionId, title) => invokeCmd("herdr_agent_fork", { sessionId, title }),
  listAgents: () => invokeCmd("herdr_list_agents"),
  setAgentEnabled: (agent, enabled) => invokeCmd("herdr_set_agent_enabled", { agent, enabled }),
  acpRegistryList: () => invokeCmd("acp_registry_list"),
  acpRegistryInstall: (id, version) => invokeCmd("acp_registry_install", { id, version }),
  acpRegistryAuth: (agent, method = null) => invokeCmd("acp_registry_auth", { agent, method }),
  agentAdapterGuide: () => invokeCmd("agent_adapter_guide"),
  pickAgentAdapter: () => invokeCmd("agent_adapter_pick"),
  agentAdapterCandidates: () => invokeCmd("agent_adapter_candidates"),
  generateAgentAdapter: manifest => invokeCmd("agent_adapter_generate", { manifest }),
  addCustomAgent: (name, command) => invokeCmd("herdr_add_custom_agent", { name, command }),
  removeCustomAgent: (agent) => invokeCmd("herdr_remove_custom_agent", { agent }),
  herdrAgentCreate: (agent, cwd, title = null, model = null, thinking = null) =>
    invokeCmd("herdr_agent_create", { agent, cwd, title, model, thinking }),
  herdrAgentSwitch: (sessionId, agent, model = null, thinking = null, retrying = false) =>
    invokeCmd("herdr_agent_switch", { sessionId, agent, model, thinking, retrying }),
  herdrAgentDelete: (id) => invokeCmd("herdr_agent_delete", { id }),
  herdrAgentHistoryDelete: (path) => invokeCmd("herdr_agent_history_delete", { path }),
  herdrAgentRename: (id, title) => invokeCmd("herdr_agent_rename", { id, title }),
  stageAttachment: (name, data) => invokeCmd("herdr_stage_attachment", { name, data }),
  readAttachment: (id) => invokeCmd("herdr_read_attachment", { id }),
  readLocalImage: (path) => invokeCmd("herdr_read_local_image", { path }),
  saveAttachment: (id) => invokeCmd("herdr_save_attachment", { id }),
  putAttachment: (terminal, id, instanceId) => invokeCmd("herdr_put_attachment", { terminal, id, instanceId }),
  herdrAgentSend: (sessionId, prompt, model = null, thinking = null, attachments = null, approvalMode = null, planAcceptance = null, contextWindow = null) =>
    invokeCmd("herdr_agent_send", { sessionId, prompt, model, thinking, attachments, approvalMode, ...(planAcceptance ? {planAcceptance} : {}), ...(contextWindow ? {contextWindow} : {}) }),
  aureoleSideChat: (sessionId, model, thinking, snapshot, history, prompt) =>
    invokeCmd("aureole_side_chat", { sessionId, model, thinking, snapshot, history, prompt }),
  herdrAgentCatalog: (agent, selectedModel = null) => invokeCmd("herdr_agent_catalog", { agent, selectedModel }),
  hypernovaGet: (sessionId) => invokeCmd("hypernova_get", { sessionId }),
  hypernovaConfigure: (sessionId, patch) => invokeCmd("hypernova_configure", { sessionId, patch }),
  hypernovaApprove: (sessionId, planRevision) => invokeCmd("hypernova_approve", { sessionId, planRevision }),
  hypernovaCancel: (sessionId) => invokeCmd("hypernova_cancel", { sessionId }),
  hypernovaWake: (sessionId) => invokeCmd("hypernova_wake", { sessionId }),
  hypernovaListGroups: () => invokeCmd("hypernova_list_groups"),
  hypernovaUpsertGroup: (group) => invokeCmd("hypernova_upsert_group", { group }),
  hypernovaDeleteGroup: (groupId) => invokeCmd("hypernova_delete_group", { groupId }),
  aureoleGetState: (sessionId) => invokeCmd("aureole_get_state", { sessionId }),
  aureoleSetGoal: (sessionId, goal) => invokeCmd("aureole_set_goal", { sessionId, goal }),
  aureoleSetMode: (sessionId, mode) => invokeCmd("aureole_set_mode", { sessionId, mode }),
  aureoleAddNote: (sessionId, note) => invokeCmd("aureole_add_note", { sessionId, note }),
  aureoleUserInputPending: () => invokeCmd("aureole_user_input_pending"),
  aureoleUserInputResolve: (callId, answers = null, cancelled = false) =>
    invokeCmd("aureole_user_input_resolve", { callId, answers, cancelled }),
  herdrAgentSlashCommands: (agent, cwd = null) => invokeCmd("herdr_agent_slash_commands", { agent, cwd: cwd || null }),
  herdrAgentMentions: (agent, cwd = null) => invokeCmd("herdr_agent_mentions", { agent, cwd: cwd || null }),
  herdrOpenAgentNative: (session) => invokeCmd("herdr_open_agent_native", { session }),
  herdrStatus: () => invokeCmd("herdr_status"),
  listHerdrTerminals: (all = false) => invokeCmd("herdr_list_terminals", { all }),
  getHerdrConversation: (terminal, instanceId) => invokeCmd("herdr_get_conversation", { terminal, instanceId }),
  getHerdrTranscript: (terminal, instanceId) => invokeCmd("herdr_get_transcript", { terminal, instanceId }),
  scanHerdrActivity: () => invokeCmd("herdr_activity_scan"),
  listAgentSessions: (agent = null, limit = 0) => invokeCmd("herdr_list_agent_sessions", { agent, limit }),
  herdrMessagePages: (requests, query = null) => invokeCmd("herdr_message_pages", { requests, query }),
  getAgentSession: (path, limit = null, snapshotEnd = null) => invokeCmd("herdr_get_agent_session", { path, limit, snapshotEnd }),
  getChatTranscript: (sessionId, limit = null, snapshotEnd = null) => invokeCmd("herdr_get_chat_transcript", { sessionId, limit, snapshotEnd }),
  herdrListUiWidgets: (sessionId) => invokeCmd("herdr_list_ui_widgets", { sessionId }),
  continueAgentSession: (path, prompt, model = null, thinking = null, attachments = null, approvalMode = null) =>
    invokeCmd("herdr_continue_agent_session", { path, prompt, model, thinking, attachments, approvalMode }),
  sendHerdrPrompt: (terminal, prompt, wait = false, timeoutSecs = null, instanceId = null) =>
    invokeCmd("herdr_send_prompt", { terminal, prompt, wait, timeoutSecs, instanceId }),
  runHerdrAgent: (agentType, workingDir = null, model = null, wait = false) =>
    invokeCmd("herdr_run_agent", { agentType, workingDir, model, wait }),
  runningHerdrTurns: () => invokeCmd("herdr_running_turns"),
  steerHerdrTurn: (sessionId, runId, text) => invokeCmd("herdr_steer_turn", { sessionId, runId, text }),
  cancelHerdrTurn: (sessionId, runId) => invokeCmd("herdr_cancel_turn", { sessionId, runId }),
  interruptHerdr: (terminal, instanceId) => invokeCmd("herdr_interrupt", { terminal, instanceId }),
  killHerdr: (terminal, instanceId) => invokeCmd("herdr_kill", { terminal, instanceId }),
  subscribeHerdrStream: (terminal, instanceId, watchId) => invokeCmd("herdr_subscribe_stream", { terminal, instanceId, watchId }),
  unsubscribeHerdrStream: (watchId) => invokeCmd("herdr_unsubscribe_stream", { watchId }),
  openHerdrNative: (terminal) => invokeCmd("herdr_open_native", { terminal }),
  createProject: ({ parentDir, name, initGit = true, createReadme = true }) =>
    invokeCmd("herdr_create_project", { parentDir, name, initGit, createReadme }),
  pickFolder: (defaultDir = null) => invokeCmd("hub_pick_folder", { defaultDir }),
  projectLspDiscover: token => invokeCmd("project_lsp_discover", {token}),
  projectLspQuery: (token, args) => invokeCmd("project_lsp_query", {token, args}),
  projectFilesSave: args => invokeCmd("project_files_save", args),
  projectEditorDirty: dirty => invokeCmd("project_editor_dirty", {dirty}),
  projectFilesPick: (project) => invokeCmd("project_files_pick", { project }),
  projectFilesList: (token, relative) => invokeCmd("project_files_list", { token, relative }),
  projectFilesPreview: (token, relative) => invokeCmd("project_files_preview", { token, relative }),
  projectFilesRevoke: (token) => invokeCmd("project_files_revoke", { token }),
  localFilePreview: (path) => invokeCmd("local_file_preview", { path }),
  localFileChunk: (path, offset) => invokeCmd("local_file_chunk", { path, offset }),
  localPdfPage: (path, data, page) => invokeCmd("local_pdf_page", { path: path || null, data: path ? null : data, page }),
  attachmentDocumentPreview: (name, data) => invokeCmd("attachment_document_preview", { name, data }),
  localFileAction: (path, action) => invokeCmd("local_file_action", { path, action }),
  irisFeatureCatalog: (cwd,operation="list",request={}) => isTauriEnv() ? invokeCmd("plugin_invoke",{id:"iris",command:"iris_feature_catalog",params:{cwd,operation,request}}) : invokeCmd("iris_feature_catalog",{cwd,operation,request}),
  irisScanProjectArch: (cwd, { forceRefresh = false, useAi = false } = {}) =>
    isTauriEnv() ? invokeCmd("plugin_invoke",{id:"iris",command:"iris_scan_project_arch",params:{cwd,forceRefresh,useAi}}) : invokeCmd("iris_scan_project_arch", { cwd, forceRefresh, useAi }),
  ensureTempChatDir: () => invokeCmd("herdr_ensure_temp_chat_dir"),
  stellaLoadState: () => {
    if (!isTauriEnv()) return invokeCmd("stella_load_state");
    const owner = serviceFor("stella") || serviceFor("swarm-rooms") || serviceFor("galaxia");
    return owner ? collaborationCommand(owner, "stella_load_state") : Promise.resolve(null);
  },
  stellaSetBrain: (brainModel = null, brainReasoningEffort = null, brainAgent = null, brainTerminalId = null, brainMode = null) =>
    collaborationCommand("stella", "stella_set_brain", { brainModel, brainReasoningEffort, brainMode, brainAgent, brainTerminalId }),
  stellaClearChat: () => collaborationCommand("stella", "stella_clear_chat"),
  stellaAskBrain: (message, liveContext = null, { cwd = null, knownProjects = [], turnId = null, irisFeature = null, mode = null } = {}) =>
    collaborationCommand("stella", "stella_ask_brain", { message, liveContext, cwd, knownProjects, turnId, ...(irisFeature?{irisFeature}:{}), ...(mode?{mode}:{}) }),
  stellaInterruptBrain: turnId => collaborationCommand("stella", "stella_interrupt_brain", { turnId }),
  stellaDispatchPlan: (messageId, plan) =>
    collaborationCommand("stella", "stella_dispatch_plan", { messageId, plan }),
  stellaCancelPlan: (messageId) =>
    collaborationCommand("stella", "stella_cancel_plan", { messageId }),
  stellaAddMemory: (tag, content, pinned = false) =>
    collaborationCommand("stella", "stella_add_memory", { tag, content, pinned }),
  stellaClearMemories: () => collaborationCommand("stella", "stella_clear_memories"),
  stellaDeleteMemory: (id) =>
    collaborationCommand("stella", "stella_delete_memory", { id }),
  stellaToggleMemoryPin: (id) =>
    collaborationCommand("stella", "stella_toggle_memory_pin", { id }),
  stellaUpsertSchedule: ({ id = null, name, kind = "agent", target, payload, intervalMinutes = 60, enabled = true }) =>
    collaborationCommand("stella", "stella_upsert_schedule", { id, name, kind, target, payload, intervalMinutes, enabled }),
  stellaDeleteSchedule: (id) =>
    collaborationCommand("stella", "stella_delete_schedule", { id }),
  stellaToggleSchedule: (id, enabled) =>
    collaborationCommand("stella", "stella_toggle_schedule", { id, enabled }),
  stellaRunScheduleNow: (id) =>
    collaborationCommand("stella", "stella_run_schedule_now", { id }),
  stellaUpdateProfile: (name, avatar = null) =>
    collaborationCommand("stella", "stella_update_profile", { name, avatar }),
  stellaReadDocs: () => collaborationCommand("stella", "stella_read_docs"),
  stellaWriteDoc: (docName, content) =>
    collaborationCommand("stella", "stella_write_doc", { docName, content }),
  hiveStart: (payload = {}) => {
    const clean = {};
    for (const [k, v] of Object.entries(payload || {})) {
      if (v === undefined) continue;
      if (k === "dispersionMode") {
        clean.dispersion_mode = v;
      } else {
        clean[k] = v;
      }
    }
    return collaborationCommand("galaxia", "hive_start", clean);
  },
  hiveMessage: (roomId, content = "", action = "note") =>
    collaborationCommand("galaxia", "hive_message", { room_id: roomId, content: String(content ?? ""), action: action || "note" }),
  galaxiaSetDispersionMode: (roomId, mode) =>
    collaborationCommand("galaxia", "galaxia_set_dispersion_mode", { room_id: roomId, mode }),
  galaxiaConfirmDispersion: (roomId, projectDir, planId, tasks) =>
    collaborationCommand("galaxia", "galaxia_confirm_dispersion", { room_id: roomId, project_dir: projectDir, plan_id: planId, tasks }),
  galaxiaRejectDispersion: (roomId, projectDir, planId, reason = "") =>
    collaborationCommand("galaxia", "galaxia_reject_dispersion", { room_id: roomId, project_dir: projectDir, plan_id: planId, reason }),
  galaxiaCreateRoom: (title, members = [], memberModels = null, projectDir = null, memberSpecs = null, goal = null) =>
    collaborationCommand("swarm-rooms", "galaxia_create_room", { title, members, memberModels, projectDir, memberSpecs, goal }),
  galaxiaDeleteRoom: (roomId) =>
    collaborationCommand("swarm-rooms", "galaxia_delete_room", { roomId }),
  galaxiaAddMember: (roomId, agentType, role = null, model = null, displayName = null, avatar = null, reasoningEffort = null) =>
    collaborationCommand("swarm-rooms", "galaxia_add_member", { roomId, agentType, role, model, displayName, avatar, reasoningEffort }),
  galaxiaUpdateMember: (roomId, memberId, { displayName = null, role = null, avatar = undefined } = {}) =>
    collaborationCommand("swarm-rooms", "galaxia_update_member", { roomId, memberId, displayName, role, avatar }),
  galaxiaRemoveMember: (roomId, agentType) =>
    collaborationCommand("swarm-rooms", "galaxia_remove_member", { roomId, agentType }),
  galaxiaSetMemberModel: (roomId, agentType, model = null) =>
    collaborationCommand("swarm-rooms", "galaxia_set_member_model", { roomId, agentType, model }),
  galaxiaSetMemberReasoning: (roomId, agentType, reasoningEffort = null) =>
    collaborationCommand("swarm-rooms", "galaxia_set_member_reasoning", { roomId, agentType, reasoningEffort }),
  galaxiaSetProjectDir: (roomId, projectDir) =>
    collaborationCommand("swarm-rooms", "galaxia_set_project_dir", { roomId, projectDir }),
  galaxiaSetGoal: (roomId, goal) =>
    collaborationCommand("swarm-rooms", "galaxia_set_goal", { roomId, goal }),
  galaxiaToggleRelay: (roomId, enabled) =>
    collaborationCommand("swarm-rooms", "galaxia_toggle_relay", { roomId, enabled }),
  galaxiaClearRoom: (roomId) =>
    collaborationCommand("swarm-rooms", "galaxia_clear_room", { roomId }),
  galaxiaPostMessage: (roomId, content, liveContext = null, irisFeature = null) =>
    collaborationCommand("swarm-rooms", "galaxia_post_message", { roomId, content, liveContext, ...(irisFeature?{irisFeature}:{}) }),
  galaxiaProactivePing: (roomId, agentType, liveContext = null) =>
    collaborationCommand("swarm-rooms", "galaxia_proactive_ping", { roomId, agentType, liveContext }),

  async listen(eventName, handler) {
    if (isTauriEnv() && tauriGlobal().event?.listen) {
      return tauriGlobal().event.listen(eventName, handler);
    }
    let set = mockEventListeners.get(eventName);
    if (!set) {
      set = new Set();
      mockEventListeners.set(eventName, set);
    }
    set.add(handler);
    return () => set.delete(handler);
  },

  async windowMinimize() {
    if (isTauriEnv() && tauriGlobal().window?.getCurrentWindow) {
      await tauriGlobal().window.getCurrentWindow().minimize();
    }
  },
  async windowToggleMaximize() {
    if (isTauriEnv() && tauriGlobal().window?.getCurrentWindow) {
      await tauriGlobal().window.getCurrentWindow().toggleMaximize();
    }
  },
  async windowCloseToTray() {
    if (isTauriEnv() && tauriGlobal().window?.getCurrentWindow) {
      await tauriGlobal().window.getCurrentWindow().close();
    }
  },
  async focusWindow() {
    if (isTauriEnv()) {
      await invokeCmd("hub_focus_window").catch(() => {});
    }
  },
  async getWindowState() {
    return invokeCmd("hub_get_window_state").catch(() => ({ maximized: false, focused: true }));
  },
  async getAppInfo() {
    return invokeCmd("hub_get_app_info").catch(() => ({
      name: "Astrism",
      version: "0.1.0",
      os: "windows",
      arch: "x86_64",
      debug: false,
    }));
  },
  async checkUpdate(channel = "release") {
    if (!isTauriEnv()) {
      const isCi = channel === "ci";
      return {
        channel: isCi ? "ci" : "release",
        current_version: "0.0.2-alpha",
        latest_version: isCi ? "0.0.3-ci.12" : "0.0.3",
        tag_name: isCi ? "v0.0.3-ci.12" : "v0.0.3",
        name: isCi ? "Astrism CI Build #12" : "Astrism v0.0.3",
        body: isCi
          ? "### CI 预览构建\n- 包含最新 `main` 分支的模型网关与更新通道改动。"
          : "### 正式版更新\n- 模型网关独立页面与多提供商支持\n- Release / CI 双通道应用内更新",
        published_at: new Date().toISOString(),
        html_url: "https://github.com/Zhiyuanzion/Astrism/releases",
        prerelease: isCi,
        has_update: true,
        asset: {
          name: isCi ? "astrism-windows-x64-ci.exe" : "astrism-windows-x64.exe",
          download_url: "https://github.com/Zhiyuanzion/Astrism/releases/download/v0.0.3/astrism.exe",
          size: 14_820_000,
          content_type: "application/octet-stream",
          install_kind: "portable_exe",
        },
        checked_at_ms: Date.now(),
      };
    }
    return invokeCmd("hub_check_update", { channel });
  },
  async installUpdate({ downloadUrl, assetName, installKind, expectedSize = null }) {
    if (!isTauriEnv()) {
      throw new Error("浏览器预览模式无法替换本地二进制，请在桌面端运行更新");
    }
    return invokeCmd("hub_download_and_install_update", {
      downloadUrl,
      assetName,
      installKind,
      expectedSize,
    });
  },
  async openReleaseUrl(url) {
    if (!isTauriEnv()) {
      window.open(url, "_blank", "noopener");
      return;
    }
    return invokeCmd("hub_open_release_url", { url });
  },
  async setNativeTheme(dark, vibrancy = null, iconDark = null) {
    const payload = { dark: Boolean(dark) };
    if (typeof vibrancy === "string" && vibrancy) payload.vibrancy = vibrancy;
    if (typeof iconDark === "boolean") payload.iconDark = iconDark;
    return invokeCmd("hub_set_theme", payload).catch(() => {});
  },
};
