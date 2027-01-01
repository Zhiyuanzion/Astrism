import { getService, listServices } from "astrism/scripts/plugins/services.js";
import { agentDefinitions, agentKeys, agentGalaxiaType } from "astrism/plugins/agents/shared.js";
import { agentServiceKey } from "astrism/scripts/chat-display.js";
import { api } from "astrism/scripts/api.js";
import { createDocsSnapshotGate } from "./docs-snapshot-gate.js";
import { DEFAULT_CHIEF_AVATAR, escapeHtml, notifyStore, store } from "astrism/scripts/store.js";

export const docsSnapshotGate = createDocsSnapshotGate({
  readDocs: () => api.stellaReadDocs(),
  writeDoc: (name, content) => api.stellaWriteDoc(name, content),
  onAccepted: (snapshot, source) => {
    store.stella.docs = snapshot;
    if (source === "read") notifyStore("stella-docs");
  },
});

let docsRefreshInFlight = null;
let docsRefreshQueued = false;
export function refreshStellaDocs() {
  if (docsRefreshInFlight) { docsRefreshQueued = true; return docsRefreshInFlight; }
  docsRefreshInFlight = (async () => {
    let result;
    do {
      docsRefreshQueued = false;
      result = await docsSnapshotGate.read().catch(() => null);
    } while (docsRefreshQueued && !docsSnapshotGate.pendingWrites);
    return result;
  })().finally(() => { docsRefreshInFlight = null; });
  return docsRefreshInFlight;
}

export const gateway=()=>getService("modelGateway");
export const downloads=()=>getService("downloads");
export const mirageService=()=>getService("mirage");
export const gatewayModels=()=>gateway()?.models || [];











/**
 * Dynamically read Galaxia-eligible agents from active Agent plugins (`agent:*` services)
 * merged with Herdr's enabled agent catalog (for custom non-builtin agents).
 */
export function getPluginGalaxiaAgents() {
  const BUILTIN_AGENT_PLUGIN_SET = new Set(agentKeys());
  const FALLBACK_AGENT_LABELS = Object.fromEntries(agentDefinitions().map(d => [d.galaxiaAgentType || d.key, d.name || d.shortName || d.key]));
  const rows = Array.isArray(store.herdr.agents) ? store.herdr.agents : [];
  const rowByNorm = new Map();
  for (const r of rows) {
    const rawType = r?.agent_type || r?.agentType;
    if (!rawType) continue;
    rowByNorm.set(normalizeAgentKey(rawType), r);
  }

  const pluginServices = listServices("agent:");
  const pluginHostActive = pluginServices.length > 0;
  const byId = new Map();

  // 1. Primary source: active Agent plugins registered in the plugin host.
  for (const svc of pluginServices) {
    const desc = svc.value || {};
    const rawKey = String(desc.key || svc.name.slice("agent:".length)).trim();
    if (!rawKey) continue;
    const id = normalizeAgentKey(rawKey);
    const row = rowByNorm.get(id);
    if (row && row.enabled === false) continue;
    if (!byId.has(id)) {
      byId.set(id, {
        id,
        label: desc.name || row?.display_name || row?.name || FALLBACK_AGENT_LABELS[id] || rawKey,
        available: row ? row.available !== false : true,
        pluginId: desc.pluginId || svc.ownerId || "",
      });
    }
  }

  // 2. Also include custom/non-builtin enabled agents from Herdr catalog
  //    (skip built-in agents whose plugin is disabled when plugin host is active).
  for (const [id, row] of rowByNorm.entries()) {
    if (byId.has(id)) continue;
    if (row.enabled === false) continue;
    const svcKey = agentServiceKey(id);
    if (pluginHostActive && BUILTIN_AGENT_PLUGIN_SET.has(svcKey) && !getService("agent:" + svcKey)) {
      continue;
    }
    byId.set(id, {
      id,
      label: row.display_name || row.name || FALLBACK_AGENT_LABELS[id] || id,
      available: row.available !== false,
      pluginId: "",
    });
  }

  // 3. Fallback only if neither plugins nor catalog have loaded yet.
  if (!byId.size && !pluginHostActive && !rows.length) {
    byId.set("native", { id: "native", label: FALLBACK_AGENT_LABELS.native || "Aureole", available: true, pluginId: "agent-native" });
  }

  return Array.from(byId.values());
}

