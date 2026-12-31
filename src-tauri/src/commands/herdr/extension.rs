use super::*;

/// The pi extension that bridges every pi session directly into Astrism's
/// local loopback MCP server (no direct `hc exec` bypass). Exposes all 8 tools:
/// `galaxia_list_agents`, `galaxia_disperse`, `galaxia_handoff`,
/// `lumen_get_state`, `lumen_update_state`, `mirage_search`, `iris_render`, `iris_edit_intent`.
pub const SUBAGENT_EXTENSION_TS: &str = r#"// astrism MCP bridge extension (auto-generated; do not edit by hand)
import { Type } from "typebox";

export default function (pi) {
  let nextRpcId = 1;

  async function callHubMcp(toolName, args, signal) {
    const url = (process.env.ASTRISM_MCP_URL || "").trim();
    const token = (process.env.ASTRISM_MCP_TOKEN || "").trim();
    const sessionId = (process.env.ASTRISM_SESSION_ID || "").trim();
    if (!url || !token) {
      throw new Error("Astrism 本地 MCP 服务未注入（缺少 ASTRISM_MCP_URL 或 ASTRISM_MCP_TOKEN）");
    }
    const headers = {
      "Content-Type": "application/json",
      Authorization: `Bearer ${token}`,
    };
    if (sessionId) {
      headers["X-Hub-Session-Id"] = sessionId;
    }
    const resp = await fetch(url, {
      method: "POST",
      headers,
      body: JSON.stringify({
        jsonrpc: "2.0",
        id: nextRpcId++,
        method: "tools/call",
        params: {
          name: toolName,
          arguments: args || {},
        },
      }),
      signal,
    });
    const rawText = await resp.text();
    let payload;
    try {
      payload = rawText ? JSON.parse(rawText) : {};
    } catch {
      throw new Error(`Astrism MCP 返回了无效 JSON（HTTP ${resp.status}）`);
    }
    if (!resp.ok) {
      const msg = payload?.error?.message || `HTTP ${resp.status}`;
      throw new Error(`Astrism MCP 请求失败：${msg}`);
    }
    if (payload.error) {
      throw new Error(`Astrism MCP 错误：${payload.error.message || payload.error.code}`);
    }
    const result = payload.result || {};
    const text = Array.isArray(result.content)
      ? result.content
          .filter((item) => item && item.type === "text")
          .map((item) => String(item.text || ""))
          .join("\n")
      : "";
    if (result.isError) {
      throw new Error(text || `${toolName} 调用失败`);
    }
    return {
      content: [{ type: "text", text: text || JSON.stringify(result.structuredContent ?? { ok: true }) }],
      details: result.structuredContent ?? {},
    };
  }

  pi.registerTool({
    name: "galaxia_list_agents",
    label: "Galaxia List Agents",
    description:
      "List currently enabled Astrism local agent plugins with installation status and capability declarations (permissions, thinking levels, streaming/approval support).",
    parameters: Type.Object({}),
    async execute(_toolCallId, _params, signal) {
      return await callHubMcp("galaxia_list_agents", {}, signal);
    },
  });

  pi.registerTool({
    name: "galaxia_disperse",
    label: "Galaxia Disperse",
    description:
      "Delegate one or more self-contained subtasks in parallel via Dispersion to enabled Astrism local agent plugins. Supports preview_only=true to validate without executing.",
    parameters: Type.Object({
      goal: Type.Optional(Type.String({ description: "Optional overall collaboration goal" })),
      session_id: Type.Optional(Type.String({ description: "Optional session id (defaults to current session)" })),
      cwd: Type.Optional(Type.String({ description: "Optional absolute working directory" })),
      preview_only: Type.Optional(Type.Boolean({ description: "When true, return preview without dispatching workers" })),
      tasks: Type.Array(
        Type.Object({
          id: Type.Optional(Type.String({ description: "Optional short task id (e.g. t1)" })),
          agent: Type.String({ description: "Target agent key: codex | claude | pi | omp | agy | dsh" }),
          role: Type.Optional(Type.String({ description: "Role description for the subtask" })),
          task: Type.String({ description: "Complete self-contained task instruction" }),
          files_boundary: Type.Optional(Type.Array(Type.String(), { description: "Allowed file write boundaries" })),
          thinking: Type.Optional(Type.String({ description: "Optional thinking level override" })),
          permission_mode: Type.Optional(Type.String({ description: "Optional permission mode override" })),
          cwd: Type.Optional(Type.String({ description: "Optional per-task working directory" })),
        }),
        { minItems: 1, maxItems: 12 },
      ),
    }),
    async execute(_toolCallId, params, signal, onUpdate) {
      const count = Array.isArray(params?.tasks) ? params.tasks.length : 0;
      onUpdate?.({
        content: [{ type: "text", text: `已通过 Astrism MCP 发起 ${count} 个色散委派任务…` }],
        details: { count },
      });
      return await callHubMcp("galaxia_disperse", params, signal);
    },
  });

  pi.registerTool({
    name: "galaxia_handoff",
    label: "Galaxia Handoff",
    description:
      "Hand off the current task and context to another specialist Astrism agent plugin. Automatically appended to the Galaxia live panel handoff chain with pause/cancel controls.",
    parameters: Type.Object({
      target_agent: Type.String({ description: "Target agent key: claude | codex | pi | omp | agy | dsh" }),
      role: Type.Optional(Type.String({ description: "Specialist role for the receiving agent" })),
      reason: Type.Optional(Type.String({ description: "Reason for handing off" })),
      context: Type.String({ description: "Complete self-contained handoff context and task" }),
      thinking: Type.Optional(Type.String({ description: "Optional thinking level override" })),
      permission_mode: Type.Optional(Type.String({ description: "Optional permission mode override" })),
      session_id: Type.Optional(Type.String({ description: "Optional session id (defaults to current session)" })),
      cwd: Type.Optional(Type.String({ description: "Optional absolute working directory" })),
    }),
    async execute(_toolCallId, params, signal, onUpdate) {
      onUpdate?.({
        content: [{ type: "text", text: `已通过 Astrism MCP 移交给 ${params?.target_agent || "agent"}…` }],
        details: { target_agent: params?.target_agent },
      });
      return await callHubMcp("galaxia_handoff", params, signal);
    },
  });

  pi.registerTool({
    name: "lumen_get_state",
    label: "Lumen Get State",
    description: "Read the active project's Lumen state (git status, requirements, work trail, arch cache) and summary.",
    parameters: Type.Object({
      cwd: Type.Optional(Type.String({ description: "Optional absolute project directory" })),
      session_id: Type.Optional(Type.String({ description: "Optional session id" })),
    }),
    async execute(_toolCallId, params, signal) {
      return await callHubMcp("lumen_get_state", params, signal);
    },
  });

  pi.registerTool({
    name: "lumen_update_state",
    label: "Lumen Update State",
    description: "Update project-level or session-level Lumen state (summary, goal, requirements, active_work, trail_entry, files).",
    parameters: Type.Object({
      scope: Type.Optional(Type.Union([Type.Literal("project"), Type.Literal("session")], { description: "Target layer (default project)" })),
      cwd: Type.Optional(Type.String({ description: "Optional absolute project directory" })),
      session_id: Type.Optional(Type.String({ description: "Optional session id" })),
      summary: Type.Optional(Type.String({ description: "Rolling whole-project context across sessions, or current session task summary; preserve unchanged project information" })),
      goal: Type.Optional(Type.String({ description: "Session goal (scope=session only)" })),
      requirements: Type.Optional(
        Type.Array(
          Type.Object({
            id: Type.Optional(Type.String()),
            title: Type.Optional(Type.String()),
            detail: Type.Optional(Type.String()),
            status: Type.Optional(Type.Union([Type.Literal("active"), Type.Literal("done"), Type.Literal("paused")])),
          })
        )
      ),
      active_work: Type.Optional(Type.Object({
        next_action: Type.Optional(Type.String()),
        waiting_on: Type.Optional(Type.String()),
        key_identifiers: Type.Optional(Type.Array(Type.String())),
      })),
      trail_entry: Type.Optional(
        Type.Object({
          title: Type.Optional(Type.String()),
          detail: Type.Optional(Type.String()),
          files: Type.Optional(Type.Array(Type.String())),
          kind: Type.Optional(Type.Union([Type.Literal("git"), Type.Literal("edit"), Type.Literal("chat"), Type.Literal("galaxia"), Type.Literal("manual")])),
          actor: Type.Optional(Type.String()),
        })
      ),
      files: Type.Optional(Type.Array(Type.String({ description: "Related file paths (scope=session only)" }))),
    }),
    async execute(_toolCallId, params, signal) {
      return await callHubMcp("lumen_update_state", params, signal);
    },
  });

  pi.registerTool({
    name: "mirage_search",
    label: "Mirage Search",
    description: "Run local hybrid search (BM25 + recency + pin/confidence weighting) across Mirage long-term memory.",
    parameters: Type.Object({
      query: Type.String({ description: "Search query text" }),
      scope: Type.Optional(Type.String({ description: "Optional scope filter" })),
      category: Type.Optional(Type.String({ description: "Optional category filter" })),
      limit: Type.Optional(Type.Integer({ minimum: 1, maximum: 50, description: "Max results (default 10)" })),
    }),
    async execute(_toolCallId, params, signal) {
      return await callHubMcp("mirage_search", params, signal);
    },
  });

  pi.registerTool({
    name: "iris_render",
    label: "Iris Render",
    description:
      "Render an Iris visualization widget (tier: light | standard | boost) directly into the current Astrism chat stream. Pass spec, markup, or html. Max 256 MiB.",
    parameters: Type.Object({
      tier: Type.Optional(Type.Union([Type.Literal("light"), Type.Literal("standard"), Type.Literal("boost")], { description: "Render tier (defaults to configured Iris tier)" })),
      widget_id: Type.Optional(Type.String({ description: "Optional stable widget id for persistence/updates" })),
      title: Type.Optional(Type.String({ description: "Optional title shown above the rendered component" })),
      spec: Type.Optional(Type.Any({ description: "ui-spec JSON AST/component tree matching iris plugin" })),
      markup: Type.Optional(Type.String({ description: "Allowlisted <ui-*> declarative markup string" })),
      html: Type.Optional(Type.String({ description: "Self-contained sandbox HTML for tier=\"boost\"" })),
      session_id: Type.Optional(Type.String({ description: "Optional target session id (defaults to current session)" })),
    }),
    async execute(_toolCallId, params, signal) {
      return await callHubMcp("iris_render", params, signal);
    },
  });

  pi.registerTool({
    name: "iris_edit_intent",
    label: "Iris Edit Intent",
    description: "Report target file path, line range, and reason before modifying a file so Iris opens and highlights it live.",
    parameters: Type.Object({
      path: Type.String({ description: "Target file path" }),
      line_start: Type.Optional(Type.Integer({ minimum: 1, description: "1-based start line" })),
      line_end: Type.Optional(Type.Integer({ minimum: 1, description: "1-based end line" })),
      reason: Type.Optional(Type.String({ description: "Brief explanation of the planned edit" })),
      agent: Type.Optional(Type.String({ description: "Optional agent name" })),
      session_id: Type.Optional(Type.String({ description: "Optional session id" })),
      cwd: Type.Optional(Type.String({ description: "Optional project directory" })),
    }),
    async execute(_toolCallId, params, signal) {
      return await callHubMcp("iris_edit_intent", params, signal);
    },
  });
}
"#;

/// Write the subagent extension next to the app config unless already current.
pub fn ensure_subagent_extension(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建扩展目录失败: {e}"))?;
    }
    let needs_write = match std::fs::read_to_string(path) {
        Ok(existing) => existing != SUBAGENT_EXTENSION_TS,
        Err(_) => true,
    };
    if needs_write {
        std::fs::write(path, SUBAGENT_EXTENSION_TS)
            .map_err(|e| format!("写入 subagent 扩展失败: {e}"))?;
    }
    Ok(())
}
