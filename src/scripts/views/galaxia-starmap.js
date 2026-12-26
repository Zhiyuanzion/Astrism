// Stella & Galaxia 3-Level Zoomable StarMap
// Level 1: global  (Stella core + all managed projects)
// Level 2: project (Selected project + all conversations/sessions)
// Level 3: session (Main agent + sub-agents / Galaxia Dispersion tasks)
import { api } from "../api.js";
import { getService, listServices } from "../plugins/services.js";
import { escapeHtml as esc, store, subscribeStore } from "../store.js";
import {
  BUILTIN_AGENT_DEFS,
  agentShortName,
  agentToneFor,
  canonicalAgentKey,
  resolveAgentDef,
} from "../../plugins/agents/shared.js";
import { LIBRARY_STORAGE, folderId } from "./chat-library.js";

const DONE_STATES = new Set(["done", "completed", "recorded", "skipped"]);
const ACTIVE_STATES = new Set(["planning", "working", "running", "busy"]);
const FAIL_STATES = new Set(["failed", "error", "interrupted", "cancelled"]);
const CACHE_TTL_MS = 15_000;
const GLOBAL_DISP_MODE_KEY = "astrism.galaxia.defaultDispersionMode";

const STATUS_LABELS = {
  recorded: "静默",
  idle: "静默",
  waiting: "静默",
  planning: "干活中",
  running: "干活中",
  working: "干活中",
  busy: "干活中",
  attention: "待处理",
  paused: "静默",
  completed: "已完成",
  done: "已完成",
  cancelled: "已取消",
  pending: "待确认",
  skipped: "已跳过",
  failed: "失败",
  error: "失败",
  interrupted: "已中断",
};

const STEP_KIND_LABELS = {
  group: "群聊",
  subagent: "子代理",
  plan: "规划",
  delegate: "委派",
  handoff: "移交",
  complete: "汇总",
  execute: "执行",
  verify: "复核",
  proposal: "提案",
  summary: "汇总",
  question: "答复",
};

const lumenProjectCache = new Map();
const lumenSessionCache = new Map();

function stellaStarSvg(size = 15) {
  return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" aria-hidden="true">
    <path d="M12 2.4L14.35 9.65L21.6 12L14.35 14.35L12 21.6L9.65 14.35L2.4 12L9.65 9.65L12 2.4Z" fill="currentColor" fill-opacity="0.22" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/>
    <circle cx="12" cy="12" r="2" fill="currentColor"/>
  </svg>`;
}

function glyphFolder(size = 15) {
  return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M3 6.5A2 2 0 0 1 5 4.5h4.2l2 2.2H19a2 2 0 0 1 2 2v8.8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>
  </svg>`;
}

function glyphArrowLeft(size = 14) {
  return `<svg width="${size}" height="${size}" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M10 3.2 5.2 8 10 12.8"/><path d="M5.6 8h7.6"/>
  </svg>`;
}

function shortAgentLabel(key) {
  const k = canonicalAgentKey(key, { fuzzy: true });
  if (!k) return "agent";
  return k.length <= 10 ? k : `${k.slice(0, 9)}…`;
}

function statusTone(st) {
  const s = String(st || "").toLowerCase();
  if (DONE_STATES.has(s)) return "done";
  if (ACTIVE_STATES.has(s)) return "running";
  if (FAIL_STATES.has(s)) return "failed";
  if (s === "attention") return "attention";
  if (s === "paused") return "paused";
  if (s === "pending") return "pending";
  return "idle";
}

function statusBadge(st) {
  const s = String(st || "idle").toLowerCase();
  const tone = statusTone(s);
  const label = STATUS_LABELS[s] || s;
  const cls =
    tone === "done"
      ? "is-done"
      : tone === "running"
        ? "is-running"
        : tone === "failed"
          ? "is-failed"
          : tone === "attention" || tone === "pending" || tone === "paused"
            ? "is-pending"
            : "is-idle";
  return `<span class="galaxia-status-tag ${cls}">${esc(label)}</span>`;
}

function defaultAvatarHtml(agentType, name) {
  const tone = agentToneFor(agentType);
  const label = String(name || agentShortName(agentType) || agentType || "?")
    .trim()
    .slice(0, 1)
    .toUpperCase();
  return `<span class="swarm-avatar-badge" data-agent-tone="${esc(tone)}">${esc(label)}</span>`;
}

function badgeAvatar(avatarFn, agentType, name) {
  if (typeof avatarFn === "function") {
    const html = avatarFn(agentType);
    if (html) {
      return `<span class="swarm-avatar-badge" data-agent-tone="${esc(agentToneFor(agentType))}">${html}</span>`;
    }
  }
  return defaultAvatarHtml(agentType, name);
}

function baseName(path) {
  const parts = String(path || "")
    .replace(/[\\/]+$/, "")
    .split(/[\\/]/)
    .filter(Boolean);
  return parts[parts.length - 1] || String(path || "默认工作区");
}

function parentHint(path) {
  const clean = String(path || "").replace(/[\\/]+$/, "");
  const m = clean.match(/^(.*)[\\/][^\\/]+$/);
  return m ? m[1] : "";
}

