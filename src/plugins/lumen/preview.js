// Browser preview fixture for Lumen plugin (no Tauri backend required).
const STORAGE_KEY = "hub.lumen.preview.v1";

function defaultStore() {
  const now = Date.now();
  const cwd = "d:/code/panel";
  return {
    activeCwd: cwd,
    projects: {
      [cwd]: {
        cwd,
        project_hash: "a1b2c3d4e5f60718",
        project_status: {
          branch: "feat/stella-galaxia",
          dirty_files: [
            "?? src-tauri/src/plugins/lumen.rs",
            "?? src/plugins/lumen/view.js",
            "M src-tauri/src/plugins/mod.rs",
          ],
          recent_commits: [
            "fe2b7ed fix: keep shared memory edits intact and scope prediction cancel",
            "cf07210 feat: register the bundled Swarm MCP skill and update agent port",
            "345de4c feat: composer predictions, Swarm Hive plugin, LaTeX math render",
          ],
          summary: "分支 feat/stella-galaxia · 3 个未提交改动 · 2 项进行中需求",
          manual_summary: false,
          updated_at_ms: now - 45_000,
        },
        user_requirements: [
          {
            id: "req-1",
            title: "完成 Lumen 三大维度状态面板",
            detail: "展示项目现状、用户需求与工作轨迹，按项目路径隔离存储在配置目录。",
            status: "active",
            updated_at_ms: now - 180_000,
          },
          {
            id: "req-2",
            title: "对接 Stella 与 Spark Efficient 上下文注入",
            detail: "提供 format_prompt_context 与 lumen_get_state 工具契约。",
            status: "active",
            updated_at_ms: now - 360_000,
          },
          {
            id: "req-3",
            title: "评估架构图缓存失效策略",
            detail: "在文件变更后调用 mark_arch_dirty 标记脏缓存。",
            status: "paused",
            updated_at_ms: now - 900_000,
          },
        ],
        work_trail: [
          {
            id: "tr-1",
            kind: "edit",
            actor: "codex",
            title: "新建 Lumen Rust 状态插件与单元测试",
            detail: "完成 SHA-256 隔离存储、Git 快照与上下文格式化。",
            files: ["src-tauri/src/plugins/lumen.rs"],
            at_ms: now - 120_000,
          },
          {
            id: "tr-2",
            kind: "galaxia",
            actor: "stella",
            title: "并行派发 Wave 1 模块实现",
            detail: "拆分 Lumen、Mirage、Spark 独立文件域并行开发。",
            files: ["src/plugins/lumen/view.js", "src/plugins/lumen/style.css"],
            at_ms: now - 420_000,
          },
          {
            id: "tr-3",
            kind: "git",
            actor: "git",
            title: "检出分支 feat/stella-galaxia",
            detail: "基于 fe2b7ed 启动下一代架构迁移。",
            files: [],
            at_ms: now - 1_800_000,
          },
        ],
        arch_cache: { dirty: false, nodes: 18 },
        updated_at_ms: now - 45_000,
      },
    },
  };
}

function loadStore() {
  try {
    const parsed = JSON.parse(localStorage.getItem(STORAGE_KEY) || "null");
    if (parsed && parsed.projects && typeof parsed.projects === "object") {
      if (!parsed.sessions || typeof parsed.sessions !== "object") parsed.sessions = {};
      return parsed;
    }
  } catch {}
  const fresh = defaultStore();
  fresh.sessions = {};
  return fresh;
}

function ensureSession(store, sessionId, cwd = "") {
  if (!store.sessions || typeof store.sessions !== "object") store.sessions = {};
  const id = String(sessionId || "").trim();
  if (!id) throw Error("缺少会话 ID");
  if (!store.sessions[id]) {
    store.sessions[id] = {
      session_id: id,
      cwd: String(cwd || "").trim(),
      goal: "",
      summary: "",
      requirements: [],
      trail: [],
      files: [],
      updated_at_ms: 0,
    };
  } else if (cwd && !store.sessions[id].cwd) {
    store.sessions[id].cwd = String(cwd).trim();
  }
  return store.sessions[id];
}

function buildSessionPayload(session) {
  const reqs = session.requirements || [];
  return {
    ...session,
    stats: {
      active_requirements: reqs.filter((r) => r.status === "active").length,
      paused_requirements: reqs.filter((r) => r.status === "paused").length,
      done_requirements: reqs.filter((r) => r.status === "done").length,
      trail_count: (session.trail || []).length,
      file_count: (session.files || []).length,
    },
  };
}

function saveStore(store) {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(store));
  } catch {}
}

function ensureProject(store, cwd) {
  const key = String(cwd || store.activeCwd || "").trim() || "d:/code/panel";
  store.activeCwd = key;
  if (!store.projects[key]) {
    store.projects[key] = {
      cwd: key,
      project_hash: Math.abs(
        [...key].reduce((acc, ch) => (acc * 31 + ch.charCodeAt(0)) | 0, 7),
      )
        .toString(16)
        .padStart(16, "0")
        .slice(0, 16),
      project_status: {
        branch: "",
        dirty_files: [],
        recent_commits: [],
        summary: "",
        manual_summary: false,
        updated_at_ms: 0,
      },
      user_requirements: [],
      work_trail: [],
      arch_cache: null,
      updated_at_ms: Date.now(),
    };
  }
  return store.projects[key];
}