export function enabledKnownAgents() {
  return getPluginGalaxiaAgents();
}

export function presetAvatars() {
  const own = [{id:DEFAULT_CHIEF_AVATAR,label:"Stella",src:new URL("./assets/gijinka/stella.webp",import.meta.url).href}];
  const extras = [
    {id:"assets/gijinka/zcode.webp",label:"GLM 娘"},
    {id:"assets/gijinka/qwen.webp",label:"Qwen 娘"},
    {id:"assets/gijinka/minimax.webp",label:"MiniMax 娘"},
    ...agentDefinitions().flatMap(d => [
      d.gijinka?.img && {id:d.gijinka.img,label:d.gijinka.name || d.name},
      d.avatar && {id:d.avatar,label:d.name},
    ].filter(Boolean)),
  ];
  return [...own,...extras].filter((a,i,all)=>all.findIndex(x=>x.id===a.id)===i).map(a=>({...a,src:a.src||a.id}));
}
export function resolveStellaAvatar(value) {
  return !value || value === DEFAULT_CHIEF_AVATAR ? new URL("./assets/gijinka/stella.webp",import.meta.url).href : value;
}

export const KIND_LABELS = {
  agent: "Agent 执行",
  galaxia: "创建群聊",
  aria2: "aria2 下载",
  schedule: "定时巡检",
  memory: "长期记忆",
};

export const STEP_STATUS_MAP = {
  pending: { text: "待确认", cls: "" },
  dispatched: { text: "已派发", cls: "is-live" },
  done: { text: "已完成", cls: "is-done" },
  failed: { text: "失败", cls: "is-err" },
  skipped: { text: "已跳过", cls: "" },
};

export const STARTER_PROMPTS = [
  {
    title: "巡检项目进度",
    prompt: "盘点我当前各项目的目录、Git 分支与近期提交，汇总一份项目进度表。",
  },
  {
    title: "组建协作群聊",
    prompt: "帮我创建一个多 Agent 协作群聊，先和我确认项目、目标和参与成员。",
  },
  {
    title: "统筹代码任务",
    prompt: "先检查当前项目的目录与 Git 变更，再帮我拆解下一步开发计划。需要委派时先和我确认参与成员。",
  },
  {
    title: "下载并归档偏好",service:"downloads",
    prompt: "我想用 aria2 下载指定资源并记录我的保存目录偏好到长期记忆，请先出调度方案让我确认。",
  },
  {
    title: "设置定时巡检",
    prompt: "帮我建一个每 60 分钟运行一次的定时巡检计划，检查活跃会话和任务状态。",
  },
];

export function memberKeyOf(member) {
  return String(member?.id || member?.agent_type || "").trim();
}

export function renderMemberAvatarHtml(member, agentSvg, extraClass = "") {
  const avatar = String(member?.avatar || "").trim();
  if (avatar) {
    return `<img class="galaxia-avatar-img ${extraClass}" src="${escapeHtml(resolveStellaAvatar(avatar))}" alt="${escapeHtml(member?.display_name || "")}" />`;
  }
  return agentSvg ? agentSvg(member?.agent_type || "") : "";
}

function resizeAvatarFile(file, maxSize = 1024) {
  return new Promise((resolve) => {
    const reader = new FileReader();
    reader.onload = () => {
      const rawUrl = typeof reader.result === "string" ? reader.result : "";
      if (!rawUrl) return resolve("");
      const img = new Image();
      img.onload = () => {
        try {
          if (Math.max(img.width, img.height) <= maxSize) return resolve(rawUrl);
          const scale = Math.min(1, maxSize / Math.max(img.width || 1, img.height || 1));
          const w = Math.max(1, Math.round((img.width || maxSize) * scale));
          const h = Math.max(1, Math.round((img.height || maxSize) * scale));
          const canvas = document.createElement("canvas");
          canvas.width = w;
          canvas.height = h;
          const ctx = canvas.getContext("2d");
          ctx.imageSmoothingEnabled = true;
          ctx.imageSmoothingQuality = "high";
          ctx.drawImage(img, 0, 0, w, h);
          resolve(canvas.toDataURL("image/webp", 0.98));
        } catch {
          resolve(rawUrl);
        }
      };
      img.onerror = () => resolve(rawUrl);
      img.src = rawUrl;
    };
    reader.onerror = () => resolve("");
    reader.readAsDataURL(file);
  });
}