function cleanPreview(text, max = 140) {
  const s = String(text || "")
    .replace(/```[\s\S]*?```/g, " [代码] ")
    .replace(/`([^`]*)`/g, "$1")
    .replace(/\*\*([^*]*)\*\*/g, "$1")
    .replace(/^\s*#{1,6}\s*/gm, "")
    .replace(/\s+/g, " ")
    .trim();
  return s.length > max ? `${s.slice(0, max - 1)}…` : s;
}

function formatDurationMs(ms) {
  const n = Number(ms || 0);
  if (!Number.isFinite(n) || n <= 0) return "";
  if (n < 1000) return `${Math.round(n)}ms`;
  const secs = Math.floor(n / 1000);
  if (secs < 60) return `${secs}s`;
  const mins = Math.floor(secs / 60);
  const rem = secs % 60;
  return rem ? `${mins}m ${rem}s` : `${mins}m`;
}

function normalizeScopeList(item) {
  const raw = item?.files || item?.write_scope || item?.write_files || item?.scope || item?.file_boundaries || [];
  if (Array.isArray(raw)) {
    return raw.map((x) => String(x || "").trim()).filter(Boolean);
  }
  if (typeof raw === "string" && raw.trim()) {
    return raw
      .split(/[,;\n]+/)
      .map((x) => x.trim())
      .filter(Boolean);
  }
  return [];
}

function readLibraryFolderNames() {
  try {
    const raw = JSON.parse(localStorage.getItem(LIBRARY_STORAGE) || "null");
    if (raw && raw.names && typeof raw.names === "object") return raw.names;
  } catch {}
  return {};
}

function getGlobalDispersionMode() {
  const svcMode = getService("galaxia")?.defaultDispersionMode?.();
  if (svcMode === "auto" || svcMode === "confirm") return svcMode;
  try {
    const saved = localStorage.getItem(GLOBAL_DISP_MODE_KEY);
    if (saved === "auto" || saved === "confirm") return saved;
  } catch {}
  return "confirm";
}

function setGlobalDispersionMode(mode) {
  const next = mode === "auto" ? "auto" : "confirm";
  try {
    localStorage.setItem(GLOBAL_DISP_MODE_KEY, next);
  } catch {}
  const svc = getService("galaxia");
  if (typeof svc?.setDefaultDispersionMode === "function") {
    try {
      svc.setDefaultDispersionMode(next);
    } catch {}
  }
  return next;
}

function getRoomDispersionMode(room) {
  const raw = String(
    room?.hive?.dispersion_mode || room?.dispersion_mode || getGlobalDispersionMode()
  ).toLowerCase();
  return raw === "auto" ? "auto" : "confirm";
}

function getPendingDispersion(room) {
  const pd = room?.hive?.pending_dispersion || room?.pending_dispersion || null;
  return pd && typeof pd === "object" ? pd : null;
}

function roomStatus(room) {
  const h = room?.hive;
  if (!h) {
    return (room?.members || []).some((m) => ACTIVE_STATES.has(String(m.status || "").toLowerCase()))
      ? "running"
      : "idle";
  }
  if (h.status && STATUS_LABELS[h.status]) return h.status;
  const steps = Array.isArray(h.steps) ? h.steps : [];
  if (steps.some((s) => s.status === "paused")) return "paused";
  if (steps.some((s) => ACTIVE_STATES.has(String(s.status || "").toLowerCase()) || s.status === "pending")) {
    return "running";
  }
  if (steps.some((s) => s.status === "cancelled")) return "cancelled";
  if (steps.some((s) => s.status === "failed" || s.status === "error")) return "failed";
  if (steps.some((s) => s.status === "interrupted")) return "interrupted";
  if (steps.length > 0) return "completed";
  return "idle";
}

function isRoomBusy(room) {
  const st = roomStatus(room);
  return st === "planning" || st === "running" || st === "working";
}

function getDispersionAgentOptions(room) {
  const byId = new Map();
  for (const svc of listServices("agent:")) {
    const d = svc.value || {};
    const id = String(d.swarmAgentType || d.agentType || d.id || "").trim();
    if (!id || byId.has(id)) continue;
    byId.set(id, String(d.name || d.shortName || agentShortName(id) || id));
  }
  for (const m of room?.members || []) {
    const id = String(m.agent_type || "").trim();
    if (id && !byId.has(id)) byId.set(id, m.display_name || agentShortName(id) || id);
  }
  if (!byId.size) {
    for (const d of BUILTIN_AGENT_DEFS) {
      const id = d.swarmAgentType || d.key;
      if (id && !byId.has(id)) byId.set(id, d.name || d.shortName || id);
    }
  }
  return [...byId.entries()].map(([id, label]) => ({ id, label }));
}

function ensureLumenProject(cwd, onReady) {
  const key = String(cwd || "").trim();
  const svc = getService("lumen");
  if (!svc?.getState) return null;
  const cached = lumenProjectCache.get(key);
  const now = Date.now();
  if (cached && now - cached.at < CACHE_TTL_MS) return cached.data;
  if (cached?.pending) return cached.data || null;
  lumenProjectCache.set(key, { at: cached?.at || 0, data: cached?.data || null, pending: true });
  Promise.resolve()
    .then(() => svc.getState(key || undefined))
    .then((data) => {
      lumenProjectCache.set(key, { at: Date.now(), data: data || null, pending: false });
      onReady?.();
    })
    .catch(() => {
      lumenProjectCache.set(key, { at: Date.now(), data: cached?.data || null, pending: false });
    });
  return cached?.data || null;
}

function ensureLumenSession(sessionId, onReady) {
  const key = String(sessionId || "").trim();
  if (!key) return null;
  const svc = getService("lumen");
  if (typeof svc?.getSessionState !== "function") return null;
  const cached = lumenSessionCache.get(key);
  const now = Date.now();
  if (cached && now - cached.at < CACHE_TTL_MS) return cached.data;
  if (cached?.pending) return cached.data || null;
  lumenSessionCache.set(key, { at: cached?.at || 0, data: cached?.data || null, pending: true });
  Promise.resolve()
    .then(() => svc.getSessionState(key))
    .then((data) => {
      lumenSessionCache.set(key, { at: Date.now(), data: data || null, pending: false });
      onReady?.();
    })
    .catch(() => {
      lumenSessionCache.set(key, { at: Date.now(), data: cached?.data || null, pending: false });
    });
  return cached?.data || null;
}

function lumenSummaryOf(snap) {
  if (!snap || typeof snap !== "object") return null;
  const branch = snap.project_status?.branch || snap.branch || "";
  const dirtyFiles = Array.isArray(snap.project_status?.dirty_files)
    ? snap.project_status.dirty_files
    : Array.isArray(snap.dirty_files)
      ? snap.dirty_files
      : [];
  const dirty = snap.stats?.dirty_count ?? dirtyFiles.length;
  const reqList = Array.isArray(snap.user_requirements) ? snap.user_requirements : [];
  const reqs =
    snap.stats?.active_requirements ??
    reqList.filter((r) => (r.status || "active") === "active").length;
  const summary =
    snap.project_status?.summary ||
    snap.summary ||
    (branch ? `${branch} · ${dirty} 变更 · ${reqs} 需求` : "");
  return { branch: branch || "未检出分支", dirty, reqs, summary, reqList, dirtyFiles };
}

function sessionLumenSummaryOf(snap) {
  if (!snap || typeof snap !== "object") return null;
  const goal = snap.goal || snap.current_goal || snap.title || "";
  const summary = snap.summary || snap.status_summary || snap.note || "";
  const status = snap.status || "";
  const files = Array.isArray(snap.modified_files || snap.files)
    ? (snap.modified_files || snap.files).slice(0, 6)
    : [];
  const text = goal || summary;
  if (!text && !status && !files.length) return null;
  return { goal, summary, status, files };
}

function roomAgentName(room, key) {
  if (!key) return "主代理";
  const m = (room?.members || []).find((x) => (x.key || x.agent_type || x.id) === key);
  if (m?.display_name) return m.display_name;
  return resolveAgentDef(key) ? agentShortName(key) : key;
}

function stepText(room, step) {
  if (step?.reply_id) {
    const msg = (room?.messages || []).find((m) => m.id === step.reply_id);
    if (msg?.content) return String(msg.content);
  }
  return String(step?.result || step?.summary || "");
}

function collectProjects({ getProjectFolders } = {}) {
  const namesMap = readLibraryFolderNames();
  const byId = new Map();

  const ensureProj = (rawPath, explicitName = "") => {
    const path = String(rawPath || "").trim();
    if (!path || path === "-") return null;
    const id = folderId(path) || `path:${path.toLowerCase()}`;
    let entry = byId.get(id);
    if (!entry) {
      entry = {
        id,
        path,
        name: explicitName || namesMap[id] || baseName(path),
        sessions: [],
        sessionKeys: new Set(),
        rooms: [],
        roomIds: new Set(),
      };
      byId.set(id, entry);
    } else if (!entry.name && explicitName) {
      entry.name = explicitName;
    }
    return entry;
  };

  // 1. Caller-provided project folders
  if (typeof getProjectFolders === "function") {
    try {
      for (const f of getProjectFolders() || []) {
        ensureProj(f.path, f.alias || f.name || "");
      }
    } catch {}
  }

  // 2. Agent session records
  for (const s of store.herdr?.agentSessions || []) {
    const cwd = s.cwd || s.project_dir || s.project || "";
    const proj = ensureProj(cwd);
    if (!proj) continue;
    const key = String(s.id || s.session_id || s.agent_session_id || s.path || "");
    if (!key || proj.sessionKeys.has(key)) continue;
    proj.sessionKeys.add(key);
    const rawSt = String(s.status || "").toLowerCase();
    const attention = Boolean(s.attention || rawSt === "attention" || rawSt === "waiting_input");
    const busy = Boolean(
      s.busy || s.is_busy || ACTIVE_STATES.has(rawSt)
    );
    proj.sessions.push({
      id: key,
      sid: String(s.session_id || s.agent_session_id || s.id || key),
      title: s.title || s.summary || "未命名会话",
      agent: s.agent_type || s.agent || "agent",
      model: s.model || "",
      status: attention ? "attention" : busy ? "working" : rawSt || "idle",
      busy,
      attention,
      path: s.path || "",
      cwd: proj.path,
      updatedAt: Number(s.updated_at_ms || s.updated_at || s.mtime_ms || 0) || 0,
      children: Array.isArray(s.children) ? s.children : [],
      roomId: null,
      raw: s,
    });
  }

  // 3. Live terminal / herdr sessions
  for (const s of store.herdr?.sessions || []) {
    const cwd = s.project || s.cwd || "";
    const proj = ensureProj(cwd);
    if (!proj) continue;
    const key = String(s.id || s.session_id || "");
    if (!key || proj.sessionKeys.has(key)) continue;
    proj.sessionKeys.add(key);
    const rawSt = String(s.status || "").toLowerCase();
    const busy = ACTIVE_STATES.has(rawSt);
    const attention = rawSt === "attention" || rawSt === "waiting_input";
    proj.sessions.push({
      id: key,
      sid: key,
      title: s.title || s.agent || "终端会话",
      agent: s.agent || s.labels?.agent || "pwsh",
      model: s.model || "",
      status: attention ? "attention" : busy ? "working" : rawSt.includes("exit") || rawSt.includes("finish") ? "completed" : s.is_live ? "idle" : "recorded",
      busy,
      attention,
      path: "",
      cwd: proj.path,
      updatedAt: 0,
      children: [],
      roomId: null,
      isLive: Boolean(s.is_live),
      raw: s,
    });
  }

  // 4. Swarm / Galaxia rooms
  for (const r of store.nexus?.swarm_rooms || []) {
    const proj = ensureProj(r.project_dir || "默认工作区");
    if (!proj) continue;
    if (proj.roomIds.has(r.id)) continue;
    proj.roomIds.add(r.id);
    proj.rooms.push(r);
  }

  // Sort projects: awaiting confirmation -> running galaxia -> active sessions -> total sessions -> name
  return [...byId.values()]
    .map((p) => {
      const runningGalaxia = p.rooms.filter(isRoomBusy).length;
      const awaitingDisp = p.rooms.filter((r) => getPendingDispersion(r)?.status === "awaiting_confirm").length;
      const activeSessions = p.sessions.filter((s) => s.busy).length;
      const attentionSessions = p.sessions.filter((s) => s.attention).length;
      return {
        ...p,
        runningGalaxia,
        awaitingDisp,
        activeSessions,
        attentionSessions,
        totalSessions: p.sessions.length,
        totalRooms: p.rooms.length,
      };
    })
    .sort((a, b) => {
      if (b.awaitingDisp !== a.awaitingDisp) return b.awaitingDisp - a.awaitingDisp;
      if (b.runningGalaxia !== a.runningGalaxia) return b.runningGalaxia - a.runningGalaxia;
      if (b.activeSessions !== a.activeSessions) return b.activeSessions - a.activeSessions;
      if (b.totalSessions !== a.totalSessions) return b.totalSessions - a.totalSessions;
      return a.name.localeCompare(b.name, "zh-CN");
    });
}

function buildLevel3Nodes({ room, sessionRecord }) {
  if (room) {
    const native = room.hive?.mode === "native";
    const steps = Array.isArray(room.hive?.steps) ? room.hive.steps : [];
    const members = Array.isArray(room.members) ? room.members : [];
    const nodes = [];

    if (native || (!steps.length && members.length)) {
      members.forEach((m, idx) => {
        nodes.push({
          id: m.key || m.id || `${m.agent_type}-${idx}`,
          agentType: m.agent_type || "agent",
          name: m.display_name || agentShortName(m.agent_type) || `子代理 ${idx + 1}`,
          role: m.role || "子代理",
          model: m.model || "",
          status: m.status || "idle",
          tone: statusTone(m.status || "idle"),
          summary: cleanPreview(m.record?.last_message || m.record?.summary || m.record?.result || m.role || "待命中", 90),
          task: m.role || "",
          output: m.record?.last_message || m.record?.summary || m.record?.result || "",
          files: normalizeScopeList(m),
          error: "",
          elapsed: formatDurationMs(m.record?.duration_ms),
          recordKey: native ? m.key : null,
          member: m,
        });
      });
      return nodes;
    }

    const meaningful = steps.filter((s) => s.kind !== "plan" || steps.length === 1);
    meaningful.forEach((s, idx) => {
      const rawText = stepText(room, s);
      const task = String(s.task || s.description || s.prompt || s.instruction || s.title || s.reason || "");
      const started = Number(s.started_at_ms || s.created_at_ms || 0);
      const ended = Number(s.updated_at_ms || s.completed_at_ms || 0);
      const elapsedMs = s.duration_ms || (started && ended && ended >= started ? ended - started : 0);
      const agentKey = s.to_agent || s.target_agent || s.agent || room.hive?.active_agent || "antigravity";
      nodes.push({
        id: s.id || `step-node-${idx}`,
        agentType: agentKey,
        name: s.to_agent && s.from_agent
          ? `${roomAgentName(room, s.from_agent)} → ${roomAgentName(room, s.to_agent)}`
          : roomAgentName(room, agentKey),
        role: s.role || STEP_KIND_LABELS[s.kind] || s.kind || "子代理",
        model: s.model || members.find((m) => m.agent_type === agentKey)?.model || "",
        status: s.status || "pending",
        tone: statusTone(s.status || "pending"),
        summary: cleanPreview(s.error || rawText || task || "等待色散执行…", 90),
        task,
        output: rawText || "",
        files: normalizeScopeList(s),
        error: s.error || "",
        elapsed: formatDurationMs(elapsedMs),
      });
    });

    if (!nodes.length && members.length) {
      members.forEach((m, idx) => {
        nodes.push({
          id: m.key || m.id || `${m.agent_type}-${idx}`,
          agentType: m.agent_type || "agent",
          name: m.display_name || agentShortName(m.agent_type) || `成员 ${idx + 1}`,
          role: m.role || "群聊成员",
          model: m.model || "",
          status: m.status || "idle",
          tone: statusTone(m.status || "idle"),
          summary: cleanPreview(m.role || "待命中", 90),
          task: m.role || "",
          output: "",
          files: normalizeScopeList(m),
          error: "",
          elapsed: "",
        });
      });
    }
    return nodes;
  }

  // Fallback: native child sub-agents from sessionRecord
  const children = Array.isArray(sessionRecord?.children) ? sessionRecord.children : [];
  return children.map((child, idx) => {
    const id = String(child.id || child.path || `child-${idx}`);
    const agentType = child.agent || child.agent_type || "subagent";
    return {
      id,
      agentType,
      name: child.member_name || agentShortName(agentType) || `子代理 ${idx + 1}`,
      role: child.title || "子代理",
      model: child.model || "",
      status: child.member_status || child.status || "recorded",
      tone: statusTone(child.member_status || child.status || "recorded"),
      summary: cleanPreview(child.last_message || child.summary || child.title || "有记录", 90),
      task: child.title || "",
      output: child.last_message || child.summary || child.result || "",
      files: normalizeScopeList(child),
      error: child.error || "",
      elapsed: formatDurationMs(child.duration_ms),
      recordKey: id,
      member: {
        key: id,
        agent_type: agentType,
        display_name: child.member_name || agentShortName(agentType),
        role: child.title || "",
        model: child.model || "",
        status: child.member_status || "recorded",
        record: child,
      },
    };
  });
}

function tryOpenSessionFallback(sid, projectPath) {
  window.dispatchEvent(
    new CustomEvent("herdr:open-session", {
      detail: { sessionId: sid, projectPath },
    })
  );
  if (!sid) return false;
  const escaped = typeof CSS !== "undefined" && CSS.escape ? CSS.escape(sid) : sid.replace(/"/g, '\\"');
  const btn =
    document.querySelector(`#herdr-session-list [data-sid="${escaped}"]`) ||
    document.querySelector(`#herdr-session-list [data-past="${escaped}"]`) ||
    document.querySelector(`[data-sid="${escaped}"]`);
  if (btn instanceof HTMLElement) {
    btn.click();
    return true;
  }
  return false;
}