function buildPayload(project, params = {}) {
  const reqs = project.user_requirements || [];
  return {
    ...project,
    settings: {
      auto_track_git: "true",
      auto_extract_requirements: "true",
      max_trail_items: 120,
      max_prompt_chars: 2000,
      aster_compaction_percent: 60,
      fill_mode: "agent",
      synthesis_model: params.synthesis_model || "",
      synthesis_provider: params.synthesis_provider || "magpie",
      synthesis_cli_path: params.synthesis_cli_path || "",
      synthesis_cli_model: params.synthesis_cli_model || "",
    },
    stats: {
      dirty_count: (project.project_status?.dirty_files || []).length,
      active_requirements: reqs.filter((r) => r.status === "active").length,
      paused_requirements: reqs.filter((r) => r.status === "paused").length,
      done_requirements: reqs.filter((r) => r.status === "done").length,
      trail_count: (project.work_trail || []).length,
      has_arch_cache: Boolean(project.arch_cache),
      arch_dirty: Boolean(project.arch_cache?.dirty),
    },
  };
}

function autoSummary(project) {
  const ps = project.project_status;
  const parts = [];
  if (ps.branch) parts.push(`分支 ${ps.branch}`);
  if (ps.dirty_files.length) parts.push(`${ps.dirty_files.length} 个未提交改动`);
  else if (ps.branch) parts.push("工作区干净");
  const active = project.user_requirements.filter((r) => r.status === "active").length;
  if (active) parts.push(`${active} 项进行中需求`);
  return parts.join(" · ");
}