export function openAvatarPickerModal({ currentAvatar = "", agentType = "", agentSvg = null, onSelect } = {}) {
  const existing = document.getElementById("hub-galaxia-avatar-modal");
  if (existing) existing.remove();
  let selected = String(currentAvatar || "").trim();
  const backdrop = document.createElement("div");
  backdrop.id = "hub-galaxia-avatar-modal";
  backdrop.className = "hub-modal-backdrop";
  backdrop.style.zIndex = "1300";
  backdrop.innerHTML = `
    <div class="hub-modal" style="width:min(440px, 92vw);">
      <div class="hub-modal-head">
        <h4>选择成员头像</h4>
        <button class="icon-mini-btn" type="button" id="sav-close">✕</button>
      </div>
      <div class="chief-avatar-grid" id="sav-grid">
        <button type="button" class="chief-avatar-opt ${!selected ? "is-active" : ""}" data-avatar-path="" title="使用默认 Agent 图标">
          <span class="galaxia-avatar-default-opt">${agentSvg ? agentSvg(agentType) : "默认"}</span>
        </button>
        ${presetAvatars().map(
          (a) => `
          <button type="button" class="chief-avatar-opt ${selected === a.id ? "is-active" : ""}" data-avatar-path="${escapeHtml(a.id)}" title="${escapeHtml(a.label)}">
            <img src="${escapeHtml(a.src)}" alt="${escapeHtml(a.label)}" />
          </button>
        `
        ).join("")}
        <label class="chief-avatar-opt is-upload" title="从本地上传图片作为头像">
          <span>+ 本地</span>
          <input type="file" id="sav-upload" accept="image/*" style="display:none;" />
        </label>
      </div>
      <div class="hub-modal-foot">
        <button class="btn btn-sm" type="button" id="sav-cancel">取消</button>
        <button class="btn btn-sm btn-primary" type="button" id="sav-confirm">确定</button>
      </div>
    </div>
  `;
  document.body.appendChild(backdrop);
  const grid = backdrop.querySelector("#sav-grid");
  grid.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-avatar-path]");
    if (!btn) return;
    selected = btn.dataset.avatarPath || "";
    for (const el of grid.querySelectorAll(".chief-avatar-opt")) {
      el.classList.toggle("is-active", el === btn);
    }
  });
  backdrop.querySelector("#sav-upload").addEventListener("change", async (e) => {
    const file = e.target.files?.[0];
    if (!file) return;
    const dataUrl = await resizeAvatarFile(file);
    if (dataUrl) {
      selected = dataUrl;
      onSelect?.(selected);
      backdrop.remove();
    }
  });
  const close = () => backdrop.remove();
  backdrop.querySelector("#sav-close").addEventListener("click", close);
  backdrop.querySelector("#sav-cancel").addEventListener("click", close);
  backdrop.querySelector("#sav-confirm").addEventListener("click", () => {
    onSelect?.(selected);
    close();
  });
}