function tryOpenRoomFallback(roomId) {
  if (!roomId) return false;
  const escaped = typeof CSS !== "undefined" && CSS.escape ? CSS.escape(roomId) : roomId.replace(/"/g, '\\"');
  const row = document.querySelector(`[data-swarm-room="${escaped}"]`);
  if (row instanceof HTMLElement) {
    row.click();
    return true;
  }
  return false;
}

function computeOrbitLayout(count, { baseRx = 260, baseRy = 165, maxRx = 340, maxRy = 215, startAngle = -Math.PI * 0.62, compact = false } = {}) {
  const n = Math.max(0, count);
  if (n === 0) {
    const width = compact ? 420 : 920;
    const height = compact ? 360 : 560;
    return {
      width,
      height,
      cx: width / 2,
      cy: height / 2,
      rx: baseRx,
      ry: baseRy,
      outerRx: baseRx + (compact ? 36 : 64),
      outerRy: baseRy + (compact ? 28 : 40),
      twoRings: false,
      coords: [],
    };
  }
  const twoRings = n > 8;
  const rx = twoRings
    ? Math.min(maxRx - (compact ? 20 : 40), baseRx + 10)
    : n <= 2
      ? Math.max(compact ? 120 : 180, baseRx - (compact ? 10 : 15))
      : Math.min(maxRx, baseRx + n * (compact ? 8 : 10));
  const ry = twoRings
    ? Math.min(maxRy - (compact ? 14 : 20), baseRy + 10)
    : n <= 2
      ? Math.max(compact ? 112 : 130, baseRy - (compact ? 8 : 10))
      : Math.min(maxRy, baseRy + n * (compact ? 5 : 6));
  const outerRx = rx + (compact ? 98 : 145);
  const outerRy = ry + (compact ? 86 : 105);
  const width = compact
    ? Math.max(460, Math.round((twoRings ? outerRx : rx) * 2 + 190))
    : Math.max(960, Math.round((twoRings ? outerRx : rx) * 2 + 280));
  const height = compact
    ? Math.max(400, Math.round((twoRings ? outerRy : ry) * 2 + 165))
    : Math.max(600, Math.round((twoRings ? outerRy : ry) * 2 + 220));
  const cx = width / 2;
  const cy = height / 2;

  const coords = [];
  if (!twoRings) {
    for (let i = 0; i < n; i++) {
      const angle = n === 1 ? Math.PI / 2 : startAngle + (i / n) * Math.PI * 2;
      coords.push({ x: cx + Math.cos(angle) * rx, y: cy + Math.sin(angle) * ry, ring: 0 });
    }
  } else {
    const innerCount = Math.min(6, Math.ceil(n * 0.42));
    const outerCount = n - innerCount;
    for (let i = 0; i < innerCount; i++) {
      const angle = startAngle + (i / innerCount) * Math.PI * 2;
      coords.push({ x: cx + Math.cos(angle) * rx, y: cy + Math.sin(angle) * ry, ring: 0 });
    }
    for (let j = 0; j < outerCount; j++) {
      const angle = startAngle + 0.28 + (j / outerCount) * Math.PI * 2;
      coords.push({ x: cx + Math.cos(angle) * outerRx, y: cy + Math.sin(angle) * outerRy, ring: 1 });
    }
  }
  return {
    width,
    height,
    cx,
    cy,
    rx,
    ry,
    outerRx: twoRings ? outerRx : Math.max(rx + (compact ? 40 : 64), compact ? 190 : 345),
    outerRy: twoRings ? outerRy : Math.max(ry + (compact ? 30 : 40), compact ? 150 : 210),
    twoRings,
    coords,
  };
}

function renderSafeMdFallback(mdFn, text) {
  if (typeof mdFn === "function") return mdFn(text);
  return `<div class="galaxia-plain-text">${esc(text)}</div>`;
}

/**
 * Mount the interactive 3-Level Zoomable StarMap into `hostEl`.
 */
export function mountGalaxiaStarmap(hostEl, initialOptions = {}) {
  if (!hostEl) return null;

  const opts = {
    level: "global",
    projectPath: "",
    projectName: "",
    sessionId: "",
    sessionTitle: "",
    roomId: "",
    agentType: "",
    compact: false,
    exitLabel: "退出星图",
    enableEscape: true,
    onExit: null,
    onRoomUpdate: null,
    onOpenSession: null,
    onOpenRoom: null,
    onReadRecord: null,
    avatar: null,
    markdown: null,
    getProjectFolders: null,
    ...initialOptions,
  };

  const state = {
    level: ["global", "project", "session"].includes(opts.level) ? opts.level : "global",
    projectPath: opts.projectPath || "",
    projectName: opts.projectName || "",
    sessionId: opts.sessionId || "",
    sessionTitle: opts.sessionTitle || "",
    roomId: opts.roomId || "",
    agentType: opts.agentType || "",
    selectedId: null,
    view: null,
    viewKey: "",
    drawerSteerText: "",
    acting: false,
    modeBusy: false,
    error: "",
    dispOpen: true,
    dispKey: "",
    dispDraft: [],
    dispBusy: false,
    dispError: "",
    dispRejectReason: "",
    loadedSessionsOnce: false,
  };

  // Infer level if caller omitted it but passed roomId/sessionId/projectPath
  if (!initialOptions.level) {
    if (state.roomId || state.sessionId) state.level = "session";
    else if (state.projectPath) state.level = "project";
    else state.level = "global";
  }

  let destroyed = false;
  let suppressClick = false;
  let resizeObserver = null;
  let unsubStore = null;
  let injectedRoom = opts.room || null;
  let isCompact = Boolean(opts.compact) || (hostEl.clientWidth > 0 && hostEl.clientWidth <= 560);

  hostEl.innerHTML = `<div class="galaxia-starmap-wrap galaxia-3l-root${isCompact ? " is-compact" : ""}" tabindex="-1"></div>`;
  const root = hostEl.querySelector(".galaxia-starmap-wrap");

  function findRoom() {
    const rooms = store.nexus?.swarm_rooms || [];
    if (state.roomId) {
      const found = rooms.find((r) => r.id === state.roomId);
      if (found) return found;
      if (injectedRoom && injectedRoom.id === state.roomId) return injectedRoom;
    }
    if (state.sessionId) {
      const found = rooms.find((r) => r.session_id === state.sessionId || r.id === state.sessionId);
      if (found) return found;
    }
    if (injectedRoom && (!state.roomId || injectedRoom.id === state.roomId)) {
      return injectedRoom;
    }
    return null;
  }

  function resolveProjects() {
    return collectProjects({ getProjectFolders: opts.getProjectFolders });
  }

  function findCurrentProject(projects) {
    if (!state.projectPath) return projects[0] || null;
    const targetId = folderId(state.projectPath) || `path:${state.projectPath.toLowerCase()}`;
    return (
      projects.find((p) => p.id === targetId || p.path.toLowerCase() === state.projectPath.toLowerCase()) || {
        id: targetId,
        path: state.projectPath,
        name: state.projectName || baseName(state.projectPath),
        sessions: [],
        rooms: [],
        runningGalaxia: 0,
        awaitingDisp: 0,
        activeSessions: 0,
        attentionSessions: 0,
        totalSessions: 0,
        totalRooms: 0,
      }
    );
  }

  function findSessionRecord(proj) {
    if (!state.sessionId) return null;
    const list = proj?.sessions || [];
    const hit = list.find((s) => s.id === state.sessionId || s.sid === state.sessionId);
    if (hit) return hit;
    for (const s of store.herdr?.agentSessions || []) {
      if (s.id === state.sessionId || s.session_id === state.sessionId || s.agent_session_id === state.sessionId) {
        return {
          id: s.id || state.sessionId,
          sid: s.session_id || s.agent_session_id || s.id || state.sessionId,
          title: s.title || state.sessionTitle || "当前对话",
          agent: s.agent_type || s.agent || state.agentType || "agent",
          model: s.model || "",
          status: s.status || "idle",
          cwd: s.cwd || state.projectPath || "",
          children: Array.isArray(s.children) ? s.children : [],
          raw: s,
        };
      }
    }
    return null;
  }

  function syncDispersionDraft(room) {
    const pd = getPendingDispersion(room);
    if (!pd || pd.status !== "awaiting_confirm") {
      state.dispKey = "";
      state.dispDraft = [];
      state.dispError = "";
      return;
    }
    const nextKey = String(pd.id || pd.created_at_ms || JSON.stringify((pd.tasks || []).map((t) => [t.agent, t.role, t.task])));
    if (state.dispKey !== nextKey) {
      state.dispKey = nextKey;
      state.dispOpen = true;
      state.dispError = "";
      state.dispDraft = (Array.isArray(pd.tasks) ? pd.tasks : []).map((t) => ({
        ...t,
        agent: t.agent || t.agent_type || "codex",
        role: t.role || "",
        task: t.task || t.description || t.brief || "",
        files: normalizeScopeList(t),
      }));
    }
  }

  function lazyFetchAgentSessions() {
    if (state.loadedSessionsOnce) return;
    if ((store.herdr?.agentSessions || []).length > 0) {
      state.loadedSessionsOnce = true;
      return;
    }
    state.loadedSessionsOnce = true;
    if (typeof api?.listAgentSessions === "function") {
      Promise.resolve()
        .then(() => api.listAgentSessions(null, 80))
        .then((res) => {
          const rows = Array.isArray(res) ? res : Array.isArray(res?.sessions) ? res.sessions : [];
          if (rows.length && !(store.herdr.agentSessions || []).length) {
            store.herdr.agentSessions = rows;
            if (!destroyed) render();
          }
        })
        .catch(() => {});
    }
  }

  function renderBreadcrumb(proj, room, sessionRec) {
    const projLabel = proj?.name || state.projectName || baseName(state.projectPath || room?.project_dir);
    const sessLabel =
      state.sessionTitle ||
      room?.goal ||
      room?.title ||
      sessionRec?.title ||
      (state.sessionId ? `会话 ${state.sessionId.slice(0, 8)}` : "当前对话");

    const parts = [];
    if (state.level === "global") {
      parts.push(`<span class="galaxia-crumb is-current">Stella 总星图</span>`);
    } else {
      parts.push(`<button type="button" class="galaxia-crumb is-link" data-nav-level="global">Stella 总星图</button>`);
    }

    if (state.level === "project") {
      parts.push(`<span class="galaxia-crumb-sep">›</span>`);
      parts.push(`<span class="galaxia-crumb is-current" title="${esc(proj?.path || state.projectPath)}">${esc(projLabel)}</span>`);
    } else if (state.level === "session") {
      if (proj?.path || state.projectPath || room?.project_dir) {
        parts.push(`<span class="galaxia-crumb-sep">›</span>`);
        parts.push(`<button type="button" class="galaxia-crumb is-link" data-nav-level="project" title="${esc(proj?.path || state.projectPath || room?.project_dir)}">${esc(projLabel)}</button>`);
      }
      parts.push(`<span class="galaxia-crumb-sep">›</span>`);
      parts.push(`<span class="galaxia-crumb is-current" title="${esc(sessLabel)}">${esc(cleanPreview(sessLabel, 36))}</span>`);
    }
    return `<nav class="galaxia-breadcrumb" aria-label="星图层级导航">${parts.join("")}</nav>`;
  }

  function renderDispersionOverlay(room) {
    const pd = getPendingDispersion(room);
    if (!pd || pd.status !== "awaiting_confirm" || !state.dispOpen) return "";
    const agents = getDispersionAgentOptions(room);
    const draft = state.dispDraft || [];
    const dis = state.dispBusy ? "disabled" : "";
    const cardsHtml = draft.length
      ? draft
          .map((task, idx) => {
            const scopes = normalizeScopeList(task);
            const agentOpts = agents
              .map((a) => `<option value="${esc(a.id)}" ${a.id === task.agent ? "selected" : ""}>${esc(a.label)}</option>`)
              .join("");
            const hasCur = agents.some((a) => a.id === task.agent);
            const extraOpt = !hasCur && task.agent ? `<option value="${esc(task.agent)}" selected>${esc(task.agent)}</option>` : "";
            const scopeChips = scopes
              .map(
                (f, fi) =>
                  `<span class="galaxia-scope-chip" title="${esc(f)}">${esc(f)}<button type="button" data-disp-scope-del="${idx}:${fi}" aria-label="移除边界" ${dis}>×</button></span>`
              )
              .join("");
            return `<article class="galaxia-disp-card" data-disp-card="${idx}">
              <div class="galaxia-disp-card-top">
                <span class="galaxia-disp-index">${idx + 1}</span>
                <select class="input galaxia-disp-agent-select" data-disp-field="agent" data-disp-idx="${idx}" aria-label="指派 Agent" ${dis}>${agentOpts}${extraOpt}</select>
                <input class="input galaxia-disp-role-input" type="text" data-disp-field="role" data-disp-idx="${idx}" value="${esc(task.role || "")}" placeholder="角色标签（如 后端 / 前端 / 复核）" ${dis} />
                <button type="button" class="btn btn-sm" data-disp-remove="${idx}" ${dis}>移除</button>
              </div>
              <textarea class="input galaxia-disp-task" data-disp-field="task" data-disp-idx="${idx}" rows="2" placeholder="描述该子代理的具体任务与完成标准…" ${dis}>${esc(task.task || task.description || "")}</textarea>
              <div class="galaxia-disp-scopes">
                <span class="account-note" style="font-size:10.5px;">写入边界：</span>
                ${scopeChips || `<span class="account-note" style="font-size:10.5px;">未限定（建议填写）</span>`}
                <input class="input galaxia-scope-add" type="text" data-disp-scope-input="${idx}" placeholder="+ 添加文件/目录后回车" ${dis} />
              </div>
            </article>`;
          })
          .join("")
      : `<p class="hive-caption" style="text-align:center;">已移除全部子任务，可退回重拆。</p>`;

    return `<div class="galaxia-dispersion-overlay" role="dialog" aria-modal="false" aria-label="Dispersion 色散预览确认">
      <div class="galaxia-dispersion-panel">
        <header class="galaxia-disp-head">
          <div>
            <h3><span class="stella-emblem" style="width:20px;height:20px;">${stellaStarSvg(13)}</span><span>Dispersion 色散拆解预览</span><span class="galaxia-disp-pill" data-state="awaiting_confirm">待确认 · ${draft.length} 项</span></h3>
            <p>${esc(pd.summary || "Stella 已拆解出以下并行子任务。你可以调整指派 Agent、编辑说明与文件写入边界，确认后派发执行。")}</p>
          </div>
          <button type="button" class="btn btn-sm" data-disp-minimize ${dis}>先看星图</button>
        </header>
        <div class="galaxia-disp-list">${cardsHtml}</div>
        ${state.dispError ? `<div class="galaxia-drawer-error" style="margin:0 16px 8px;">${esc(state.dispError)}</div>` : ""}
        <footer class="galaxia-disp-foot">
          <div class="galaxia-disp-reject-row">
            <input class="input" type="text" data-disp-reject-reason value="${esc(state.dispRejectReason || "")}" placeholder="退回重拆意见（可选）…" ${dis} />
            <button type="button" class="btn btn-sm" data-disp-reject ${dis}>退回重拆</button>
          </div>
          <div class="galaxia-disp-cta">
            <button type="button" class="btn btn-sm btn-primary" data-disp-confirm ${state.dispBusy || !draft.length ? "disabled" : ""}>${state.dispBusy ? "派发中…" : "确认色散派发"}</button>
          </div>
        </footer>
      </div>
    </div>`;
  }

  function renderGlobalLevel(projects) {
    const totalSessions = projects.reduce((n, p) => n + p.totalSessions, 0);
    const activeSessions = projects.reduce((n, p) => n + p.activeSessions, 0);
    const runningGalaxia = projects.reduce((n, p) => n + p.runningGalaxia, 0);
    const awaitingDisp = projects.reduce((n, p) => n + p.awaitingDisp, 0);
    const dispMode = getGlobalDispersionMode();
    const layout = computeOrbitLayout(
      projects.length,
      isCompact
        ? { baseRx: 146, baseRy: 142, maxRx: 205, maxRy: 200, compact: true }
        : { baseRx: 280, baseRy: 180, maxRx: 370, maxRy: 235 }
    );
    const { width, height, cx, cy, rx, ry, outerRx, outerRy, coords } = layout;

    const selectedProj = state.selectedId ? projects.find((p) => p.id === state.selectedId) : null;
    if (state.selectedId && !selectedProj) state.selectedId = null;

    const beamsSvg = projects
      .map((p, i) => {
        const { x, y } = coords[i];
        const dx = x - cx;
        const dy = y - cy;
        const mx = cx + dx * 0.5 + dy * 0.12;
        const my = cy + dy * 0.5 - dx * 0.12;
        const stCls =
          p.awaitingDisp > 0
            ? "is-pending"
            : p.runningGalaxia > 0 || p.activeSessions > 0
              ? "is-running"
              : p.totalSessions > 0
                ? "is-done"
                : "is-lumen";
        const cls = ["galaxia-beam", stCls, selectedProj?.id === p.id ? "is-selected" : "", selectedProj && selectedProj.id !== p.id ? "is-dimmed" : ""].filter(Boolean).join(" ");
        return `<path class="${cls}" d="M${cx.toFixed(1)},${cy.toFixed(1)} Q${mx.toFixed(1)},${my.toFixed(1)} ${x.toFixed(1)},${y.toFixed(1)}" />`;
      })
      .join("");

    const projectNodesHtml = projects
      .map((p, i) => {
        const { x, y } = coords[i];
        const lumen = lumenSummaryOf(ensureLumenProject(p.path, rerenderSafe));
        const isSel = selectedProj?.id === p.id;
        const tone = p.awaitingDisp > 0 ? "pending" : p.runningGalaxia > 0 || p.activeSessions > 0 ? "running" : p.totalSessions > 0 ? "done" : "idle";
        const cls = ["galaxia-agent-node", "galaxia-project-node", `is-${tone}`, isSel ? "is-selected" : "", selectedProj && !isSel ? "is-dimmed" : ""].filter(Boolean).join(" ");
        return `<button type="button" class="${cls}" data-node-id="${esc(p.id)}" data-node-kind="project" data-project-path="${esc(p.path)}" style="left:${x.toFixed(1)}px;top:${y.toFixed(1)}px" title="单击查看详情 · 双击进入项目星图">
          <div class="galaxia-node-head">
            <span class="galaxia-proj-icon">${glyphFolder(14)}</span>
            <div class="galaxia-node-id">
              <strong>${esc(p.name)}</strong>
              <span class="galaxia-node-role" title="${esc(p.path)}">${esc(lumen ? lumen.branch : parentHint(p.path) || p.path)}</span>
            </div>
            ${p.awaitingDisp > 0 ? statusBadge("pending") : p.runningGalaxia > 0 ? statusBadge("running") : ""}
          </div>
          <div class="galaxia-node-metrics">
            <span>会话 <strong>${p.totalSessions}</strong>${p.activeSessions > 0 ? ` <em class="is-live">(${p.activeSessions} 活跃)</em>` : ""}</span>
            ${p.runningGalaxia > 0 ? `<span class="is-live">Galaxia ${p.runningGalaxia}</span>` : p.totalRooms > 0 ? `<span>协作 ${p.totalRooms}</span>` : ""}
          </div>
          <div class="galaxia-node-files">
            ${lumen ? `<span class="galaxia-file-chip${lumen.dirty > 0 ? " is-dirty" : ""}">${lumen.dirty} 变更</span><span class="galaxia-file-chip">${lumen.reqs} 需求</span>` : `<span class="galaxia-file-chip">点击查看 Lumen</span>`}
          </div>
        </button>`;
      })
      .join("");

    const centerHtml = `<div class="galaxia-center-node galaxia-stella-core${runningGalaxia > 0 || activeSessions > 0 ? " is-busy" : ""}" style="left:${cx.toFixed(1)}px;top:${cy.toFixed(1)}px">
      <div class="galaxia-center-head">
        <span class="stella-emblem">${stellaStarSvg(17)}</span>
        <div class="galaxia-center-title">
          <strong>${esc(store.nexus?.chief_name || "Stella")}</strong>
          <span>总星图主控核心</span>
        </div>
        ${awaitingDisp > 0 ? statusBadge("pending") : runningGalaxia > 0 ? statusBadge("running") : statusBadge("idle")}
      </div>
      <div class="galaxia-core-stats">
        <div><strong>${projects.length}</strong><span>项目</span></div>
        <div><strong>${activeSessions}</strong><span>活跃会话</span></div>
        <div><strong>${runningGalaxia}</strong><span>色散中</span></div>
      </div>
      <div class="galaxia-mode-switch" role="group" aria-label="默认 Dispersion 色散模式">
        <button type="button" class="galaxia-mode-btn${dispMode === "confirm" ? " is-active" : ""}" data-global-disp-mode="confirm">确认后色散</button>
        <button type="button" class="galaxia-mode-btn${dispMode === "auto" ? " is-active" : ""}" data-global-disp-mode="auto">全自动色散</button>
      </div>
    </div>`;

    let drawerHtml = "";
    if (selectedProj) {
      const lumen = lumenSummaryOf(ensureLumenProject(selectedProj.path, rerenderSafe));
      const reqs = (lumen?.reqList || []).filter((r) => (r.status || "active") === "active").slice(0, 4);
      const sessHtml = selectedProj.sessions.length
        ? selectedProj.sessions
            .slice(0, 8)
            .map(
              (s) => `<button type="button" class="galaxia-drawer-row" data-drill-session="${esc(s.id)}" data-project-path="${esc(selectedProj.path)}" data-session-title="${esc(s.title)}" data-agent-type="${esc(s.agent)}">
                ${badgeAvatar(opts.avatar, s.agent, agentShortName(s.agent))}
                <span class="galaxia-drawer-row-text"><strong>${esc(s.title)}</strong><small>${esc(agentShortName(s.agent))}${s.model ? ` · ${esc(s.model)}` : ""}</small></span>
                ${statusBadge(s.status)}
              </button>`
            )
            .join("")
        : `<span class="account-note">暂无会话记录</span>`;
      const roomHtml = selectedProj.rooms.length
        ? selectedProj.rooms
            .slice(0, 4)
            .map(
              (r) => `<button type="button" class="galaxia-drawer-row" data-drill-room="${esc(r.id)}" data-project-path="${esc(selectedProj.path)}">
                <span class="stella-emblem" style="width:22px;height:22px;">${stellaStarSvg(12)}</span>
                <span class="galaxia-drawer-row-text"><strong>${esc(r.goal || r.title || "Galaxia 任务")}</strong><small>${esc((r.members || []).length)} 位成员</small></span>
                ${statusBadge(roomStatus(r))}
              </button>`
            )
            .join("")
        : "";
      drawerHtml = `<header class="galaxia-drawer-head">
          <span class="galaxia-proj-icon is-lg">${glyphFolder(16)}</span>
          <div class="galaxia-drawer-id">
            <strong>${esc(selectedProj.name)}</strong>
            <small title="${esc(selectedProj.path)}">${esc(selectedProj.path)}</small>
          </div>
          <button type="button" class="galaxia-drawer-close" data-drawer-close aria-label="关闭抽屉">×</button>
        </header>
        <div class="galaxia-drawer-body">
          <div class="galaxia-drawer-meta">
            <span class="tag">${selectedProj.totalSessions} 会话</span>
            ${selectedProj.activeSessions ? `<span class="galaxia-status-tag is-running">${selectedProj.activeSessions} 活跃</span>` : ""}
            ${selectedProj.runningGalaxia ? `<span class="galaxia-status-tag is-running">${selectedProj.runningGalaxia} 色散中</span>` : ""}
          </div>
          <section class="galaxia-drawer-section">
            <h4>Lumen 项目状态</h4>
            ${
              lumen
                ? `<div class="galaxia-drawer-output">
                    <div><strong>分支：</strong><code>${esc(lumen.branch)}</code> · <strong>${lumen.dirty}</strong> 个变更 · <strong>${lumen.reqs}</strong> 项需求</div>
                    ${lumen.summary ? `<p class="galaxia-drawer-sub">${esc(lumen.summary)}</p>` : ""}
                    ${reqs.length ? `<ul class="galaxia-req-list">${reqs.map((r) => `<li>${esc(r.title || r.detail || "")}</li>`).join("")}</ul>` : ""}
                  </div>`
                : `<div class="galaxia-drawer-output"><span class="account-note">Lumen 状态未同步或未启用</span></div>`
            }
          </section>
          ${roomHtml ? `<section class="galaxia-drawer-section"><h4>Galaxia 协作</h4><div class="galaxia-drawer-list">${roomHtml}</div></section>` : ""}
          <section class="galaxia-drawer-section">
            <h4>会话列表 (${selectedProj.totalSessions})</h4>
            <div class="galaxia-drawer-list">${sessHtml}</div>
          </section>
        </div>
        <footer class="galaxia-drawer-foot">
          <div class="galaxia-drawer-actions">
            <button type="button" class="btn btn-sm" data-open-lumen>打开 Lumen</button>
            <button type="button" class="btn btn-sm btn-primary" data-enter-project="${esc(selectedProj.path)}">进入项目星图 ›</button>
          </div>
        </footer>`;
    }

    const emptyHint = !projects.length
      ? `<div class="galaxia-orbit-empty" style="left:${cx.toFixed(1)}px;top:${(cy + 148).toFixed(1)}px">暂未检测到托管项目，添加文件夹或发起对话后将自动呈现。</div>`
      : "";

    return {
      layout,
      statsHtml: `<strong>${projects.length}</strong><span>项目</span><span class="hive-map-sep">·</span><strong>${totalSessions}</strong><span>会话</span><span class="hive-map-sep">·</span><strong class="${activeSessions || runningGalaxia ? "is-running" : ""}">${activeSessions + runningGalaxia}</strong><span>活跃</span>`,
      svgInner: `<ellipse class="galaxia-orbit-ring" cx="${cx}" cy="${cy}" rx="${rx}" ry="${ry}" />
        <ellipse class="galaxia-orbit-ring is-outer" cx="${cx}" cy="${cy}" rx="${outerRx}" ry="${outerRy}" />
        ${beamsSvg}`,
      nodesInner: `${centerHtml}${projectNodesHtml}${emptyHint}`,
      drawerOpen: Boolean(selectedProj),
      drawerHtml,
      overlayHtml: "",
      bannerHtml: "",
      legendHtml: `<span><i class="is-running"></i>活跃 / 色散中</span><span><i class="is-done"></i>已有会话</span><span><i class="is-pending"></i>Dispersion 待确认</span><span>双击项目节点直接钻取</span>`,
    };
  }

  function renderProjectLevel(proj) {
    const items = [
      ...proj.rooms.map((r) => ({
        id: `room:${r.id}`,
        kind: "room",
        roomId: r.id,
        title: r.goal || r.title || "Galaxia 协作",
        agent: r.hive?.active_agent || r.hive?.lead_agent || r.members?.[0]?.agent_type || "antigravity",
        status: getPendingDispersion(r)?.status === "awaiting_confirm" ? "pending" : roomStatus(r),
        busy: isRoomBusy(r),
        attention: getPendingDispersion(r)?.status === "awaiting_confirm",
        model: `${(r.members || []).length} 位成员`,
        room: r,
      })),
      ...proj.sessions.map((s) => ({
        id: `sess:${s.id}`,
        kind: "session",
        sid: s.id,
        session: s,
        title: s.title,
        agent: s.agent,
        status: s.status,
        busy: s.busy,
        attention: s.attention,
        model: s.model,
      })),
    ];

    const layout = computeOrbitLayout(
      items.length,
      isCompact
        ? { baseRx: 144, baseRy: 138, maxRx: 200, maxRy: 195, compact: true }
        : { baseRx: 270, baseRy: 175, maxRx: 365, maxRy: 230 }
    );
    const { width, height, cx, cy, rx, ry, outerRx, outerRy, coords } = layout;
    const lumen = lumenSummaryOf(ensureLumenProject(proj.path, rerenderSafe));
    const lumenX = isCompact
      ? cx + Math.min(148, width * 0.31)
      : cx + Math.min(340, outerRx - 10);
    const lumenY = isCompact
      ? Math.max(54, cy - Math.min(148, height * 0.34))
      : cy - Math.min(198, outerRy - 18);

    const selectedItem = state.selectedId ? items.find((x) => x.id === state.selectedId) : null;
    if (state.selectedId && !selectedItem) state.selectedId = null;

    const beamsSvg = items
      .map((item, i) => {
        const { x, y } = coords[i];
        const dx = x - cx;
        const dy = y - cy;
        const mx = cx + dx * 0.5 + dy * 0.12;
        const my = cy + dy * 0.5 - dx * 0.12;
        const tone = statusTone(item.status);
        const stCls = tone === "running" ? "is-running" : tone === "done" ? "is-done" : tone === "failed" ? "is-failed" : tone === "attention" || tone === "pending" || tone === "paused" ? "is-pending" : "is-lumen";
        const cls = ["galaxia-beam", stCls, selectedItem?.id === item.id ? "is-selected" : "", selectedItem && selectedItem.id !== item.id ? "is-dimmed" : ""].filter(Boolean).join(" ");
        return `<path class="${cls}" d="M${cx.toFixed(1)},${cy.toFixed(1)} Q${mx.toFixed(1)},${my.toFixed(1)} ${x.toFixed(1)},${y.toFixed(1)}" />`;
      })
      .join("");

    const lumenBeam = `<path class="galaxia-beam is-lumen" d="M${cx.toFixed(1)},${cy.toFixed(1)} Q${(cx + 150).toFixed(1)},${(cy - 140).toFixed(1)} ${lumenX.toFixed(1)},${lumenY.toFixed(1)}" />`;
    const lumenSatHtml = `<button type="button" class="galaxia-lumen-sat" data-open-lumen style="left:${lumenX.toFixed(1)}px;top:${lumenY.toFixed(1)}px" title="打开 Lumen 项目状态">
      <div class="galaxia-lumen-sat-head"><strong>◈ Lumen 项目态</strong><small>${lumen ? "已同步" : "打开"}</small></div>
      <div class="galaxia-lumen-branch">${esc(lumen ? lumen.branch : proj.name)}</div>
      <div class="galaxia-lumen-stats"><span>变更 <strong>${lumen ? lumen.dirty : "--"}</strong></span><span>需求 <strong>${lumen ? lumen.reqs : "--"}</strong></span></div>
    </button>`;

    const nodesHtml = items
      .map((item, i) => {
        const { x, y } = coords[i];
        const sessLumen = item.kind === "session" ? sessionLumenSummaryOf(ensureLumenSession(item.sid, rerenderSafe)) : null;
        const tone = statusTone(item.status);
        const isSel = selectedItem?.id === item.id;
        const cls = ["galaxia-agent-node", `is-${tone}`, isSel ? "is-selected" : "", selectedItem && !isSel ? "is-dimmed" : ""].filter(Boolean).join(" ");
        return `<button type="button" class="${cls}" data-node-id="${esc(item.id)}" data-node-kind="${esc(item.kind)}" ${item.kind === "room" ? `data-room-id="${esc(item.roomId)}"` : `data-sid="${esc(item.sid)}" data-session-title="${esc(item.title)}" data-agent-type="${esc(item.agent)}"`} style="left:${x.toFixed(1)}px;top:${y.toFixed(1)}px" title="单击查看详情 · 双击进入对话星图">
          <div class="galaxia-node-head">
            ${item.kind === "room" ? `<span class="stella-emblem" style="width:24px;height:24px;">${stellaStarSvg(13)}</span>` : badgeAvatar(opts.avatar, item.agent, agentShortName(item.agent))}
            <div class="galaxia-node-id">
              <strong>${esc(item.title)}</strong>
              <span class="galaxia-node-role">${esc(item.kind === "room" ? `Galaxia · ${item.model}` : [agentShortName(item.agent), item.model].filter(Boolean).join(" · "))}</span>
            </div>
            ${statusBadge(item.status)}
          </div>
          ${sessLumen?.goal || sessLumen?.summary ? `<p class="galaxia-node-summary">${esc(cleanPreview(sessLumen.goal || sessLumen.summary, 76))}</p>` : ""}
        </button>`;
      })
      .join("");

    const centerHtml = `<div class="galaxia-center-node${proj.runningGalaxia || proj.activeSessions ? " is-busy" : ""}" style="left:${cx.toFixed(1)}px;top:${cy.toFixed(1)}px">
      <div class="galaxia-center-head">
        <span class="galaxia-proj-icon is-lg">${glyphFolder(16)}</span>
        <div class="galaxia-center-title">
          <strong title="${esc(proj.path)}">${esc(proj.name)}</strong>
          <span>${esc(lumen ? lumen.branch : "项目星图")}</span>
        </div>
        ${lumen && lumen.dirty > 0 ? `<span class="galaxia-status-tag is-pending">${lumen.dirty} 变更</span>` : statusBadge(proj.activeSessions > 0 ? "running" : "idle")}
      </div>
      <p class="galaxia-center-goal" title="${esc(proj.path)}">${esc(lumen?.summary || proj.path)}</p>
      <div class="galaxia-core-stats">
        <div><strong>${proj.totalSessions}</strong><span>对话</span></div>
        <div><strong>${proj.activeSessions}</strong><span>活跃</span></div>
        <div><strong>${proj.totalRooms}</strong><span>Galaxia</span></div>
      </div>
    </div>`;

    let drawerHtml = "";
    if (selectedItem) {
      const sessLumen = selectedItem.kind === "session" ? sessionLumenSummaryOf(ensureLumenSession(selectedItem.sid, rerenderSafe)) : null;
      const goalText = selectedItem.kind === "room" ? selectedItem.room?.goal || selectedItem.title : sessLumen?.goal || sessLumen?.summary || "";
      drawerHtml = `<header class="galaxia-drawer-head">
          ${selectedItem.kind === "room" ? `<span class="stella-emblem" style="width:28px;height:28px;">${stellaStarSvg(15)}</span>` : badgeAvatar(opts.avatar, selectedItem.agent, agentShortName(selectedItem.agent))}
          <div class="galaxia-drawer-id">
            <strong>${esc(selectedItem.title)}</strong>
            <small>${esc(selectedItem.kind === "room" ? "Galaxia 协作任务" : [agentShortName(selectedItem.agent), selectedItem.model].filter(Boolean).join(" · "))}</small>
          </div>
          <button type="button" class="galaxia-drawer-close" data-drawer-close aria-label="关闭抽屉">×</button>
        </header>
        <div class="galaxia-drawer-body">
          <div class="galaxia-drawer-meta">
            ${statusBadge(selectedItem.status)}
            <span class="tag">${esc(proj.name)}</span>
          </div>
          <section class="galaxia-drawer-section">
            <h4>${selectedItem.kind === "room" ? "协作目标" : "Lumen 会话状态"}</h4>
            <div class="galaxia-drawer-output">
              ${goalText ? esc(goalText) : `<span class="account-note">${selectedItem.kind === "room" ? "未填写目标" : "暂无会话级 Lumen 摘要"}</span>`}
              ${sessLumen?.summary && sessLumen?.goal && sessLumen.summary !== sessLumen.goal ? `<p class="galaxia-drawer-sub">${esc(sessLumen.summary)}</p>` : ""}
            </div>
          </section>
          ${sessLumen?.files?.length ? `<section class="galaxia-drawer-section"><h4>涉及文件</h4><div class="galaxia-node-files">${sessLumen.files.map((f) => `<span class="galaxia-file-chip">${esc(f)}</span>`).join("")}</div></section>` : ""}
        </div>
        <footer class="galaxia-drawer-foot">
          <div class="galaxia-drawer-actions">
            ${selectedItem.kind === "session" ? `<button type="button" class="btn btn-sm" data-open-chat="${esc(selectedItem.sid)}">打开对话</button>` : `<button type="button" class="btn btn-sm" data-open-room="${esc(selectedItem.roomId)}">打开协作视图</button>`}
            <button type="button" class="btn btn-sm btn-primary" ${selectedItem.kind === "room" ? `data-drill-room="${esc(selectedItem.roomId)}"` : `data-drill-session="${esc(selectedItem.sid)}" data-project-path="${esc(proj.path)}" data-session-title="${esc(selectedItem.title)}" data-agent-type="${esc(selectedItem.agent)}"`}>进入对话星图 ›</button>
          </div>
        </footer>`;
    }

    const emptyHint = !items.length
      ? `<div class="galaxia-orbit-empty" style="left:${cx.toFixed(1)}px;top:${(cy + 148).toFixed(1)}px">该项目暂无对话或 Galaxia 任务。</div>`
      : "";

    return {
      layout,
      statsHtml: `<strong>${proj.totalSessions}</strong><span>会话</span><span class="hive-map-sep">·</span><strong class="${proj.activeSessions ? "is-running" : ""}">${proj.activeSessions}</strong><span>活跃</span>${proj.attentionSessions ? `<span class="hive-map-sep">·</span><strong class="is-warn">${proj.attentionSessions}</strong><span>待处理</span>` : ""}`,
      svgInner: `<ellipse class="galaxia-orbit-ring" cx="${cx}" cy="${cy}" rx="${rx}" ry="${ry}" />
        <ellipse class="galaxia-orbit-ring is-outer" cx="${cx}" cy="${cy}" rx="${outerRx}" ry="${outerRy}" />
        ${lumenBeam}${beamsSvg}`,
      nodesInner: `${centerHtml}${lumenSatHtml}${nodesHtml}${emptyHint}`,
      drawerOpen: Boolean(selectedItem),
      drawerHtml,
      overlayHtml: "",
      bannerHtml: "",
      legendHtml: `<span><i class="is-running"></i>执行中</span><span><i class="is-pending"></i>待处理 / 待确认</span><span><i class="is-done"></i>已完成</span><span><i class="is-lumen"></i>Lumen 项目状态</span><span>双击节点进入对话星图</span>`,
    };
  }

  function renderSessionLevel(proj, room, sessionRec) {
    if (room) syncDispersionDraft(room);
    const nodes = buildLevel3Nodes({ room, sessionRecord: sessionRec });
    const projected = !room || room.hive?.mode === "native" || room.hive?.mode === "group";
    const st = room ? roomStatus(room) : sessionRec?.status || "idle";
    const isBusy = ACTIVE_STATES.has(String(st).toLowerCase()) || nodes.some((n) => n.tone === "running");
    const doneCount = nodes.filter((n) => n.tone === "done").length;
    const failCount = nodes.filter((n) => n.tone === "failed").length;
    const pct = nodes.length ? Math.round((doneCount / nodes.length) * 100) : 0;
    const dispMode = room ? getRoomDispersionMode(room) : getGlobalDispersionMode();
    const pd = room ? getPendingDispersion(room) : null;
    const awaiting = Boolean(pd && pd.status === "awaiting_confirm");

    const layout = computeOrbitLayout(
      nodes.length,
      isCompact
        ? { baseRx: 140, baseRy: 132, maxRx: 196, maxRy: 188, compact: true }
        : { baseRx: 255, baseRy: 162, maxRx: 335, maxRy: 210 }
    );
    const { width, height, cx, cy, rx, ry, outerRx, outerRy, coords } = layout;
    const lumen = lumenSummaryOf(ensureLumenProject(proj?.path || room?.project_dir || state.projectPath, rerenderSafe));
    const sessLumen = sessionLumenSummaryOf(ensureLumenSession(state.sessionId || room?.session_id, rerenderSafe));
    const lumenX = isCompact
      ? cx + Math.min(146, width * 0.31)
      : cx + Math.min(335, outerRx - 10);
    const lumenY = isCompact
      ? Math.max(52, cy - Math.min(144, height * 0.34))
      : cy - Math.min(188, outerRy - 18);

    const selectedNode = state.selectedId ? nodes.find((n) => n.id === state.selectedId) : null;
    if (state.selectedId && !selectedNode) state.selectedId = null;

    const beamsSvg = nodes
      .map((node, i) => {
        const { x, y } = coords[i];
        const dx = x - cx;
        const dy = y - cy;
        const mx = cx + dx * 0.5 + dy * 0.14;
        const my = cy + dy * 0.5 - dx * 0.14;
        const stCls =
          node.tone === "running"
            ? "is-running"
            : node.tone === "done"
              ? "is-done"
              : node.tone === "failed"
                ? "is-failed"
                : "is-pending";
        const cls = ["galaxia-beam", stCls, selectedNode?.id === node.id ? "is-selected" : "", selectedNode && selectedNode.id !== node.id ? "is-dimmed" : ""].filter(Boolean).join(" ");
        return `<path class="${cls}" d="M${cx.toFixed(1)},${cy.toFixed(1)} Q${mx.toFixed(1)},${my.toFixed(1)} ${x.toFixed(1)},${y.toFixed(1)}" />`;
      })
      .join("");

    const showLumenSat = !isCompact;
    const lumenBeam = showLumenSat
      ? `<path class="galaxia-beam is-lumen" d="M${cx.toFixed(1)},${cy.toFixed(1)} Q${(cx + 150).toFixed(1)},${(cy - 140).toFixed(1)} ${lumenX.toFixed(1)},${lumenY.toFixed(1)}" />`
      : "";
    const lumenSatHtml = showLumenSat
      ? `<button type="button" class="galaxia-lumen-sat" data-open-lumen style="left:${lumenX.toFixed(1)}px;top:${lumenY.toFixed(1)}px" title="打开 Lumen 状态系统">
      <div class="galaxia-lumen-sat-head"><strong>◈ Lumen 卫星态</strong><small>${lumen ? "已同步" : "打开"}</small></div>
      <div class="galaxia-lumen-branch">${esc(lumen ? lumen.branch : proj?.name || "默认工作区")}</div>
      <div class="galaxia-lumen-stats"><span>变更 <strong>${lumen ? lumen.dirty : "--"}</strong></span><span>需求 <strong>${lumen ? lumen.reqs : "--"}</strong></span></div>
    </button>`
      : "";

    const agentNodesHtml = nodes
      .map((node, i) => {
        const { x, y } = coords[i];
        const isSel = selectedNode?.id === node.id;
        const cls = ["galaxia-agent-node", `is-${node.tone}`, isSel ? "is-selected" : "", selectedNode && !isSel ? "is-dimmed" : ""].filter(Boolean).join(" ");
        const filesHtml = node.files.length
          ? `<div class="galaxia-node-files">${node.files.slice(0, 2).map((f) => `<span class="galaxia-file-chip">${esc(baseName(f))}</span>`).join("")}${node.files.length > 2 ? `<span class="galaxia-file-chip">+${node.files.length - 2}</span>` : ""}</div>`
          : "";
        return `<button type="button" class="${cls}" data-node-id="${esc(node.id)}" data-node-kind="subagent" style="left:${x.toFixed(1)}px;top:${y.toFixed(1)}px">
          <div class="galaxia-node-head">
            ${badgeAvatar(opts.avatar, node.agentType, node.name)}
            <div class="galaxia-node-id">
              <strong>${esc(node.name)}</strong>
              <span class="galaxia-node-role">${esc(node.role)}</span>
            </div>
            ${statusBadge(node.status)}
          </div>
          <p class="galaxia-node-summary">${esc(node.summary || "待命中")}</p>
          ${filesHtml}
        </button>`;
      })
      .join("");

    const leadAgent = room?.hive?.active_agent || room?.hive?.lead_agent || sessionRec?.agent || state.agentType || "";
    const centerName = room ? (leadAgent ? agentShortName(leadAgent) : "Stella") : agentShortName(leadAgent) || "主代理";
    const centerGoal = room?.goal || room?.title || sessLumen?.goal || state.sessionTitle || sessionRec?.title || "围绕当前对话色散拆解与并行协作";

    const centerHtml = `<div class="galaxia-center-node${isBusy ? " is-busy" : ""}" style="left:${cx.toFixed(1)}px;top:${cy.toFixed(1)}px">
      <div class="galaxia-center-head">
        ${leadAgent && !room ? badgeAvatar(opts.avatar, leadAgent, centerName) : `<span class="stella-emblem">${stellaStarSvg(16)}</span>`}
        <div class="galaxia-center-title">
          <strong>${esc(centerName)}</strong>
          <span>${room ? "Galaxia 领航代理" : "主代理 · 对话星图"}</span>
        </div>
        ${statusBadge(awaiting ? "pending" : st)}
      </div>
      <p class="galaxia-center-goal">${esc(centerGoal)}</p>
      <div class="galaxia-center-progress">
        <span class="galaxia-center-track"><i style="width:${pct}%"></i></span>
        <span>${doneCount}/${nodes.length}</span>
      </div>
      ${
        room && !projected
          ? `<div class="galaxia-mode-switch" role="group" aria-label="Dispersion 色散模式">
              <button type="button" class="galaxia-mode-btn${dispMode === "confirm" ? " is-active" : ""}" data-disp-mode="confirm" ${state.modeBusy ? "disabled" : ""}>确认后色散</button>
              <button type="button" class="galaxia-mode-btn${dispMode === "auto" ? " is-active" : ""}" data-disp-mode="auto" ${state.modeBusy ? "disabled" : ""}>全自动色散</button>
            </div>`
          : state.sessionId
            ? `<button type="button" class="btn btn-sm" style="width:100%;" data-open-chat="${esc(state.sessionId)}">打开对话</button>`
            : ""
      }
    </div>`;

    let drawerHtml = "";
    if (selectedNode) {
      const dis = state.acting ? "disabled" : "";
      const filesHtml = selectedNode.files.length
        ? `<div class="galaxia-node-files">${selectedNode.files.map((f) => `<span class="galaxia-file-chip" title="${esc(f)}">${esc(f)}</span>`).join("")}</div>`
        : `<span class="account-note">未上报文件写入边界</span>`;
      drawerHtml = `<header class="galaxia-drawer-head">
          ${badgeAvatar(opts.avatar, selectedNode.agentType, selectedNode.name)}
          <div class="galaxia-drawer-id">
            <strong>${esc(selectedNode.name)}</strong>
            <small>${esc([selectedNode.role, selectedNode.model || shortAgentLabel(selectedNode.agentType)].filter(Boolean).join(" · "))}</small>
          </div>
          <button type="button" class="galaxia-drawer-close" data-drawer-close aria-label="关闭抽屉">×</button>
        </header>
        <div class="galaxia-drawer-body">
          <div class="galaxia-drawer-meta">
            ${statusBadge(selectedNode.status)}
            ${selectedNode.elapsed ? `<span class="tag">耗时 ${esc(selectedNode.elapsed)}</span>` : ""}
            <span class="tag">${esc(shortAgentLabel(selectedNode.agentType))}</span>
          </div>
          ${selectedNode.task ? `<section class="galaxia-drawer-section"><h4>当前任务</h4><div class="galaxia-drawer-output">${esc(selectedNode.task)}</div></section>` : ""}
          <section class="galaxia-drawer-section"><h4>文件边界 / 改动</h4>${filesHtml}</section>
          ${selectedNode.error ? `<div class="galaxia-drawer-error">${esc(selectedNode.error)}</div>` : ""}
          <section class="galaxia-drawer-section">
            <h4>实时输出与结果</h4>
            <div class="galaxia-drawer-output">${selectedNode.output ? `<div class="md-body">${renderSafeMdFallback(opts.markdown, selectedNode.output)}</div>` : `<span class="account-note">${selectedNode.tone === "running" ? "正在流式执行中…" : "暂无输出记录"}</span>`}</div>
          </section>
          ${selectedNode.recordKey && typeof opts.onReadRecord === "function" ? `<button type="button" class="btn btn-sm" data-open-record="${esc(selectedNode.recordKey)}">查看完整子代理转录</button>` : ""}
        </div>
        ${
          projected
            ? ""
            : `<footer class="galaxia-drawer-foot">
                <textarea class="input" data-starmap-steer-input placeholder="针对「${esc(selectedNode.name)}」插话引导（steer）…" ${dis}>${esc(state.drawerSteerText || "")}</textarea>
                ${state.error ? `<div class="galaxia-drawer-error">${esc(state.error)}</div>` : ""}
                <div class="galaxia-drawer-actions">
                  <div class="galaxia-drawer-actions-left">
                    ${
                      st === "paused"
                        ? `<button type="button" class="btn btn-sm" data-starmap-action="resume" ${dis}>继续</button>`
                        : st === "planning" || st === "running" || st === "working"
                          ? `<button type="button" class="btn btn-sm" data-starmap-action="pause" ${dis}>暂停</button>`
                          : ""
                    }
                    ${
                      st === "planning" || st === "running" || st === "working" || st === "paused"
                        ? `<button type="button" class="btn btn-sm" data-starmap-action="cancel" ${dis}>中止</button>`
                        : ""
                    }
                  </div>
                  <button type="button" class="btn btn-sm btn-primary" data-starmap-steer-send ${dis}>发送插话</button>
                </div>
              </footer>`
        }`;
    }

    const bannerHtml =
      awaiting && !state.dispOpen
        ? `<div class="galaxia-disp-banner"><span><strong>Dispersion 待确认：</strong>Stella 拆解了 ${(pd.tasks || []).length} 个子任务，等待你审核后派发。</span><button type="button" class="btn btn-sm btn-primary" data-disp-reopen>打开预览确认</button></div>`
        : "";

    const emptyHint = !nodes.length
      ? `<div class="galaxia-orbit-empty" style="left:${cx.toFixed(1)}px;top:${(cy + 148).toFixed(1)}px">当前对话暂无子代理或 Galaxia 色散任务。可在 Stella 或对话中输入 <code>/galaxia</code> 发起协作。</div>`
      : "";

    const workingCount = nodes.filter((n) => ACTIVE_STATES.has(String(n.status || "").toLowerCase())).length;
    const silentCount = Math.max(0, nodes.length - workingCount);

    return {
      layout,
      statsHtml: `<strong>${nodes.length}</strong><span>子代理</span><span class="hive-map-sep">·</span><strong class="${workingCount > 0 ? "is-running" : ""}">${workingCount}</strong><span>干活中</span><span class="hive-map-sep">·</span><strong>${silentCount}</strong><span>静默</span>${failCount > 0 ? `<span class="hive-map-sep">·</span><strong class="is-warn">${failCount}</strong><span>失败</span>` : ""}`,
      svgInner: `<ellipse class="galaxia-orbit-ring" cx="${cx}" cy="${cy}" rx="${rx}" ry="${ry}" />
        <ellipse class="galaxia-orbit-ring is-outer" cx="${cx}" cy="${cy}" rx="${outerRx}" ry="${outerRy}" />
        ${lumenBeam}${beamsSvg}`,
      nodesInner: `${centerHtml}${lumenSatHtml}${agentNodesHtml}${emptyHint}`,
      drawerOpen: Boolean(selectedNode),
      drawerHtml,
      overlayHtml: room ? renderDispersionOverlay(room) : "",
      bannerHtml,
      legendHtml: `<span><i class="is-running"></i>干活中</span><span><i class="is-done"></i>静默 / 已完成</span><span><i class="is-pending"></i>待确认</span><span><i class="is-failed"></i>失败 / 中断</span>`,
    };
  }

  function applyTransform() {
    const stage = root.querySelector(".galaxia-stage");
    const readout = root.querySelector('[data-star-zoom="reset"]');
    if (!stage || !state.view) return;
    const v = state.view;
    stage.style.transform = `translate(${v.tx.toFixed(1)}px, ${v.ty.toFixed(1)}px) scale(${v.scale.toFixed(3)})`;
    if (readout) readout.textContent = `${Math.round(v.scale * 100)}%`;
  }

  function computeFit(viewport, mw, mh) {
    const vw = viewport?.clientWidth || (isCompact ? 380 : 860);
    const vh = viewport?.clientHeight || (isCompact ? 420 : 520);
    const pad = isCompact ? 16 : 28;
    const scale = Math.max(isCompact ? 0.42 : 0.45, Math.min(isCompact ? 1.02 : 1.12, Math.min((vw - pad) / mw, (vh - pad) / mh)));
    return { scale, tx: (vw - mw * scale) / 2, ty: (vh - mh * scale) / 2 };
  }

  function render() {
    if (destroyed || !root.isConnected) {
      destroy();
      return;
    }
    root.classList.toggle("is-compact", isCompact);
    lazyFetchAgentSessions();

    const projects = resolveProjects();
    const room = state.level === "session" ? findRoom() : null;
    if (room && !state.projectPath && room.project_dir) state.projectPath = room.project_dir;
    const proj = state.level === "global" ? null : findCurrentProject(projects);
    const sessionRec = state.level === "session" ? findSessionRecord(proj) : null;

    const model =
      state.level === "global"
        ? renderGlobalLevel(projects)
        : state.level === "project"
          ? renderProjectLevel(proj)
          : renderSessionLevel(proj, room, sessionRec);

    const { width, height } = model.layout;
    const viewKey = `${state.level}|${state.projectPath}|${state.roomId || state.sessionId}`;

    root.innerHTML = `
      ${model.bannerHtml}
      <header class="galaxia-nav-bar">
        <div class="galaxia-nav-left">
          <button type="button" class="galaxia-exit-btn" data-starmap-exit title="退出星图 (Esc)">
            ${glyphArrowLeft(14)}<span>${esc(opts.exitLabel || "退出星图")}</span>
          </button>
          <span class="galaxia-nav-divider" aria-hidden="true"></span>
          ${renderBreadcrumb(proj, room, sessionRec)}
        </div>
        <div class="galaxia-nav-right">
          <div class="galaxia-starmap-stats">${model.statsHtml}</div>
          <div class="hive-map-controls" role="group" aria-label="星图缩放控制">
            <button type="button" class="hive-map-btn" data-star-zoom="out" aria-label="缩小" title="缩小">−</button>
            <button type="button" class="hive-map-btn is-readout" data-star-zoom="reset" aria-label="重置为 100%">100%</button>
            <button type="button" class="hive-map-btn" data-star-zoom="in" aria-label="放大" title="放大">+</button>
            <button type="button" class="hive-map-btn" data-star-zoom="fit" aria-label="适应画布">适应画布</button>
          </div>
        </div>
      </header>
      <div class="galaxia-canvas-viewport" data-mw="${width}" data-mh="${height}" aria-label="Stella & Galaxia 3 级星图画布">
        <div class="galaxia-stage" style="width:${width}px;height:${height}px">
          <svg class="galaxia-svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}" role="img" aria-label="星图轨道连线">
            ${model.svgInner}
          </svg>
          <div class="galaxia-nodes-layer">${model.nodesInner}</div>
        </div>
        <aside class="galaxia-drawer${model.drawerOpen ? " is-open" : ""}" aria-label="详情抽屉">${model.drawerHtml}</aside>
        ${model.overlayHtml}
      </div>
      <footer class="galaxia-legend" aria-label="星图图例">${model.legendHtml}</footer>
    `;

    const viewport = root.querySelector(".galaxia-canvas-viewport");
    if (viewport) {
      if (!state.view || state.viewKey !== viewKey) {
        state.viewKey = viewKey;
        state.view = computeFit(viewport, width, height);
      }
      applyTransform();
      wireViewportGestures(viewport, width, height);
      if (resizeObserver) {
        resizeObserver.disconnect();
        resizeObserver.observe(viewport);
      }
    }
  }

  function rerenderSafe() {
    if (destroyed || !root.isConnected) return;
    // Preserve active input focus inside dispersion/drawer forms
    const active = document.activeElement;
    if (active && root.contains(active) && (active.matches("input, textarea, select"))) return;
    render();
  }

  function wireViewportGestures(viewport, mw, mh) {
    const clampScale = (s) => Math.max(0.4, Math.min(2.2, s));
    const zoomAround = (factor, clientX, clientY) => {
      if (!state.view) return;
      const rect = viewport.getBoundingClientRect();
      const px = clientX != null ? clientX - rect.left : (rect.width || 800) / 2;
      const py = clientY != null ? clientY - rect.top : (rect.height || 500) / 2;
      const nextScale = clampScale(state.view.scale * factor);
      const ratio = nextScale / state.view.scale;
      state.view.tx = px - (px - state.view.tx) * ratio;
      state.view.ty = py - (py - state.view.ty) * ratio;
      state.view.scale = nextScale;
      applyTransform();
    };

    viewport.addEventListener(
      "wheel",
      (e) => {
        if (e.target.closest(".galaxia-drawer") || e.target.closest(".galaxia-dispersion-overlay")) return;
        e.preventDefault();
        zoomAround(e.deltaY < 0 ? 1.12 : 0.89, e.clientX, e.clientY);
      },
      { passive: false }
    );

    let drag = null;
    viewport.addEventListener("pointerdown", (e) => {
      if (
        e.button !== 0 ||
        e.target.closest(".galaxia-drawer") ||
        e.target.closest(".galaxia-dispersion-overlay") ||
        e.target.closest(".galaxia-agent-node") ||
        e.target.closest(".galaxia-center-node") ||
        e.target.closest(".galaxia-lumen-sat")
      ) {
        return;
      }
      drag = { x: e.clientX, y: e.clientY, tx: state.view.tx, ty: state.view.ty, moved: false, id: e.pointerId };
    });
    viewport.addEventListener("pointermove", (e) => {
      if (!drag || e.pointerId !== drag.id) return;
      const dx = e.clientX - drag.x;
      const dy = e.clientY - drag.y;
      if (!drag.moved && Math.hypot(dx, dy) > 4) {
        drag.moved = true;
        viewport.classList.add("is-panning");
        try {
          viewport.setPointerCapture(e.pointerId);
        } catch {}
      }
      if (drag.moved) {
        state.view.tx = drag.tx + dx;
        state.view.ty = drag.ty + dy;
        applyTransform();
      }
    });
    const endDrag = (e) => {
      if (!drag || (e.pointerId != null && e.pointerId !== drag.id)) return;
      if (drag.moved) {
        suppressClick = true;
        setTimeout(() => {
          suppressClick = false;
        }, 0);
      }
      viewport.classList.remove("is-panning");
      try {
        viewport.releasePointerCapture(drag.id);
      } catch {}
      drag = null;
    };
    viewport.addEventListener("pointerup", endDrag);
    viewport.addEventListener("pointercancel", endDrag);
  }

  async function runRoomAction(action, content = "") {
    const room = findRoom();
    if (!room || state.acting) return;
    state.acting = true;
    state.error = "";
    render();
    try {
      const next = await api.hiveMessage(room.id, content, action);
      if (next?.hive || next?.id) opts.onRoomUpdate?.(next);
    } catch (err) {
      state.error = String(err?.message || err);
    } finally {
      state.acting = false;
      render();
    }
  }

  function handleExit() {
    if (typeof opts.onExit === "function") opts.onExit();
  }

  function setLevel(patch = {}) {
    if (patch.level) state.level = patch.level;
    if (patch.projectPath !== undefined) state.projectPath = patch.projectPath;
    if (patch.projectName !== undefined) state.projectName = patch.projectName;
    if (patch.sessionId !== undefined) state.sessionId = patch.sessionId;
    if (patch.sessionTitle !== undefined) state.sessionTitle = patch.sessionTitle;
    if (patch.roomId !== undefined) state.roomId = patch.roomId;
    if (patch.agentType !== undefined) state.agentType = patch.agentType;
    state.selectedId = null;
    state.view = null;
    state.error = "";
    render();
  }

  root.addEventListener("input", (e) => {
    const el = e.target;
    if (el.matches("[data-starmap-steer-input]")) {
      state.drawerSteerText = el.value;
      return;
    }
    if (el.matches("[data-disp-reject-reason]")) {
      state.dispRejectReason = el.value;
      return;
    }
    if (el.matches("[data-disp-field]")) {
      const idx = Number(el.dataset.dispIdx);
      const field = el.dataset.dispField;
      if (state.dispDraft[idx]) state.dispDraft[idx][field] = el.value;
    }
  });

  root.addEventListener("change", (e) => {
    const el = e.target;
    if (el.matches("[data-disp-field='agent']")) {
      const idx = Number(el.dataset.dispIdx);
      if (state.dispDraft[idx]) state.dispDraft[idx].agent = el.value;
    }
  });

  root.addEventListener("keydown", (e) => {
    const el = e.target;
    if (el.matches("[data-disp-scope-input]") && e.key === "Enter") {
      e.preventDefault();
      const idx = Number(el.dataset.dispScopeInput);
      const val = el.value.trim();
      if (val && state.dispDraft[idx]) {
        const cur = normalizeScopeList(state.dispDraft[idx]);
        if (!cur.includes(val)) cur.push(val);
        state.dispDraft[idx].files = cur;
        state.dispDraft[idx].write_scope = cur;
        render();
      }
    }
  });

  root.addEventListener("dblclick", (e) => {
    const node = e.target.closest("[data-node-id]");
    if (!node) return;
    const kind = node.dataset.nodeKind;
    if (kind === "project") {
      e.preventDefault();
      setLevel({ level: "project", projectPath: node.dataset.projectPath || "", projectName: "", sessionId: "", roomId: "" });
    } else if (kind === "room") {
      e.preventDefault();
      setLevel({ level: "session", roomId: node.dataset.roomId || "", sessionId: "", sessionTitle: "" });
    } else if (kind === "session") {
      e.preventDefault();
      setLevel({
        level: "session",
        roomId: "",
        sessionId: node.dataset.sid || "",
        sessionTitle: node.dataset.sessionTitle || "",
        agentType: node.dataset.agentType || "",
      });
    }
  });

  root.addEventListener("click", async (e) => {
    if (suppressClick) return;
    const t = e.target;

    if (t.closest("[data-starmap-exit]")) {
      handleExit();
      return;
    }

    const navBtn = t.closest("[data-nav-level]");
    if (navBtn) {
      const target = navBtn.dataset.navLevel;
      if (target === "global") setLevel({ level: "global", sessionId: "", sessionTitle: "", roomId: "" });
      else if (target === "project") setLevel({ level: "project", sessionId: "", sessionTitle: "", roomId: "" });
      return;
    }

    const zoomBtn = t.closest("[data-star-zoom]");
    if (zoomBtn) {
      const viewport = root.querySelector(".galaxia-canvas-viewport");
      const mw = Number(viewport?.dataset.mw) || 960;
      const mh = Number(viewport?.dataset.mh) || 600;
      const act = zoomBtn.dataset.starZoom;
      if (act === "in" && state.view) {
        const rect = viewport.getBoundingClientRect();
        const px = (rect.width || 800) / 2;
        const py = (rect.height || 500) / 2;
        const nextScale = Math.min(2.2, state.view.scale * 1.22);
        const ratio = nextScale / state.view.scale;
        state.view.tx = px - (px - state.view.tx) * ratio;
        state.view.ty = py - (py - state.view.ty) * ratio;
        state.view.scale = nextScale;
        applyTransform();
      } else if (act === "out" && state.view) {
        const rect = viewport.getBoundingClientRect();
        const px = (rect.width || 800) / 2;
        const py = (rect.height || 500) / 2;
        const nextScale = Math.max(0.4, state.view.scale * 0.82);
        const ratio = nextScale / state.view.scale;
        state.view.tx = px - (px - state.view.tx) * ratio;
        state.view.ty = py - (py - state.view.ty) * ratio;
        state.view.scale = nextScale;
        applyTransform();
      } else if (act === "reset") {
        const vw = viewport?.clientWidth || 860;
        const vh = viewport?.clientHeight || 520;
        state.view = { scale: 1, tx: (vw - mw) / 2, ty: (vh - mh) / 2 };
        applyTransform();
      } else if (act === "fit") {
        state.view = computeFit(viewport, mw, mh);
        applyTransform();
      }
      return;
    }

    if (t.closest("[data-open-lumen]")) {
      getService("lumen")?.open?.();
      return;
    }

    const globalModeBtn = t.closest("[data-global-disp-mode]");
    if (globalModeBtn) {
      setGlobalDispersionMode(globalModeBtn.dataset.globalDispMode);
      render();
      return;
    }

    const roomModeBtn = t.closest("[data-disp-mode]");
    if (roomModeBtn && !state.modeBusy) {
      const room = findRoom();
      if (!room) return;
      const mode = roomModeBtn.dataset.dispMode;
      state.modeBusy = true;
      render();
      try {
        const next = await api.galaxiaSetDispersionMode(room.id, mode);
        if (next?.hive || next?.id) opts.onRoomUpdate?.(next);
        else if (room.hive) {
          room.hive.dispersion_mode = mode;
          opts.onRoomUpdate?.(room);
        }
      } catch (err) {
        state.error = String(err?.message || err);
      } finally {
        state.modeBusy = false;
        render();
      }
      return;
    }

    const enterProj = t.closest("[data-enter-project]");
    if (enterProj) {
      setLevel({ level: "project", projectPath: enterProj.dataset.enterProject || "", projectName: "", sessionId: "", roomId: "" });
      return;
    }

    const drillRoom = t.closest("[data-drill-room]");
    if (drillRoom) {
      setLevel({
        level: "session",
        roomId: drillRoom.dataset.drillRoom || "",
        projectPath: drillRoom.dataset.projectPath || state.projectPath,
        sessionId: "",
        sessionTitle: "",
      });
      return;
    }

    const drillSess = t.closest("[data-drill-session]");
    if (drillSess) {
      setLevel({
        level: "session",
        roomId: "",
        sessionId: drillSess.dataset.drillSession || "",
        projectPath: drillSess.dataset.projectPath || state.projectPath,
        sessionTitle: drillSess.dataset.sessionTitle || "",
        agentType: drillSess.dataset.agentType || "",
      });
      return;
    }

    const openChat = t.closest("[data-open-chat]");
    if (openChat) {
      const sid = openChat.dataset.openChat || "";
      if (typeof opts.onOpenSession === "function") opts.onOpenSession(sid, state.projectPath);
      else tryOpenSessionFallback(sid, state.projectPath);
      handleExit();
      return;
    }

    const openRoom = t.closest("[data-open-room]");
    if (openRoom) {
      const rid = openRoom.dataset.openRoom || "";
      if (typeof opts.onOpenRoom === "function") opts.onOpenRoom(rid);
      else tryOpenRoomFallback(rid);
      handleExit();
      return;
    }

    const openRecordBtn = t.closest("[data-open-record]");
    if (openRecordBtn && typeof opts.onReadRecord === "function") {
      const room = findRoom();
      const projects = resolveProjects();
      const proj = findCurrentProject(projects);
      const nodes = buildLevel3Nodes({ room, sessionRecord: findSessionRecord(proj) });
      const node = nodes.find((n) => n.recordKey === openRecordBtn.dataset.openRecord);
      if (node?.member) opts.onReadRecord(node, node.member);
      return;
    }

    if (t.closest("[data-disp-minimize]")) {
      state.dispOpen = false;
      render();
      return;
    }
    if (t.closest("[data-disp-reopen]")) {
      state.dispOpen = true;
      render();
      return;
    }
    const scopeDel = t.closest("[data-disp-scope-del]");
    if (scopeDel) {
      const [iStr, fiStr] = scopeDel.dataset.dispScopeDel.split(":");
      const idx = Number(iStr);
      const fi = Number(fiStr);
      if (state.dispDraft[idx]) {
        const cur = normalizeScopeList(state.dispDraft[idx]);
        cur.splice(fi, 1);
        state.dispDraft[idx].files = cur;
        state.dispDraft[idx].write_scope = cur;
        render();
      }
      return;
    }
    const remBtn = t.closest("[data-disp-remove]");
    if (remBtn) {
      state.dispDraft.splice(Number(remBtn.dataset.dispRemove), 1);
      render();
      return;
    }
    if (t.closest("[data-disp-confirm]") && !state.dispBusy) {
      const room = findRoom();
      if (!room) return;
      state.dispBusy = true;
      state.dispError = "";
      render();
      try {
        const tasks = state.dispDraft.map((d) => ({
          ...d,
          agent: d.agent,
          role: d.role,
          task: d.task,
          files: normalizeScopeList(d),
          write_scope: normalizeScopeList(d),
        }));
        const next = await api.galaxiaConfirmDispersion(room.id, tasks);
        state.dispKey = "";
        state.dispOpen = false;
        if (next?.hive || next?.id) opts.onRoomUpdate?.(next);
      } catch (err) {
        state.dispError = String(err?.message || err);
      } finally {
        state.dispBusy = false;
        render();
      }
      return;
    }
    if (t.closest("[data-disp-reject]") && !state.dispBusy) {
      const room = findRoom();
      if (!room) return;
      state.dispBusy = true;
      state.dispError = "";
      render();
      try {
        const next = await api.galaxiaRejectDispersion(room.id, String(state.dispRejectReason || "").trim());
        state.dispRejectReason = "";
        state.dispKey = "";
        if (next?.hive || next?.id) opts.onRoomUpdate?.(next);
      } catch (err) {
        state.dispError = String(err?.message || err);
      } finally {
        state.dispBusy = false;
        render();
      }
      return;
    }

    if (t.closest("[data-drawer-close]")) {
      state.selectedId = null;
      render();
      return;
    }

    const starmapAction = t.closest("[data-starmap-action]");
    if (starmapAction) {
      runRoomAction(starmapAction.dataset.starmapAction, "");
      return;
    }
    if (t.closest("[data-starmap-steer-send]")) {
      const text = String(state.drawerSteerText || "").trim();
      if (!text) return;
      state.drawerSteerText = "";
      runRoomAction("steer", text);
      return;
    }

    const node = t.closest("[data-node-id]");
    if (node) {
      state.selectedId = node.dataset.nodeId;
      render();
      return;
    }

    if (t.closest(".galaxia-drawer") || t.closest(".galaxia-dispersion-overlay") || t.closest(".galaxia-center-node")) return;
    if (state.selectedId) {
      state.selectedId = null;
      render();
    }
  });

  function onKeydown(e) {
    if (!opts.enableEscape || destroyed || !root.isConnected) return;
    if (e.key !== "Escape" || e.isComposing || document.querySelector("dialog[open]")) return;
    // Ignore if another modal overlay sits above this starmap
    const topModal = document.querySelector(".hub-modal-backdrop");
    if (topModal) return;

    const room = state.level === "session" ? findRoom() : null;
    const pd = room ? getPendingDispersion(room) : null;
    if (pd?.status === "awaiting_confirm" && state.dispOpen) {
      e.preventDefault();
      e.stopPropagation();
      state.dispOpen = false;
      render();
      return;
    }
    e.preventDefault();
    e.stopPropagation();
    handleExit();
  }

  document.addEventListener("keydown", onKeydown, true);

  if (typeof ResizeObserver === "function") {
    resizeObserver = new ResizeObserver(() => {
      if (destroyed || !root.isConnected) return;
      const vp = root.querySelector(".galaxia-canvas-viewport");
      if (!vp) return;
      const w = vp.clientWidth;
      if (w > 0) {
        const nextCompact = Boolean(opts.compact) || w <= 560;
        if (nextCompact !== isCompact) {
          isCompact = nextCompact;
          state.view = null;
          render();
          return;
        }
      }
      if (!state.view) return;
      applyTransform();
    });
  }

  unsubStore = subscribeStore((topic) => {
    if (destroyed || !root.isConnected) {
      destroy();
      return;
    }
    if (topic === "nexus" || topic === "herdr" || topic === "all" || topic === "plugin:galaxia" || topic === "plugin:lumen") {
      rerenderSafe();
    }
  });

  function destroy() {
    if (destroyed) return;
    destroyed = true;
    document.removeEventListener("keydown", onKeydown, true);
    resizeObserver?.disconnect();
    unsubStore?.();
  }

  render();

  return {
    setLevel,
    setRoom(nextRoom) {
      injectedRoom = nextRoom || null;
      if (nextRoom?.id) state.roomId = nextRoom.id;
      rerenderSafe();
    },
    refresh: () => render(),
    update(patch = {}) {
      if (patch.room !== undefined) injectedRoom = patch.room || null;
      Object.assign(opts, patch);
      if (patch.level !== undefined || patch.roomId !== undefined || patch.sessionId !== undefined || patch.projectPath !== undefined) {
        setLevel(patch);
      } else {
        rerenderSafe();
      }
    },
    destroy,
  };
}

// ============================================================================
// Legacy Global Overlay Exports (removed modal; StarMap docks in #swarm-panel)
// ============================================================================

export function closeGalaxiaStarmapOverlay() {
  if (typeof document !== "undefined") {
    document.querySelector("#galaxia-starmap-global-overlay")?.remove();
  }
}

export function openGalaxiaStarmapOverlay() {
  return null;
}

export function ensureGalaxiaStarmapOverlay() {
  // No-op: session & project StarMap now render docked inside `#swarm-panel`.
}
