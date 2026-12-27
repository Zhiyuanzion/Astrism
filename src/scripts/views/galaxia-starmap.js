// Stella & Galaxia 3-Level Zoomable StarMap
// Level 1: global  (Stella core + running projects)
// Level 2: project (Selected project + all conversations/sessions)
// Level 3: session (Main agent + sub-agents / Galaxia Dispersion tasks)
import { renderOrbit } from "./galaxia-orbit.js";
import { icon } from "./library-groups.js";
import { api } from "../api.js";
import { getService, listServices } from "../plugins/services.js";
import { DEFAULT_CHIEF_AVATAR, escapeHtml as esc, store, subscribeStore } from "../store.js";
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

const STATUS_LABELS = {
  recorded: "已记录",
  idle: "空闲",
  waiting: "等待中",
  planning: "运行中",
  running: "运行中",
  working: "运行中",
  busy: "运行中",
  attention: "待处理",
  paused: "已暂停",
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
  return getService("galaxia")?.defaultDispersionMode?.() || "confirm";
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

function collectProjects({ getProjectFolders, isSessionRunning } = {}) {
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

  // 2. Agent session records (enriched with native CLI children from historySessions)
  const historyRows = Array.isArray(store.herdr?.historySessions) ? store.herdr.historySessions : [];
  const historyByManagedId = new Map();
  const historyBySessionId = new Map();
  for (const h of historyRows) {
    if (h.managed_id && !historyByManagedId.has(h.managed_id)) historyByManagedId.set(h.managed_id, h);
    if (h.session_id && !historyBySessionId.has(h.session_id)) historyBySessionId.set(h.session_id, h);
  }
  const matchedHistoryIds = new Set();

  for (const s of store.herdr?.agentSessions || []) {
    const cwd = s.cwd || s.project_dir || s.project || "";
    const proj = ensureProj(cwd);
    if (!proj) continue;
    const key = String(s.id || s.session_id || s.agent_session_id || s.path || "");
    if (!key || proj.sessionKeys.has(key)) continue;
    proj.sessionKeys.add(key);
    const linkedHistory =
      historyByManagedId.get(s.id) ||
      (s.agent_session_id ? historyBySessionId.get(s.agent_session_id) : null) ||
      (s.session_id ? historyBySessionId.get(s.session_id) : null) ||
      null;
    if (linkedHistory?.id) matchedHistoryIds.add(String(linkedHistory.id));
    const children = Array.isArray(s.children) && s.children.length
      ? s.children
      : Array.isArray(linkedHistory?.children)
        ? linkedHistory.children
        : [];
    const rawSt = String(s.status || "").toLowerCase();
    const attention = Boolean(s.attention || rawSt === "attention" || rawSt === "waiting_input");
    const busy = Boolean(
      isSessionRunning?.(key) || s.busy || s.is_busy || ACTIVE_STATES.has(rawSt) || rawSt === "prompting"
    );
    proj.sessions.push({
      id: key,
      sid: String(s.session_id || s.agent_session_id || s.id || key),
      title: s.title || s.summary || linkedHistory?.title || "未命名会话",
      agent: s.agent_type || s.agent || linkedHistory?.agent || "agent",
      model: s.model || linkedHistory?.model || "",
      status: attention ? "attention" : busy ? "working" : rawSt || "idle",
      busy,
      attention,
      path: s.path || linkedHistory?.path || "",
      cwd: proj.path,
      updatedAt: Number(s.updated_at_ms || s.updated_at || s.mtime_ms || 0) || 0,
      children,
      roomId: null,
      raw: s,
    });
  }

  // 2b. Unmatched native CLI history sessions (with their own sub-agent children)
  for (const h of historyRows) {
    if (h.id && matchedHistoryIds.has(String(h.id))) continue;
    const cwd = h.cwd || h.project_dir || h.project || "";
    const proj = ensureProj(cwd);
    if (!proj) continue;
    const key = String(h.id ? `past:${h.id}` : h.session_id || h.path || "");
    if (!key || proj.sessionKeys.has(key)) continue;
    proj.sessionKeys.add(key);
    const rawSt = String(h.status || h.member_status || "").toLowerCase();
    const busy = Boolean(isSessionRunning?.(key) || ACTIVE_STATES.has(rawSt) || h.activity === "working");
    proj.sessions.push({
      id: key,
      sid: String(h.session_id || h.id || key),
      title: h.title || h.summary || "历史会话",
      agent: h.agent || h.agent_type || "agent",
      model: h.model || "",
      status: busy ? "working" : rawSt || "recorded",
      busy,
      attention: false,
      path: h.path || "",
      cwd: proj.path,
      updatedAt: Number(h.updated_at_ms || h.updated_at || h.mtime_ms || 0) || 0,
      children: Array.isArray(h.children) ? h.children : [],
      roomId: null,
      raw: h,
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
    const busy = s.is_live !== false && (s.activity ? s.activity === "working" : ACTIVE_STATES.has(rawSt));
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

    steps.forEach((s, idx) => {
      const rawText = stepText(room, s);
      const task = String(s.task || s.description || s.prompt || s.instruction || s.title || s.reason || "");
      const started = Number(s.started_at_ms || s.created_at_ms || 0);
      const ended = Number(s.updated_at_ms || s.completed_at_ms || 0);
      const elapsedMs = s.duration_ms || (started && ended && ended >= started ? ended - started : 0);
      const agentKey = s.to_agent || s.target_agent || s.agent || room.hive?.active_agent || "antigravity";
      nodes.push({
        id: s.id || `step-node-${idx}`,
        phase: ["plan","proposal"].includes(s.kind) ? "plan" : "execute",
        turn: s.turn,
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

  // Fallback: native child sub-agents from sessionRecord (recursively flattened to match nativeRun)
  const rootChildren = Array.isArray(sessionRecord?.children) ? sessionRecord.children : [];
  const flatNodes = [];
  const seen = new Set();
  function walkChildren(list, parent) {
    for (let idx = 0; idx < list.length; idx++) {
      const child = list[idx];
      if (!child || typeof child !== "object") continue;
      const id = String(child.id || child.path || `child-${flatNodes.length}-${idx}`);
      if (seen.has(id)) continue;
      seen.add(id);
      const agentType = child.agent || child.agent_type || "subagent";
      const name = child.member_name || agentShortName(agentType) || `子代理 ${flatNodes.length + 1}`;
      const task = child.title && child.title !== name && child.title !== child.session_id ? child.title : "";
      const status = child.member_status || child.status || "recorded";
      const member = {
        key: id,
        agent_type: agentType,
        display_name: name,
        role: task,
        model: child.model || "",
        status,
        record: child,
        depth: parent ? parent.depth + 1 : 0,
        parent: parent?.key,
        parentName: parent?.display_name,
      };
      flatNodes.push({
        id,
        agentType,
        name,
        role: task || "子代理",
        model: child.model || "",
        status,
        tone: statusTone(status),
        summary: cleanPreview(child.last_message || child.summary || child.result || task || "有记录", 90),
        task,
        output: child.last_message || child.summary || child.result || "",
        files: normalizeScopeList(child),
        error: child.error || "",
        elapsed: formatDurationMs(child.duration_ms),
        recordKey: id,
        member,
      });
      if (Array.isArray(child.children) && child.children.length) {
        walkChildren(child.children, member);
      }
    }
  }
  walkChildren(rootChildren, null);
  return flatNodes;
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
    page: 0,
    query: "",
    selectedId: null,
    view: null,
    viewKey: "",
    drawerSteerText: "",
    acting: false,
    modeBusy: false,
    modeError: "",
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
    const projects = collectProjects(opts);
    return state.level === "global"
      ? projects.filter(p => p.activeSessions > 0 || p.runningGalaxia > 0)
      : projects;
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
    const rawSid = String(state.sessionId);
    const bareSid = rawSid.replace(/^past:/, "");
    const historyRows = Array.isArray(store.herdr?.historySessions) ? store.herdr.historySessions : [];
    const matchHistoryChildren = (rec) => {
      if (Array.isArray(rec?.children) && rec.children.length) return rec.children;
      const hit = historyRows.find(
        (h) =>
          (rec?.id && (h.managed_id === rec.id || h.id === rec.id || `past:${h.id}` === rec.id)) ||
          (rec?.sid && (h.session_id === rec.sid || h.id === rec.sid)) ||
          (rec?.raw?.agent_session_id && h.session_id === rec.raw.agent_session_id)
      );
      return Array.isArray(hit?.children) ? hit.children : [];
    };

    const list = proj?.sessions || [];
    const hit = list.find(
      (s) =>
        s.id === rawSid ||
        s.sid === rawSid ||
        s.id === bareSid ||
        s.sid === bareSid ||
        s.id === `past:${bareSid}` ||
        s.raw?.agent_session_id === rawSid ||
        s.raw?.agent_session_id === bareSid
    );
    if (hit) {
      const children = matchHistoryChildren(hit);
      return children.length !== (hit.children?.length || 0) ? { ...hit, children } : hit;
    }
    for (const s of store.herdr?.agentSessions || []) {
      if (s.id === rawSid || s.session_id === rawSid || s.agent_session_id === rawSid || s.agent_session_id === bareSid) {
        const rec = {
          id: s.id || rawSid,
          sid: s.session_id || s.agent_session_id || s.id || rawSid,
          title: s.title || state.sessionTitle || "当前对话",
          agent: s.agent_type || s.agent || state.agentType || "agent",
          model: s.model || "",
          status: s.status || "idle",
          cwd: s.cwd || state.projectPath || "",
          children: Array.isArray(s.children) ? s.children : [],
          raw: s,
        };
        rec.children = matchHistoryChildren(rec);
        return rec;
      }
    }
    for (const h of historyRows) {
      if (h.id === rawSid || h.id === bareSid || `past:${h.id}` === rawSid || h.session_id === rawSid || h.session_id === bareSid || h.managed_id === rawSid) {
        return {
          id: h.id ? `past:${h.id}` : rawSid,
          sid: h.session_id || h.id || rawSid,
          title: h.title || state.sessionTitle || "当前对话",
          agent: h.agent || h.agent_type || state.agentType || "agent",
          model: h.model || "",
          status: h.status || h.member_status || "recorded",
          cwd: h.cwd || state.projectPath || "",
          children: Array.isArray(h.children) ? h.children : [],
          raw: h,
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
    if ((store.herdr?.historySessions || []).length > 0) {
      state.loadedSessionsOnce = true;
      return;
    }
    state.loadedSessionsOnce = true;
    if (typeof api?.listAgentSessions === "function") {
      Promise.resolve()
        .then(() => api.listAgentSessions())
        .then((res) => {
          const rows = Array.isArray(res) ? res : Array.isArray(res?.sessions) ? res.sessions : [];
          if (rows.length && !(store.herdr.historySessions || []).length) {
            store.herdr.historySessions = rows;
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

  let currentModel;
  let pendingSelection;
  function cancelSelection() {
    clearTimeout(pendingSelection);
    pendingSelection = null;
  }
  function modeSwitch(mode, global) {
    const attr = global ? "data-global-disp-mode" : "data-disp-mode";
    return `<div class="theme-segmented" role="group" aria-label="色散模式">
      ${[["confirm","确认后色散"],["auto","自动色散"]].map(([key,label]) =>
        `<button class="theme-seg-btn${mode === key ? " is-active" : ""}" ${attr}="${key}" aria-pressed="${mode === key}" ${state.modeBusy ? "disabled" : ""}>${label}</button>`).join("")}
    </div>`;
  }

  function lumenLink(path, lumen) {
    return path ? `<button class="orbit-action" data-open-lumen="${esc(path)}" title="${esc(lumen?.summary || path)}">
      ${icon("lumen")} Lumen${lumen?.dirty ? " · " + lumen.dirty + " 变更" : ""}</button>` : "";
  }

  let activityKey = "";
  function activitySignature(projects) {
    return JSON.stringify(projects.map(p => [p.id, p.name, p.activeSessions, p.runningGalaxia,
      p.totalSessions, p.attentionSessions, p.awaitingDisp]));
  }

  function renderGlobalLevel(projects) {
    activityKey = activitySignature(projects);
    const totalSessions = projects.reduce((n, p) => n + p.totalSessions, 0);
    const activeSessions = projects.reduce((n, p) => n + p.activeSessions, 0);
    const runningGalaxia = projects.reduce((n, p) => n + p.runningGalaxia, 0);
    const dispMode = getGlobalDispersionMode();
    const selectedProj = state.selectedId ? projects.find((p) => p.id === state.selectedId) : null;
    if (state.selectedId && !selectedProj) state.selectedId = null;

    const entries = projects.map(p => {
      const active = p.activeSessions + p.runningGalaxia;
      const pending = p.awaitingDisp + p.attentionSessions;
      return {
        id: p.id, kind: "project", title: p.name, path: p.path,
        tone: pending ? "pending" : active ? "running" : "idle",
        detail: pending ? pending + " 待处理" : active ? active + " 活跃" : p.totalSessions + " 个对话",
      };
    });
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

    return {
      entries, empty: "暂无正在运行的项目",
      core: {
        title: store.nexus?.chief_name || "Stella", detail: projects.length + " 个项目",
        html: `<button class="orbit-stella" type="button" title="打开中枢对话" aria-label="打开中枢对话">
          <img src="${esc(store.nexus?.chief_avatar || DEFAULT_CHIEF_AVATAR)}" alt="">
        </button>`,
      },
      actions: modeSwitch(dispMode, true),
      statsHtml: `<strong>${projects.length}</strong><span>项目</span><span class="hive-map-sep">·</span><strong>${totalSessions}</strong><span>会话</span><span class="hive-map-sep">·</span><strong class="${activeSessions || runningGalaxia ? "is-running" : ""}">${activeSessions + runningGalaxia}</strong><span>活跃</span>`,
      drawerOpen: Boolean(selectedProj),
      drawerHtml,
      overlayHtml: "",
      bannerHtml: "",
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

    const lumen = lumenSummaryOf(ensureLumenProject(proj.path, rerenderSafe));
    const selectedItem = state.selectedId ? items.find((x) => x.id === state.selectedId) : null;
    if (state.selectedId && !selectedItem) state.selectedId = null;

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

    return {
      entries: items.map(item => ({
        ...item, tone: statusTone(item.status),
        detail: [item.kind === "room" ? "协作" : agentShortName(item.agent), STATUS_LABELS[item.status] || item.status].join(" · "),
      })),
      empty: "项目中还没有对话或协作任务。",
      core: { title: proj.name, detail: lumen?.branch && lumen.branch !== "未检出分支" ? lumen.branch : "项目", html: icon("folder", 32), hint: lumen?.summary || proj.path },
      actions: lumenLink(proj.path, lumen),
      statsHtml: `<strong>${proj.totalSessions}</strong><span>会话</span><span class="hive-map-sep">·</span><strong class="${proj.activeSessions ? "is-running" : ""}">${proj.activeSessions}</strong><span>活跃</span>${proj.attentionSessions ? `<span class="hive-map-sep">·</span><strong class="is-warn">${proj.attentionSessions}</strong><span>待处理</span>` : ""}`,
      drawerOpen: Boolean(selectedItem),
      drawerHtml,
      overlayHtml: "",
      bannerHtml: "",
    };
  }

  function renderSessionLevel(proj, room, sessionRec) {
    if (room) syncDispersionDraft(room);
    const nodes = buildLevel3Nodes({ room, sessionRecord: sessionRec });
    const isGroupRoom = Boolean(room && (!room.hive || room.hive.mode === "group"));
    const projected = !room || !room.hive || room.hive.mode === "native" || room.hive.mode === "group";
    const st = room ? roomStatus(room) : sessionRec?.status || "idle";
    const executions = nodes.filter(n => n.phase !== "plan");
    const doneCount = executions.filter(n => n.tone === "done").length;
    const failCount = nodes.filter((n) => n.tone === "failed").length;
    const dispMode = room ? getRoomDispersionMode(room) : getGlobalDispersionMode();
    const pd = room ? getPendingDispersion(room) : null;
    const awaiting = Boolean(pd && pd.status === "awaiting_confirm");

    const lumen = lumenSummaryOf(ensureLumenProject(proj?.path || room?.project_dir || state.projectPath, rerenderSafe));
    const sessLumen = sessionLumenSummaryOf(ensureLumenSession(state.sessionId || room?.session_id, rerenderSafe));
    const chiefName = store.nexus?.chief_name || "Stella";
    const chiefAvatar = store.nexus?.chief_avatar || DEFAULT_CHIEF_AVATAR;

    const planStep = (room?.hive?.steps || []).find((s) => ["plan", "proposal"].includes(s.kind));
    const leadMember = (room?.members || []).find((m) =>
      /主代理|规划|lead|chief|coord/i.test(String(m.role || ""))
    );
    const leadAgent = isGroupRoom
      ? "stella"
      : room?.hive?.lead_agent ||
        planStep?.from_agent ||
        planStep?.agent ||
        planStep?.to_agent ||
        room?.hive?.active_agent ||
        sessionRec?.agent ||
        state.agentType ||
        leadMember?.agent_type ||
        (room?.hive?.mode === "native" ? room?.members?.[0]?.agent_type : "") ||
        room?.members?.[0]?.agent_type ||
        "";
    const centerName = isGroupRoom ? chiefName : leadAgent ? agentShortName(leadAgent) : "主代理";
    const centerGoal = room?.goal || room?.title || sessLumen?.goal || state.sessionTitle || sessionRec?.title || "围绕当前对话色散拆解与并行协作";

    const prism = !projected || awaiting || nodes.length > 0;
    // Native sessions and group chats expose the lead and its children, but no separate plan records.
    const displayNodes = !prism || nodes.some(n => n.phase === "plan") ? nodes : [{
      id: "galaxia:lead", phase: "plan", agentType: leadAgent, name: centerName,
      isChief: isGroupRoom,
      avatarHtml: isGroupRoom ? `<img class="orbit-chief-avatar" src="${esc(chiefAvatar)}" alt="${esc(chiefName)}">` : "",
      role: "主代理", task: centerGoal, status: st, tone: statusTone(st), files: [],
    }, ...nodes];
    const selectedNode = displayNodes.find(n => n.id === state.selectedId);
    if (!selectedNode) state.selectedId = null;
    let drawerHtml = "";
    if (selectedNode) {
      const dis = state.acting ? "disabled" : "";
      const filesHtml = selectedNode.files.length
        ? `<div class="galaxia-node-files">${selectedNode.files.map((f) => `<span class="galaxia-file-chip" title="${esc(f)}">${esc(f)}</span>`).join("")}</div>`
        : `<span class="account-note">未上报文件写入边界</span>`;
      const selectedAvatarHtml = selectedNode.isChief
        ? `<span class="swarm-avatar-badge"><img class="swarm-avatar-img" src="${esc(chiefAvatar)}" alt="${esc(chiefName)}"></span>`
        : badgeAvatar(opts.avatar, selectedNode.agentType, selectedNode.name);
      const selectedAgentLabel = selectedNode.isChief ? chiefName : shortAgentLabel(selectedNode.agentType);
      drawerHtml = `<header class="galaxia-drawer-head">
          ${selectedAvatarHtml}
          <div class="galaxia-drawer-id">
            <strong>${esc(selectedNode.name)}</strong>
            <small>${esc([selectedNode.role, selectedNode.model || selectedAgentLabel].filter(Boolean).join(" · "))}</small>
          </div>
          <button type="button" class="galaxia-drawer-close" data-drawer-close aria-label="关闭抽屉">×</button>
        </header>
        <div class="galaxia-drawer-body">
          <div class="galaxia-drawer-meta">
            ${statusBadge(selectedNode.status)}
            ${selectedNode.elapsed ? `<span class="tag">耗时 ${esc(selectedNode.elapsed)}</span>` : ""}
            <span class="tag">${esc(selectedAgentLabel)}</span>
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

    const workingCount = nodes.filter((n) => ACTIVE_STATES.has(String(n.status || "").toLowerCase())).length;

    return {
      prism,
      entries: displayNodes.map(n => ({
        phase: n.phase || "execute",
        id: n.id, title: n.name, kind: "subagent", agent: n.agentType, role: n.task || n.role,
        html: n.avatarHtml || "",
        tone: n.tone, detail: n.id === "galaxia:lead" ? "主代理" :
          [n.turn ? "第 " + n.turn + " 轮" : "", STATUS_LABELS[n.status] || n.status].filter(Boolean).join(" · "),
      })),
      core: { title: prism ? "色散" : centerName, agent: leadAgent,
        html: isGroupRoom ? `<img src="${esc(chiefAvatar)}" alt="">` : leadAgent ? "" : stellaStarSvg(34),
        detail: executions.length ? doneCount + " / " + executions.length + " 完成" : prism ? "等待执行" : "主代理", hint: centerGoal },
      empty: "暂无子代理，输入 /galaxia 发起协作。",
      actions: (room && !projected ? modeSwitch(dispMode, false) : state.sessionId
        ? `<button class="orbit-action" data-open-chat="${esc(state.sessionId)}">${icon("chat")}打开对话</button>` : "")
        + lumenLink(proj?.path || room?.project_dir || state.projectPath, lumen),
      statsHtml: `<strong>${nodes.length}</strong><span>${projected ? "子代理" : "步骤"}</span><span class="hive-map-sep">·</span><strong class="${workingCount > 0 ? "is-running" : ""}">${workingCount}</strong><span>运行中</span>${failCount > 0 ? `<span class="hive-map-sep">·</span><strong class="is-warn">${failCount}</strong><span>失败</span>` : ""}`,
      drawerOpen: Boolean(selectedNode),
      drawerHtml,
      overlayHtml: room ? renderDispersionOverlay(room) : "",
      bannerHtml,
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

  function orbitViewKey(viewport, mw = 0, mh = 0) {
    return `${state.level}|${state.projectPath}|${state.roomId || state.sessionId}|${viewport.clientWidth}x${viewport.clientHeight}|${mw}x${mh}`;
  }

  function computeFit(viewport, mw, mh) {
    const vw = viewport?.clientWidth || (isCompact ? 380 : 860);
    const vh = viewport?.clientHeight || (isCompact ? 420 : 520);
    const scale = Math.min(1, vw / mw, vh / mh);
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

    currentModel = model;


    root.innerHTML = `
      ${model.bannerHtml}
      ${
        opts.hideNavBar
          ? ""
          : `<header class="galaxia-nav-bar">
        <div class="galaxia-nav-left">
          ${
            opts.hideExit
              ? ""
              : `<button type="button" class="galaxia-exit-btn" data-starmap-exit title="退出星图 (Esc)">
            ${glyphArrowLeft(14)}<span>${esc(opts.exitLabel || "退出星图")}</span>
          </button>
          <span class="galaxia-nav-divider" aria-hidden="true"></span>`
          }
          ${renderBreadcrumb(proj, room, sessionRec)}
        </div>
        <div class="galaxia-nav-right">
          <div class="galaxia-starmap-stats">${model.statsHtml}</div>
        </div>
      </header>`
      }
      <div class="orbit-tools">
        <label class="orbit-search">${icon("find",15)}
          <input type="search" placeholder="搜索${state.level === "global" ? "项目" : state.level === "project" ? "对话" : "子代理"}" aria-label="搜索星图节点" value="${esc(state.query)}">
        </label>
        <div class="orbit-pages" aria-live="polite"></div>
        <div class="orbit-actions">${model.actions}</div>
      </div>
      ${state.modeError ? `<div class="galaxia-tools-error" role="alert">${esc(state.modeError)}</div>` : ""}
      <div class="galaxia-canvas-viewport" aria-label="星图画布">
        <div class="galaxia-stage"></div>
        <aside class="galaxia-drawer${model.drawerOpen ? " is-open" : ""}" aria-label="详情抽屉">${model.drawerHtml}</aside>
        ${model.overlayHtml}
      </div>
      <footer class="orbit-footer">
        <span>${state.level === "session" ? "选择节点查看任务详情" : "单击查看详情 · 双击进入下一层"}</span>
        <div class="orbit-zoom" role="group" aria-label="星图缩放">
          <button data-star-zoom="out" aria-label="缩小">−</button>
          <button data-star-zoom="reset" title="重置为 100%">100%</button>
          <button data-star-zoom="in" aria-label="放大">${icon("plus",14)}</button>
          <button data-star-zoom="fit" aria-label="适应画布" title="适应画布">${icon("expand",15)}</button>
        </div>
      </footer>
    `;

    const viewport = root.querySelector(".galaxia-canvas-viewport");
    if (viewport) {
      const {width,height} = renderOrbit(viewport, model, state, opts.avatar);
      const viewKey = orbitViewKey(viewport, width, height);
      if (!state.view || state.viewKey !== viewKey) {
        state.viewKey = viewKey;
        state.view = computeFit(viewport, width, height);
      }
      applyTransform();
      wireViewportGestures(viewport);
      if (resizeObserver) {
        resizeObserver.disconnect();
        resizeObserver.observe(viewport);
      }
    }
  }

  function rerenderSafe() {
    if (destroyed || !root.isConnected) return;
    if (pendingSelection) return;
    // Preserve active input focus inside dispersion/drawer forms
    const active = document.activeElement;
    if (active && root.contains(active) && (active.matches("input, textarea, select"))) return;
    render();
  }

  function wireViewportGestures(viewport) {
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
        e.target.closest(".orbit-node") ||
        e.target.closest(".orbit-core")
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
    cancelSelection();
    const targetChanged =
      (patch.level && patch.level !== "session") ||
      (patch.sessionId !== undefined && patch.sessionId !== state.sessionId) ||
      (patch.roomId !== undefined && patch.roomId !== state.roomId);
    if (patch.room !== undefined) {
      injectedRoom = patch.room || null;
    } else if (targetChanged) {
      injectedRoom = null;
    }
    if (patch.level) state.level = patch.level;
    if (patch.projectPath !== undefined) state.projectPath = patch.projectPath;
    if (patch.projectName !== undefined) state.projectName = patch.projectName;
    if (patch.sessionId !== undefined) state.sessionId = patch.sessionId;
    if (patch.sessionTitle !== undefined) state.sessionTitle = patch.sessionTitle;
    if (patch.roomId !== undefined) state.roomId = patch.roomId;
    if (patch.agentType !== undefined) state.agentType = patch.agentType;
    state.page = 0;
    state.query = "";
    state.selectedId = null;
    state.view = null;
    state.error = "";
    state.modeError = "";
    render();
  }

  root.addEventListener("input", (e) => {
    const el = e.target;
    if (el.matches(".orbit-search input")) {
      clearDetails();
      state.query = el.value;
      state.page = 0;
      updateOrbit();
      return;
    }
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
    cancelSelection();

    const stella = t.closest(".orbit-stella");
    if (stella) {
      stella.dispatchEvent(new CustomEvent("stella-open-chat", {bubbles: true}));
      return;
    }
    const step = t.closest("[data-orbit-step]");
    if (step) {
      clearDetails();
      state.page += Number(step.dataset.orbitStep);
      updateOrbit();
      return;
    }
    if (t.closest(".orbit-search")) return;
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
      const anchor = t.closest("[data-open-lumen]");
      const path = anchor.dataset.openLumen || currentModel.entries.find(n => n.id === state.selectedId)?.path;
      if (path && opts.onOpenLumen && folderId(path) === folderId(opts.projectPath)) {
        opts.onOpenLumen();
      } else if (path) {
        const { openProjectLumenPopover } = await import("./lumen-popovers.js");
        await openProjectLumenPopover(anchor, path, baseName(path));
      }
      return;
    }

    const globalModeBtn = t.closest("[data-global-disp-mode]");
    const roomModeBtn = t.closest("[data-disp-mode]");
    if (globalModeBtn || roomModeBtn) {
      if (state.modeBusy) return;
      const room = roomModeBtn ? findRoom() : null;
      if (roomModeBtn && !room) return;
      state.modeBusy = true;
      state.modeError = "";
      render();
      try {
        if (globalModeBtn) {
          const svc = getService("galaxia");
          if (!svc?.setDefaultDispersionMode) throw new Error("请先启用 Galaxia 插件");
          await svc.setDefaultDispersionMode(globalModeBtn.dataset.globalDispMode);
        } else {
          const mode = roomModeBtn.dataset.dispMode;
          const next = await api.galaxiaSetDispersionMode(room.id, mode);
          if (room.hive) room.hive.dispersion_mode = next?.hive?.dispersion_mode || mode;
          opts.onRoomUpdate?.(next?.id ? next : room);
        }
      } catch (err) {
        state.modeError = String(err?.message || err);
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
      closeDetails();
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
      const select = () => {
        pendingSelection = null;
        if (destroyed || !root.isConnected) return;
        state.selectedId = node.dataset.nodeId;
        render();
        root.querySelector("[data-drawer-close]")?.focus({preventScroll:true});
      };
      // Keep the original target mounted through the second pointer click.
      if (e.detail && node.dataset.nodeKind !== "subagent") {
        pendingSelection = setTimeout(select, 250);
      } else select();
      return;
    }

    if (t.closest(".galaxia-drawer") || t.closest(".galaxia-dispersion-overlay") || t.closest(".orbit-core")) return;
    if (state.selectedId) closeDetails();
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
    if (pendingSelection) {
      cancelSelection();
    } else if (state.selectedId) {
      closeDetails();
    } else if (state.query) {
      state.query = "";
      state.page = 0;
      render();
    } else handleExit();
  }

  function clearDetails() {
    if (!state.selectedId) return;
    state.selectedId = null;
    const drawer = root.querySelector(".galaxia-drawer");
    drawer.classList.remove("is-open");
    drawer.replaceChildren();
  }

  function closeDetails() {
    const id = state.selectedId;
    state.selectedId = null;
    render();
    Array.from(root.querySelectorAll("[data-node-id]")).find(n => n.dataset.nodeId === id)?.focus({preventScroll:true});
  }

  document.addEventListener("keydown", onKeydown, true);

  function updateOrbit() {
    const vp = root.querySelector(".galaxia-canvas-viewport");
    if (!vp || !currentModel) return;
    cancelSelection();
    const {width,height} = renderOrbit(vp, currentModel, state, opts.avatar);
    state.viewKey = orbitViewKey(vp);
    state.view = computeFit(vp, width, height);
    applyTransform();
  }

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
      if (w && vp.clientHeight && (Number(vp.dataset.vw) !== w ||
          Number(vp.dataset.vh) !== vp.clientHeight)) updateOrbit();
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
    cancelSelection();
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
      else if (String(state.roomId || "").startsWith("native:")) state.roomId = "";
      rerenderSafe();
    },
    syncActivity() {
      if (state.level === "global" && activitySignature(resolveProjects()) !== activityKey) rerenderSafe();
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