export function openMemberEditModal({ roomId, member, agentSvg = null, onSaved } = {}) {
  const existing = document.getElementById("hub-galaxia-member-edit-modal");
  if (existing) existing.remove();
  const memId = memberKeyOf(member);
  let selectedAvatar = String(member?.avatar || "").trim();
  const backdrop = document.createElement("div");
  backdrop.id = "hub-galaxia-member-edit-modal";
  backdrop.className = "hub-modal-backdrop";
  backdrop.innerHTML = `
    <div class="hub-modal" style="width:min(460px, 92vw);">
      <div class="hub-modal-head">
        <h4>编辑群成员档案</h4>
        <button class="icon-mini-btn" type="button" id="sme-close">✕</button>
      </div>
      <div class="inline-field">
        <label for="sme-name">成员名称</label>
        <input class="input" id="sme-name" type="text" value="${escapeHtml(member?.display_name || "")}" placeholder="例如：后端架构师 / 测试专家" />
      </div>
      <div class="inline-field">
        <label for="sme-role">成员职责</label>
        <textarea class="input" id="sme-role" rows="2" placeholder="描述该成员在群聊中负责的分工与专长...">${escapeHtml(member?.role || "")}</textarea>
      </div>
      <div class="inline-field">
        <label>成员头像</label>
        <div class="chief-avatar-grid" id="sme-avatar-grid">
          <button type="button" class="chief-avatar-opt ${!selectedAvatar ? "is-active" : ""}" data-avatar-path="" title="默认 Agent 图标">
            <span class="galaxia-avatar-default-opt">${agentSvg ? agentSvg(member?.agent_type) : "默认"}</span>
          </button>
          ${presetAvatars().map(
            (a) => `
            <button type="button" class="chief-avatar-opt ${selectedAvatar === a.id ? "is-active" : ""}" data-avatar-path="${escapeHtml(a.id)}" title="${escapeHtml(a.label)}">
              <img src="${escapeHtml(a.src)}" alt="${escapeHtml(a.label)}" />
            </button>
          `
          ).join("")}
          <label class="chief-avatar-opt is-upload" title="从本地上传图片">
            <span>+ 本地</span>
            <input type="file" id="sme-avatar-upload" accept="image/*" style="display:none;" />
          </label>
        </div>
      </div>
      <div class="hub-modal-foot">
        <button class="btn btn-sm" type="button" id="sme-cancel">取消</button>
        <button class="btn btn-sm btn-primary" type="button" id="sme-save">保存修改</button>
      </div>
    </div>
  `;
  document.body.appendChild(backdrop);
  const grid = backdrop.querySelector("#sme-avatar-grid");
  grid.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-avatar-path]");
    if (!btn) return;
    selectedAvatar = btn.dataset.avatarPath || "";
    for (const el of grid.querySelectorAll(".chief-avatar-opt")) {
      el.classList.toggle("is-active", el === btn);
    }
  });
  backdrop.querySelector("#sme-avatar-upload").addEventListener("change", async (e) => {
    const file = e.target.files?.[0];
    if (!file) return;
    const dataUrl = await resizeAvatarFile(file);
    if (dataUrl) {
      selectedAvatar = dataUrl;
      for (const el of grid.querySelectorAll(".chief-avatar-opt")) el.classList.remove("is-active");
    }
  });
  const close = () => backdrop.remove();
  backdrop.querySelector("#sme-close").addEventListener("click", close);
  backdrop.querySelector("#sme-cancel").addEventListener("click", close);
  backdrop.querySelector("#sme-save").addEventListener("click", async () => {
    const displayName = backdrop.querySelector("#sme-name").value.trim();
    const role = backdrop.querySelector("#sme-role").value.trim();
    const nextState = await api.galaxiaUpdateMember(roomId, memId, {
      displayName: displayName || member?.display_name || "",
      role: role === (member?.role || "").trim() ? null : role,
      avatar: selectedAvatar,
    });
    applyStellaStateSnapshot(nextState);
    onSaved?.(nextState);
    close();
  });
}

export { formatAge } from "astrism/scripts/store.js";

export function normalizeAgentKey(raw) {
  return agentGalaxiaType(raw, "antigravity");
}

export function buildLiveContextSnapshot() {
  // Stella is global; neither the most recent conversation nor a terminal
  // defines an active project. Only aggregate service state is needed here.
  const liveCount = (store.herdr.sessions || []).filter(s => s.is_live).length;
  return [
    `Herdr: ${store.herdr.online ? "在线" : "离线"}; 活跃终端: ${liveCount}`,
    gateway() ? "模型用量: "+gateway().summary() : "模型网关不可用",
    downloads() ? "下载服务: "+downloads().summary() : "下载服务未启用，请勿生成下载计划",
  ].join("\n");
}

export function getGatewayModelOptions() {
  const raw = gatewayModels();
  const opts = raw.map((m) => ({
    value: m.id,
    label: m.display_name || m.id,
    sub: m.owned_by || "",
  }));
  const cur = String(store.stella.brain_model || "").trim();
  const magpieMode = gateway()?.settings?.magpieEnabled;
  const nativeRoute = cur.startsWith("direct/") || cur.startsWith("provider/");
  const activeRoute = !cur || (magpieMode ? !nativeRoute : !/^magpie[:/]/.test(cur));
  if (cur && activeRoute && !opts.some((o) => o.value === cur)) {
    opts.unshift({ value: cur, label: cur, sub: "当前" });
  }
  opts.unshift({ value: "", label: "未选模型", sub: "请手动选择" });
  return opts;
}