export function preview(command, params = {}) {
  const store = loadStore();
  switch (command) {
    case "getState":
      return buildPayload(ensureProject(store, params.cwd), params);
    case "refreshProject": {
      const p = ensureProject(store, params.cwd);
      p.project_status.updated_at_ms = Date.now();
      p.updated_at_ms = Date.now();
      if (!p.project_status.manual_summary) {
        p.project_status.summary = autoSummary(p);
      }
      saveStore(store);
      return buildPayload(p, params);
    }
    case "upsertRequirement": {
      const p = ensureProject(store, params.cwd);
      const title = String(params.title || "").trim();
      if (!title) throw Error("需求标题不能为空");
      const now = Date.now();
      const id = String(params.id || "").trim() || `req-${now}`;
      const idx = p.user_requirements.findIndex((r) => r.id === id);
      const item = {
        id,
        title,
        detail: String(params.detail ?? (idx >= 0 ? p.user_requirements[idx].detail : "")).trim(),
        status: ["active", "done", "paused"].includes(params.status) ? params.status : "active",
        updated_at_ms: now,
      };
      if (idx >= 0) p.user_requirements[idx] = item;
      else p.user_requirements.unshift(item);
      if (!p.project_status.manual_summary) p.project_status.summary = autoSummary(p);
      p.updated_at_ms = now;
      saveStore(store);
      return buildPayload(p, params);
    }
    case "deleteRequirement": {
      const p = ensureProject(store, params.cwd);
      p.user_requirements = p.user_requirements.filter((r) => r.id !== params.id);
      if (!p.project_status.manual_summary) p.project_status.summary = autoSummary(p);
      p.updated_at_ms = Date.now();
      saveStore(store);
      return buildPayload(p, params);
    }
    case "setSummary": {
      const p = ensureProject(store, params.cwd);
      const summary = String(params.summary || "").trim();
      const manual = params.manual !== undefined ? Boolean(params.manual) : Boolean(summary);
      p.project_status.manual_summary = manual;
      p.project_status.summary = manual ? summary : autoSummary(p);
      p.project_status.updated_at_ms = Date.now();
      p.updated_at_ms = Date.now();
      saveStore(store);
      return buildPayload(p, params);
    }
    case "recordTrail": {
      const p = ensureProject(store, params.cwd);
      const title = String(params.title || "").trim();
      if (!title) throw Error("工作轨迹标题不能为空");
      const now = Date.now();
      p.work_trail.unshift({
        id: `tr-${now}`,
        kind: params.kind || "manual",
        actor: params.actor || "user",
        title,
        detail: String(params.detail || "").trim(),
        files: Array.isArray(params.files) ? params.files : [],
        at_ms: now,
      });
      p.work_trail = p.work_trail.slice(0, 120);
      p.updated_at_ms = now;
      saveStore(store);
      return buildPayload(p, params);
    }
    case "clearTrail": {
      const p = ensureProject(store, params.cwd);
      p.work_trail = [];
      p.updated_at_ms = Date.now();
      saveStore(store);
      return buildPayload(p, params);
    }
    case "listProjects":
      return {
        projects: Object.values(store.projects)
          .map((p) => ({
            hash: p.project_hash,
            cwd: p.cwd,
            branch: p.project_status.branch,
            dirty_count: p.project_status.dirty_files.length,
            active_requirements: p.user_requirements.filter((r) => r.status === "active").length,
            trail_count: p.work_trail.length,
            updated_at_ms: p.updated_at_ms,
          }))
          .sort((a, b) => b.updated_at_ms - a.updated_at_ms),
      };
    case "previewPrompt": {
      const p = ensureProject(store, params.cwd);
      const maxChars = Number(params.max_chars) || 2000;
      const lines = [
        `<lumen_state cwd="${p.cwd}">`,
        "## 项目现状",
        p.project_status.branch ? `- 分支：${p.project_status.branch}` : "",
        p.project_status.summary ? `- 摘要：${p.project_status.summary}` : "",
        "",
        "## 用户需求",
        ...p.user_requirements
          .filter((r) => r.status !== "done")
          .map((r) => `- [${r.status === "paused" ? "暂停" : "进行中"}] ${r.title}${r.detail ? `：${r.detail}` : ""}`),
        "",
        "## 近期工作轨迹",
        ...p.work_trail.slice(0, 6).map((ev) => `- [${ev.kind}|${ev.actor}] ${ev.title}`),
        "</lumen_state>",
      ].filter((line, idx, arr) => line !== "" || (idx > 0 && arr[idx - 1] !== ""));
      const prompt = lines.join("\n").slice(0, maxChars);
      return { cwd: p.cwd, max_chars: maxChars, chars: prompt.length, prompt };
    }
    case "getSessionState":
      return buildSessionPayload(ensureSession(store, params.session_id, params.cwd));
    case "setSessionGoal": {
      const s = ensureSession(store, params.session_id, params.cwd);
      if (params.goal !== undefined) s.goal = String(params.goal || "").trim();
      if (params.summary !== undefined) {
        const next = String(params.summary || "").trim();
        if (next !== (s.summary || "").trim()) s.manual_summary = Boolean(next);
        s.summary = next;
      }
      if (params.cwd) s.cwd = String(params.cwd).trim();
      s.updated_at_ms = Date.now();
      saveStore(store);
      return buildSessionPayload(s);
    }
    case "upsertSessionRequirement": {
      const s = ensureSession(store, params.session_id, params.cwd);
      const title = String(params.title || "").trim();
      if (!title) throw Error("需求标题不能为空");
      const now = Date.now();
      const id = String(params.id || "").trim() || `sreq-${now}`;
      const idx = s.requirements.findIndex((r) => r.id === id);
      const item = {
        id,
        title,
        detail: String(params.detail ?? (idx >= 0 ? s.requirements[idx].detail : "")).trim(),
        status: ["active", "done", "paused"].includes(params.status) ? params.status : "active",
        updated_at_ms: now,
      };
      if (idx >= 0) s.requirements[idx] = item;
      else s.requirements.unshift(item);
      s.updated_at_ms = now;
      saveStore(store);
      return buildSessionPayload(s);
    }
    case "deleteSessionRequirement": {
      const s = ensureSession(store, params.session_id, params.cwd);
      s.requirements = s.requirements.filter((r) => r.id !== params.id);
      s.updated_at_ms = Date.now();
      saveStore(store);
      return buildSessionPayload(s);
    }
    case "recordSessionTrail": {
      const s = ensureSession(store, params.session_id, params.cwd);
      const title = String(params.title || "").trim();
      if (!title) throw Error("工作轨迹标题不能为空");
      const now = Date.now();
      const files = Array.isArray(params.files) ? params.files : [];
      s.trail.unshift({
        id: `strail-${now}`,
        kind: params.kind || "manual",
        actor: params.actor || "user",
        title,
        detail: String(params.detail || "").trim(),
        files,
        at_ms: now,
      });
      s.trail = s.trail.slice(0, 120);
      for (const f of files) {
        if (!s.files.includes(f) && s.files.length < 24) s.files.push(f);
      }
      s.updated_at_ms = now;
      saveStore(store);
      return buildSessionPayload(s);
    }
    case "clearSessionTrail": {
      const s = ensureSession(store, params.session_id, params.cwd);
      s.trail = [];
      s.updated_at_ms = Date.now();
      saveStore(store);
      return buildSessionPayload(s);
    }
    case "synthesizeProject": {
      const p = ensureProject(store, params.cwd);
      const now = Date.now();
      p.project_status.summary = `${autoSummary(p)}（预览模拟 AI 合成）`;
      p.project_status.manual_summary = true;
      p.project_status.updated_at_ms = now;
      p.updated_at_ms = now;
      saveStore(store);
      return buildPayload(p, params);
    }
    case "synthesizeSession": {
      const s = ensureSession(store, params.session_id, params.cwd);
      const now = Date.now();
      if (!s.goal || params.force) s.goal = "完善 Lumen 自动填充流程（预览模拟）";
      if ((!s.summary || params.force) && (!s.manual_summary || params.force)) {
        s.summary = "已基于当前会话记录完成模拟 AI 合成。";
        s.manual_summary = false;
      }
      s.updated_at_ms = now;
      saveStore(store);
      return buildSessionPayload(s);
    }
    default:
      throw Error("预览不支持此命令");
  }
}