export function getGatewayModelDisplay(modelId) {
  const id = String(modelId || "").trim();
  if (!id) return "未选模型";
  const found = gatewayModels().find((m) => m.id === id);
  return found?.display_name || id;
}

const REASONING_LABELS = {
  none: "无推理 (None)",
  minimal: "极简 (Minimal)",
  low: "低 (Low)",
  medium: "中 (Medium)",
  high: "高 (High)",
  xhigh: "极高 (XHigh)",
  max: "最大 (Max)",
};

export function formatReasoningLabel(level) {
  const k = String(level || "").trim().toLowerCase();
  return REASONING_LABELS[k] || String(level || "");
}

export function formatReasoningShort(level) {
  const k = String(level || "").trim().toLowerCase();
  const map = { none: "None", minimal: "Minimal", low: "Low", medium: "Medium", high: "High", xhigh: "XHigh", max: "Max" };
  return map[k] || String(level || "");
}

export function getGatewayReasoningOptions(modelId) {
  const opts = [{ value: "", label: "默认推理", sub: "跟随模型" }];
  if (!String(modelId || "").trim()) return opts;
  const found = gatewayModels().find((m) => m.id === modelId);
  const declared = Array.isArray(found?.reasoning_levels) && found.reasoning_levels.length > 0;
  const levels = declared
    ? found.reasoning_levels
    : found?.reasoning === false
    ? []
    : ["none", "low", "medium", "high", "xhigh"];
  for (const lvl of levels) {
    const val = String(lvl || "").trim();
    if (!val || opts.some((o) => o.value === val)) continue;
    opts.push({
      value: val,
      label: formatReasoningLabel(val),
      sub: declared ? gateway()?.name || "模型网关" : "通用",
    });
  }
  const cur = String(store.stella.brain_reasoning_effort || "").trim();
  if (cur && !declared && !opts.some((o) => o.value === cur)) {
    opts.push({ value: cur, label: formatReasoningLabel(cur), sub: "当前" });
  }
  return opts;
}

export function getGalaxiaMemberReasoningOptions(agentType, getAgentReasoningOptions) {
  const opts = [{ value: "", label: "默认推理", sub: "跟随 Agent" }];
  const seen = new Set([""]);
  const agentLevels =
    typeof getAgentReasoningOptions === "function"
      ? getAgentReasoningOptions(agentType) || []
      : [];
  for (const item of agentLevels) {
    const val = typeof item === "string" ? item : item?.value;
    if (!val || seen.has(val)) continue;
    seen.add(val);
    opts.push({
      value: String(val),
      label: typeof item === "object" && item?.label ? String(item.label) : formatReasoningLabel(val),
      sub: typeof item === "object" && item?.sub ? String(item.sub) : "Agent",
    });
  }
  return opts;
}

/// Only the agent's own CLI catalog is offered here — never the shared gateway
/// gateway list (each agent accepts only the ids it printed itself).
export function getGalaxiaMemberModelOptions(agentType, getAgentModelOptions) {
  const out = [{ value: "", label: "默认模型", sub: "跟随 Agent" }];
  const seen = new Set([""]);
  const agentOpts = typeof getAgentModelOptions === "function" ? getAgentModelOptions(agentType) || [] : [];
  for (const o of agentOpts) {
    if (!o?.value || seen.has(o.value)) continue;
    seen.add(o.value);
    out.push({
      value: String(o.value),
      label: String(o.label || o.value),
      sub: String(o.sub || "Agent"),
    });
  }
  return out;
}

export function getAgentSelectOptions(agentSvgFn, agentDisplayNameFn) {
  return enabledKnownAgents().map((a) => {
    const isLive = store.herdr.sessions.some(
      (s) => s.is_live && normalizeAgentKey(s.agent) === a.id
    );
    return {
      value: a.id,
      label: agentDisplayNameFn ? agentDisplayNameFn(a.id) : a.label,
      sub: isLive ? "在线" : "",
      iconHtml: agentSvgFn ? agentSvgFn(a.id) : "",
    };
  });
}

export function applyStellaStateSnapshot(next, { mergeRooms, notify = true } = {}) {
  if (!next) return;
  store.stella.chief_name = next.chief_name || "Stella";
  store.stella.chief_avatar = next.chief_avatar || DEFAULT_CHIEF_AVATAR;
  store.stella.brain_model = typeof next.brain_model === "string" ? next.brain_model : (store.stella.brain_model || "");
  store.stella.brain_reasoning_effort = next.brain_reasoning_effort || null;
  store.stella.brain_mode = next.brain_mode === "chat" ? "chat" : "work";
  store.stella.brain_agent = next.brain_agent || "antigravity";
  store.stella.brain_terminal_id = next.brain_terminal_id || null;
  store.stella.messages = Array.isArray(next.messages) ? next.messages : [];
  store.stella.missions = Array.isArray(next.missions) ? next.missions : [];
  store.stella.memories = Array.isArray(next.memories) ? next.memories : [];
  store.stella.schedules = Array.isArray(next.schedules) ? next.schedules : [];
  const rooms = Array.isArray(next.swarm_rooms) ? next.swarm_rooms : [];
  if (mergeRooms) mergeRooms(rooms);
  else store.stella.swarm_rooms = rooms;
  // Document snapshots are published only through docsSnapshotGate.
  // Never trust an unversioned state payload; refresh from the authoritative read.
  if (next.docs) void refreshStellaDocs();
  for (const r of store.stella.swarm_rooms) {
    const map = store.stella.galaxiaStreaming?.[r.id];
    if (!map) continue;
    const members = r.members || [];
    for (const key of Object.keys(map)) {
      // Chief (Stella) is not in room.members; its stream is cleared by done:true.
      if (key === "chief") continue;
      // New emitters send effective_id, older ones only send agent_type.
      // Prefer an exact ID when multiple members use the same provider.
      const member = members.find(m => memberKeyOf(m) === key);
      const stillWorking = member ? member.status === "working"
        : members.some(m => m.agent_type === key && m.status === "working");
      if (!stillWorking) delete map[key];
    }
  }
  if (notify) notifyStore("stella");
}

export async function deleteGalaxiaRoom(roomId, { title = "", isHive = false, showConfirmDialog, paneEl = null, onDeleted = null } = {}) {
  if (!roomId) return false;
  if (typeof showConfirmDialog === "function") {
    const ok = await showConfirmDialog({
      title: isHive ? "删除 Galaxia 协作记录" : "删除群聊",
      message: isHive
        ? "删除此 Galaxia 协作的任务与看板记录？不会撤销项目改动。"
        : `确定删除群聊「${title || roomId}」吗？相关消息板记录将被移除，活跃响应将被终止。`,
      confirmLabel: isHive ? "删除" : "删除群聊",
      cancelLabel: "取消",
      danger: true,
    });
    if (!ok) return false;
  }
  const nextState = await api.galaxiaDeleteRoom(roomId);
  if (paneEl) {
    paneEl.__swarmStarmapCtrl?.destroy?.();
    paneEl.__swarmStarmapCtrl = null;
    paneEl.__orchPaintSwarmFeed = null;
  }
  if (store.stella.galaxiaStreaming?.[roomId]) {
    delete store.stella.galaxiaStreaming[roomId];
  }
  applyStellaStateSnapshot(nextState);
  onDeleted?.(nextState);
  return true;
}

export const sharedUiState = {
  chiefDrawerTab: "cloud",
  galaxiaDrawerTab: "overview",
  galaxiaViewMode: "board",
  galaxiaTopoSelectedAgent: "",
  drawerCollapsed: false,
  galaxiaDrawerCollapsed: false,
  cloudTag: "",
  cloudMemId: "",
  activeDoc: "SOUL.md",
  docTip: "",
  activityFilter: "all",
  activityQuery: "",
  activitySearchOpen: false,
  activityExpanded: new Set(),
  schedComposerOpen: false,
  schedEditingId: null,
  schedKindValue: "agent",
  schedTargetValue: "antigravity",
  dispatchingMsgId: null,
  stellaStarmapOpen: false,
};
