import { getService, listServices } from "../plugins/services.js";
import { BUILTIN_AGENT_DEFS, BUILTIN_AGENT_KEYS, agentSwarmType } from "../../plugins/agents/shared.js";
const gateway=()=>getService("modelGateway");
const downloads=()=>getService("downloads");
const dreaming=()=>getService("mirage");
const gatewayModels=()=>gateway()?.models || [];
import { agentServiceKey, isSendKey } from "../chat-display.js";
import { mountHiveTopology, swarmCalls, swarmResult } from "./hive.js";
import { ensureGalaxiaStarmapOverlay, mountGalaxiaStarmap } from "./galaxia-starmap.js";
import { api } from "../api.js";
import { renderMemoryCloudSvg } from "../memory-cloud.js";
import { mountPopoverSelect } from "../popover-select.js";
import { DEFAULT_CHIEF_AVATAR, escapeHtml, formatTime, notifyStore, store, subscribeStore } from "../store.js";
import { buildSwarmOverviewData } from "../swarm-overview.js";

const BUILTIN_AGENT_PLUGIN_SET = new Set(BUILTIN_AGENT_KEYS);

const FALLBACK_AGENT_LABELS = Object.fromEntries(
  BUILTIN_AGENT_DEFS.map((d) => [d.swarmAgentType || d.key, d.name || d.shortName || d.key]),
);

/**
 * Dynamically read Swarm-eligible agents from active Agent plugins (`agent:*` services)
 * merged with Herdr's enabled agent catalog (for custom non-builtin agents).
 */
function getPluginSwarmAgents() {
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
    for (const [id, label] of Object.entries(FALLBACK_AGENT_LABELS)) {
      byId.set(id, { id, label, available: true, pluginId: "" });
    }
  }

  return Array.from(byId.values());
}

function enabledKnownAgents() {
  return getPluginSwarmAgents();
}

const PRESET_AVATARS = [
  { id: DEFAULT_CHIEF_AVATAR, label: "Stella" },
  { id: "assets/gijinka/agy.png", label: "Gemini 娘" },
  { id: "assets/gijinka/codex.png", label: "GPT 白龙娘" },
  { id: "assets/gijinka/zcode.png", label: "GLM 娘" },
  { id: "assets/gijinka/qwen.png", label: "Qwen 娘" },
  { id: "assets/gijinka/deepseek.png", label: "DeepSeek 娘" },
  { id: "assets/gijinka/kimi.png", label: "Kimi 娘" },
  { id: "assets/gijinka/minimax.png", label: "MiniMax 娘" },
  { id: "assets/agents/antigravity.webp", label: "Antigravity 徽章" },
  { id: "assets/agents/codex.png", label: "Codex 徽章" },
  { id: "assets/agents/pi.webp", label: "Pi 徽章" },
  { id: "assets/agents/omp.png", label: "OMP 徽章" },
];

const KIND_LABELS = {
  agent: "Agent 执行",
  swarm: "创建群聊",
  aria2: "aria2 下载",
  schedule: "定时巡检",
  memory: "长期记忆",
};

const STEP_STATUS_MAP = {
  pending: { text: "待确认", cls: "" },
  dispatched: { text: "已派发", cls: "is-live" },
  done: { text: "已完成", cls: "is-done" },
  failed: { text: "失败", cls: "is-err" },
  skipped: { text: "已跳过", cls: "" },
};

const STARTER_PROMPTS = [
  {
    title: "巡检项目进度",
    prompt: "盘点我当前各项目的目录、Git 分支与近期提交，汇总一份项目进度表。",
  },
  {
    title: "组建协作群聊",
    prompt: "帮我创建一个多 Agent 协作群聊，按架构设计、编码实现、测试评审分配复数个成员并设定各自职责与头像。",
  },
  {
    title: "统筹代码任务",
    prompt: "先检查当前项目的目录与 Git 变更，再帮我拆解下一步开发计划：核心逻辑派给 Codex，前端或校验交给 Antigravity。",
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

function memberKeyOf(member) {
  return String(member?.id || member?.agent_type || "").trim();
}

function renderMemberAvatarHtml(member, agentSvg, extraClass = "") {
  const avatar = String(member?.avatar || "").trim();
  if (avatar) {
    return `<img class="swarm-avatar-img ${extraClass}" src="${escapeHtml(avatar)}" alt="${escapeHtml(member?.display_name || "")}" />`;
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

function openAvatarPickerModal({ currentAvatar = "", agentType = "", agentSvg = null, onSelect } = {}) {
  const existing = document.getElementById("hub-swarm-avatar-modal");
  if (existing) existing.remove();
  let selected = String(currentAvatar || "").trim();
  const backdrop = document.createElement("div");
  backdrop.id = "hub-swarm-avatar-modal";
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
          <span class="swarm-avatar-default-opt">${agentSvg ? agentSvg(agentType) : "默认"}</span>
        </button>
        ${PRESET_AVATARS.map(
          (a) => `
          <button type="button" class="chief-avatar-opt ${selected === a.id ? "is-active" : ""}" data-avatar-path="${escapeHtml(a.id)}" title="${escapeHtml(a.label)}">
            <img src="${escapeHtml(a.id)}" alt="${escapeHtml(a.label)}" />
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

function openMemberEditModal({ roomId, member, agentSvg = null, onSaved } = {}) {
  const existing = document.getElementById("hub-swarm-member-edit-modal");
  if (existing) existing.remove();
  const memId = memberKeyOf(member);
  let selectedAvatar = String(member?.avatar || "").trim();
  const backdrop = document.createElement("div");
  backdrop.id = "hub-swarm-member-edit-modal";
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
            <span class="swarm-avatar-default-opt">${agentSvg ? agentSvg(member?.agent_type) : "默认"}</span>
          </button>
          ${PRESET_AVATARS.map(
            (a) => `
            <button type="button" class="chief-avatar-opt ${selectedAvatar === a.id ? "is-active" : ""}" data-avatar-path="${escapeHtml(a.id)}" title="${escapeHtml(a.label)}">
              <img src="${escapeHtml(a.id)}" alt="${escapeHtml(a.label)}" />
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
    const nextState = await api.swarmUpdateMember(roomId, memId, {
      displayName: displayName || member?.display_name || "",
      role: role || member?.role || "群聊协作",
      avatar: selectedAvatar,
    });
    applyNexusStateSnapshot(nextState);
    onSaved?.(nextState);
    close();
  });
}

function formatAge(ms) {
  if (!ms) return "--";
  const diff = Math.max(0, Math.floor((Date.now() - Number(ms)) / 60000));
  if (diff < 1) return "刚刚";
  if (diff < 60) return `${diff}m`;
  const h = Math.floor(diff / 60);
  if (h < 24) return `${h}h`;
  return `${Math.floor(h / 24)}d`;
}

export function normalizeAgentKey(raw) {
  return agentSwarmType(raw, "antigravity");
}

export function buildLiveContextSnapshot() {
  const liveTerms = store.herdr.sessions
    .filter((s) => s.is_live)
    .map((s) => `${s.agent} (term=${s.id}, status=${s.status}, model=${s.model || "default"}${s.project ? `, project=${s.project}` : ""})`);

  const projects = new Set();
  for (const s of store.herdr.sessions || []) {
    if (s?.project) projects.add(String(s.project).trim());
  }
  for (const s of store.herdr.agentSessions || []) {
    if (s?.cwd) projects.add(String(s.cwd).trim());
  }
  const projectList = [...projects].filter(Boolean).slice(0, 12);

  return [
    `Herdr: ${store.herdr.online ? "在线" : "离线"}; 活跃终端: ${liveTerms.length ? liveTerms.join("; ") : "暂无(按需自动启动)"}`,
    `已知项目提示: ${projectList.length ? projectList.join(" | ") : "可调用 list_projects 工具发现本机项目"}`,
    gateway() ? "模型额度: "+gateway().summary() : "模型网关插件未启用",
    downloads() ? "下载服务: "+downloads().summary() : "下载服务未启用，请勿生成下载计划",
  ].join("\n");
}

function getGatewayModelOptions() {
  const raw = gatewayModels();
  const opts = raw.map((m) => ({
    value: m.id,
    label: m.display_name || m.id,
    sub: m.owned_by || "",
  }));
  const cur = String(store.nexus.brain_model || "").trim();
  if (cur && !opts.some((o) => o.value === cur)) {
    opts.unshift({ value: cur, label: cur, sub: "当前" });
  }
  if (!opts.length) {
    opts.push({
      value: "agy-cli/gemini-4-hydrogen",
      label: "Gemini 4 Hydrogen",
      sub: "默认",
    });
  }
  return opts;
}

function getGatewayModelDisplay(modelId) {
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

function formatReasoningLabel(level) {
  const k = String(level || "").trim().toLowerCase();
  return REASONING_LABELS[k] || String(level || "");
}

function formatReasoningShort(level) {
  const k = String(level || "").trim().toLowerCase();
  const map = { none: "None", minimal: "Minimal", low: "Low", medium: "Medium", high: "High", xhigh: "XHigh", max: "Max" };
  return map[k] || String(level || "");
}

function getGatewayReasoningOptions(modelId) {
  const opts = [{ value: "", label: "默认推理", sub: "跟随模型" }];
  const found = gatewayModels().find((m) => m.id === modelId);
  const levels =
    Array.isArray(found?.reasoning_levels) && found.reasoning_levels.length
      ? found.reasoning_levels
      : found?.reasoning === false
      ? []
      : ["low", "medium", "high", "xhigh"];
  for (const lvl of levels) {
    const val = String(lvl || "").trim();
    if (!val || opts.some((o) => o.value === val)) continue;
    opts.push({
      value: val,
      label: formatReasoningLabel(val),
      sub: found?.reasoning_levels?.length ? gateway()?.name || "模型网关" : "通用",
    });
  }
  const cur = String(store.nexus.brain_reasoning_effort || "").trim();
  if (cur && !opts.some((o) => o.value === cur)) {
    opts.push({ value: cur, label: formatReasoningLabel(cur), sub: "当前" });
  }
  return opts;
}

function getSwarmMemberReasoningOptions(agentType, getAgentReasoningOptions) {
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

/// Only the agent's own CLI catalog is offered here — never the shared Magpie
/// gateway list (each agent accepts only the ids it printed itself).
function getSwarmMemberModelOptions(agentType, getAgentModelOptions) {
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

function getAgentSelectOptions(agentSvgFn, agentDisplayNameFn) {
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

function applyNexusStateSnapshot(next) {
  if (!next) return;
  store.nexus.chief_name = next.chief_name || "Stella";
  store.nexus.chief_avatar = next.chief_avatar || DEFAULT_CHIEF_AVATAR;
  store.nexus.brain_model = next.brain_model || store.nexus.brain_model || "agy-cli/gemini-4-hydrogen";
  store.nexus.brain_reasoning_effort = next.brain_reasoning_effort || null;
  store.nexus.brain_agent = next.brain_agent || "antigravity";
  store.nexus.brain_terminal_id = next.brain_terminal_id || null;
  store.nexus.messages = Array.isArray(next.messages) ? next.messages : [];
  store.nexus.missions = Array.isArray(next.missions) ? next.missions : [];
  store.nexus.memories = Array.isArray(next.memories) ? next.memories : [];
  store.nexus.schedules = Array.isArray(next.schedules) ? next.schedules : [];
  store.nexus.swarm_rooms = Array.isArray(next.swarm_rooms) ? next.swarm_rooms : [];
  for (const r of store.nexus.swarm_rooms) {
    const map = store.nexus.swarmStreaming?.[r.id];
    if (!map) continue;
    for (const key of Object.keys(map)) {
      const stillWorking = (r.members || []).some(
        (m) => m.agent_type === key && m.status === "working"
      );
      if (!stillWorking) delete map[key];
    }
  }
  notifyStore("nexus");
}

const DREAMING_CATEGORY_LABELS = {
  profile: "画像",
  preference: "偏好",
  constraint: "约束",
  project: "项目",
  timeline: "时间线",
  fact: "事实",
};

function getDreamingTakeoverContext() {
  const svc = dreaming();
  const takingOver = Boolean(svc && svc.isTakingOverNexus?.());
  if (!takingOver) {
    return {
      takingOver: false,
      svc: null,
      snap: null,
      memories: store.nexus.memories || [],
    };
  }
  const snap = svc.getSnapshot?.() || null;
  const items = Array.isArray(snap?.items) ? snap.items : [];
  const memories = items
    .filter((it) => it.temporal_state !== "expired")
    .map((it) => ({
      id: it.id,
      tag: DREAMING_CATEGORY_LABELS[it.category] || it.category || "事实",
      content: it.content,
      pinned: Boolean(it.pinned),
      created_at_ms: it.updated_at_ms || it.created_at_ms || 0,
      scope: it.scope || "global",
      fromDreaming: true,
    }));
  return { takingOver: true, svc, snap, memories };
}

function openMemoryCloudModal() {
  const existing = document.getElementById("hub-cloud-modal");
  if (existing) existing.remove();
  const backdrop = document.createElement("div");
  backdrop.id = "hub-cloud-modal";
  backdrop.className = "hub-modal-backdrop";
  backdrop.innerHTML = `
    <div class="hub-modal" style="width:min(760px, 92vw);max-width:92vw;">
      <div class="hub-modal-head">
        <h4>长期记忆关联云图</h4>
        <button class="icon-mini-btn" type="button" id="cloud-modal-close">✕</button>
      </div>
      <div class="mem-cloud-modal-stage" id="cloud-modal-stage"></div>
      <div class="account-note" id="cloud-modal-preview">点击任意标签节点或记忆圆点查看详情</div>
    </div>
  `;
  document.body.appendChild(backdrop);

  const stage = backdrop.querySelector("#cloud-modal-stage");
  const preview = backdrop.querySelector("#cloud-modal-preview");
  let selTag = "";
  let selId = "";

  function paint() {
    const { memories } = getDreamingTakeoverContext();
    stage.innerHTML = renderMemoryCloudSvg(memories, {
      selectedTag: selTag,
      selectedId: selId,
      width: 680,
      height: 360,
    });
  }
  paint();

  stage.addEventListener("click", (e) => {
    const tagNode = e.target.closest("[data-cloud-tag]");
    if (tagNode) {
      selTag = selTag === tagNode.dataset.cloudTag ? "" : tagNode.dataset.cloudTag;
      selId = "";
      preview.textContent = selTag ? `已聚焦标签：${selTag}` : "显示全部记忆节点";
      paint();
      return;
    }
    const memNode = e.target.closest("[data-cloud-mem]");
    if (memNode) {
      const { memories } = getDreamingTakeoverContext();
      const m = memories.find((x) => x.id === memNode.dataset.cloudMem);
      selId = m?.id || "";
      if (m) {
        preview.textContent = `[${m.tag}] ${m.pinned ? "(置顶) " : ""}${m.content}`;
      }
      paint();
    }
  });

  backdrop.querySelector("#cloud-modal-close").addEventListener("click", () => backdrop.remove());
}

function renderDrawerBodyHtml(tab, uiState) {
  if (tab === "missions") {
    if (!store.nexus.missions.length) {
      return `<div class="empty-state" style="margin:6px 0;">暂无已派发任务。确认调度草案后将在此追踪各步骤状态。</div>`;
    }
    return store.nexus.missions
      .map(
        (mis) => `
        <div class="nexus-drawer-card">
          <div class="nexus-drawer-card-head">
            <strong>${escapeHtml(mis.goal || "调度任务")}</strong>
            <span class="account-note">${escapeHtml(formatAge(mis.created_at_ms))}</span>
          </div>
          <div class="nexus-mission-steps">
            ${(mis.steps || [])
              .map((st) => {
                const badge = STEP_STATUS_MAP[st.status] || STEP_STATUS_MAP.pending;
                return `
                  <div class="nexus-mission-step-row">
                    <span class="nexus-mission-step-name" title="${escapeHtml(st.title)}">${escapeHtml(st.title)}</span>
                    <div style="display:flex;align-items:center;gap:4px;flex-shrink:0;">
                      <span class="nexus-pill-state ${badge.cls}">${escapeHtml(badge.text)}</span>
                      ${
                        st.kind === "agent" && st.ref_id
                          ? `<button class="icon-mini-btn" type="button" data-orch-jump-session="${escapeHtml(st.ref_id)}" title="打开会话">↗</button>`
                          : ""
                      }
                    </div>
                  </div>
                `;
              })
              .join("")}
          </div>
        </div>
      `
      )
      .join("");
  }

  if (tab === "cloud") {
    const { takingOver, snap, memories } = getDreamingTakeoverContext();
    const dreamApplied =
      snap?.stats?.applied_agent_count ?? (snap?.agents_catalog || []).filter((a) => a.enabled).length;
    const dreamTotal = snap?.stats?.total_agent_count ?? (snap?.agents_catalog || []).length;
    const filtered = uiState.cloudTag
      ? memories.filter((m) => (m.tag || "未分类") === uiState.cloudTag)
      : memories;
    const selectedMem = uiState.cloudMemId
      ? memories.find((m) => m.id === uiState.cloudMemId)
      : null;

    return `
      ${
        takingOver
          ? `<div class="mrg-orch-notice" data-orch-dreaming-banner>
              <span class="mrg-orch-notice-text">已由 <strong>Mirage</strong> 接管 · ${dreamApplied}/${dreamTotal} 目标</span>
              <span class="mrg-orch-notice-actions">
                <button class="btn btn-sm" type="button" data-orch-dream-now>整理</button>
                <button class="btn btn-sm" type="button" data-orch-dream-open>工作台 ↗</button>
              </span>
            </div>`
          : ""
      }
      <div class="mem-cloud-wrap">
        <div class="mem-cloud-head">
          <span>知识关联云图</span>
          <div style="display:flex;gap:5px;align-items:center;">
            ${
              uiState.cloudTag
                ? `<button class="btn btn-sm" type="button" data-orch-cloud-clear-tag>全部</button>`
                : ""
            }
            <button class="btn btn-sm" type="button" data-orch-cloud-expand>放大云图</button>
          </div>
        </div>
        <div class="mem-cloud-canvas" data-orch-cloud-stage>
          ${renderMemoryCloudSvg(memories, {
            selectedTag: uiState.cloudTag,
            selectedId: uiState.cloudMemId,
            width: 300,
            height: 196,
          })}
        </div>
        ${
          selectedMem
            ? `<div class="mem-cloud-selected"><strong>[${escapeHtml(selectedMem.tag)}]</strong> ${escapeHtml(selectedMem.content)}</div>`
            : ""
        }
      </div>

      <form class="nexus-mini-form" data-orch-form="memory">
        <div style="display:flex;gap:6px;">
          <input class="input" name="tag" placeholder="${takingOver ? "分类：偏好 / 约束 / 项目 / 事实" : "标签，如：架构 / 偏好"}" required />
          <label class="toggle-check" style="flex-shrink:0;">
            <input type="checkbox" name="pinned" checked />
            <span>置顶</span>
          </label>
        </div>
        <textarea class="input" name="content" rows="2" placeholder="${takingOver ? "直接写入 Mirage 跨 Agent 记忆..." : "写入长期记忆..."}" required></textarea>
        <button class="btn btn-sm btn-primary" type="submit">写入记忆节点</button>
      </form>

      <div class="nexus-drawer-list">
        ${
          filtered.length
            ? filtered
                .map(
                  (m) => `
                <div class="nexus-drawer-card ${m.pinned ? "is-pinned" : ""}">
                  <div class="nexus-drawer-card-head">
                    <div style="display:flex;align-items:center;gap:4px;">
                      <span class="tag">${escapeHtml(m.tag || "记忆")}</span>
                      ${
                        m.fromDreaming
                          ? `<span class="tag">${m.scope === "global" ? "统一" : escapeHtml(m.scope)}</span>`
                          : ""
                      }
                    </div>
                    <span class="account-note">${escapeHtml(formatAge(m.created_at_ms))}</span>
                  </div>
                  <div class="nexus-mem-text">${escapeHtml(m.content)}</div>
                  <div style="display:flex;gap:6px;margin-top:6px;">
                    <button class="btn btn-sm ${m.pinned ? "btn-primary" : ""}" type="button" data-orch-mem-pin="${escapeHtml(m.id)}">${
                    m.pinned ? "已置顶" : "置顶"
                  }</button>
                    <button class="btn btn-sm btn-danger" type="button" data-orch-mem-del="${escapeHtml(m.id)}">删除</button>
                  </div>
                </div>
              `
                )
                .join("")
            : `<div class="empty-state">暂无匹配记忆</div>`
        }
      </div>
    `;
  }

  if (tab === "docs") {
    const docs = store.nexus.docs || {};
    const docKeyMap = {
      "SOUL.md": "soul_md",
      "AGENTS.md": "agents_md",
      "USER.md": "user_md",
      "MEMORY.md": "memory_md",
    };
    const activeDoc = uiState.activeDoc || "SOUL.md";
    const docContent = docs[docKeyMap[activeDoc]] ?? "";
    return `
      <div class="doc-editor-wrap">
        <div class="doc-editor-tabs">
          ${Object.keys(docKeyMap)
            .map(
              (name) =>
                `<button class="tab-btn ${activeDoc === name ? "is-active" : ""}" type="button" data-orch-doc-tab="${name}">${name}</button>`
            )
            .join("")}
        </div>
        <div class="account-note" style="font-family:var(--font-mono);word-break:break-all;">${escapeHtml(
          docs.docs_dir || "本地 Markdown 身份与规则档案"
        )}</div>
        <textarea class="input input-mono doc-textarea" id="orch-doc-textarea" rows="13">${escapeHtml(docContent)}</textarea>
        <div style="display:flex;align-items:center;justify-content:space-between;gap:8px;">
          <span class="account-note" id="orch-doc-tip">${escapeHtml(uiState.docTip || "自动注入总控与群聊提示词")}</span>
          <button class="btn btn-sm btn-primary" type="button" data-orch-doc-save="${activeDoc}">保存 ${activeDoc}</button>
        </div>
      </div>
    `;
  }

  if (tab === "schedules") {
    return `
      <form class="nexus-mini-form" data-orch-form="schedule">
        <input class="input" name="name" placeholder="任务名称，如：每日额度巡检" required />
        <div style="display:grid;grid-template-columns:1fr 1fr;gap:6px;align-items:center;">
          <div id="orch-sched-kind-host"></div>
          <input class="input input-mono" name="interval" type="number" min="1" value="60" placeholder="间隔(分钟)" />
        </div>
        <input class="input input-mono" name="target" value="antigravity" placeholder="目标 Agent 或下载 URL" required />
        <textarea class="input" name="payload" rows="2" placeholder="定时执行的指令或下载备注..." required></textarea>
        <button class="btn btn-sm btn-primary" type="submit">添加定时任务</button>
      </form>
      <div class="nexus-drawer-list">
        ${
          store.nexus.schedules.length
            ? store.nexus.schedules
                .map(
                  (s) => `
                <div class="nexus-drawer-card">
                  <div class="nexus-drawer-card-head">
                    <strong>${escapeHtml(s.name)}</strong>
                    <span class="tag">${s.interval_minutes}m</span>
                  </div>
                  <div class="account-note">${escapeHtml(s.target)} · ${escapeHtml(s.last_status || (s.enabled ? "运行中" : "已停用"))}</div>
                  <div class="nexus-step-readonly" style="margin-top:4px;">${escapeHtml(s.payload)}</div>
                  <div style="display:flex;gap:6px;margin-top:8px;">
                    <button class="btn btn-sm ${s.enabled ? "btn-primary" : ""}" type="button" data-orch-sched-toggle="${escapeHtml(s.id)}" data-on="${
                    s.enabled ? "1" : "0"
                  }">${s.enabled ? "已开启" : "已暂停"}</button>
                    <button class="btn btn-sm" type="button" data-orch-sched-run="${escapeHtml(s.id)}" ${s.kind==="aria2" && !downloads() ? "disabled" : ""}>${s.kind==="aria2" && !downloads() ? "下载插件已停用" : "立即跑"}</button>
                    <button class="btn btn-sm btn-danger" type="button" data-orch-sched-del="${escapeHtml(s.id)}">删除</button>
                  </div>
                </div>
              `
                )
                .join("")
            : `<div class="empty-state">暂无定时任务</div>`
        }
      </div>
    `;
  }

  return "";
}

function wireDrawerInteractions(drawerBodyEl, uiState, rerenderDrawer, { openHerdrSession }) {
  const schedKindHost = drawerBodyEl.querySelector("#orch-sched-kind-host");
  if (schedKindHost) {
    uiState.schedKindValue = downloads() && uiState.schedKindValue || "agent";
    mountPopoverSelect(schedKindHost, {
      value: uiState.schedKindValue,
      dropDirection: "down",
      compact: true,
      options: [
        { value: "agent", label: "派给 Agent" },
        ...(downloads() ? [{value:"aria2",label:downloads().name+" 下载"}] : []),
      ],
      onChange: (val) => {
        uiState.schedKindValue = val;
      },
    });
  }

  drawerBodyEl.onclick = async (e) => {
    if (e.target.closest("[data-orch-dream-now]")) {
      await dreaming()?.dreamNow?.({ force: true, prefer_llm: true });
      store.nexus.docs = await api.nexusReadDocs().catch(() => store.nexus.docs);
      rerenderDrawer();
      return;
    }
    if (e.target.closest("[data-orch-dream-agents]")) {
      dreaming()?.openAgents?.();
      return;
    }
    if (e.target.closest("[data-orch-dream-open]")) {
      dreaming()?.open?.();
      return;
    }
    const cloudExpand = e.target.closest("[data-orch-cloud-expand]");
    if (cloudExpand) {
      openMemoryCloudModal();
      return;
    }
    const cloudClear = e.target.closest("[data-orch-cloud-clear-tag]");
    if (cloudClear) {
      uiState.cloudTag = "";
      uiState.cloudMemId = "";
      rerenderDrawer();
      return;
    }
    const cloudTagEl = e.target.closest("[data-cloud-tag]");
    if (cloudTagEl) {
      uiState.cloudTag = uiState.cloudTag === cloudTagEl.dataset.cloudTag ? "" : cloudTagEl.dataset.cloudTag;
      uiState.cloudMemId = "";
      rerenderDrawer();
      return;
    }
    const cloudMemEl = e.target.closest("[data-cloud-mem]");
    if (cloudMemEl) {
      uiState.cloudMemId = uiState.cloudMemId === cloudMemEl.dataset.cloudMem ? "" : cloudMemEl.dataset.cloudMem;
      rerenderDrawer();
      return;
    }

    const docTab = e.target.closest("[data-orch-doc-tab]");
    if (docTab) {
      uiState.activeDoc = docTab.dataset.orchDocTab;
      uiState.docTip = "";
      rerenderDrawer();
      return;
    }

    const docSave = e.target.closest("[data-orch-doc-save]");
    if (docSave) {
      const docName = docSave.dataset.orchDocSave;
      const content = drawerBodyEl.querySelector("#orch-doc-textarea")?.value ?? "";
      docSave.disabled = true;
      try {
        store.nexus.docs = await api.nexusWriteDoc(docName, content);
        uiState.docTip = `已保存 ${docName}`;
      } catch (err) {
        uiState.docTip = `保存失败: ${String(err?.message || err)}`;
      } finally {
        docSave.disabled = false;
        rerenderDrawer();
      }
      return;
    }

    const jumpSess = e.target.closest("[data-orch-jump-session]");
    if (jumpSess) {
      openHerdrSession?.(jumpSess.dataset.orchJumpSession);
      return;
    }

    const memPin = e.target.closest("[data-orch-mem-pin]");
    if (memPin) {
      const { takingOver, svc } = getDreamingTakeoverContext();
      if (takingOver && svc?.togglePin) {
        await svc.togglePin(memPin.dataset.orchMemPin);
      } else {
        const next = await api.nexusToggleMemoryPin(memPin.dataset.orchMemPin);
        applyNexusStateSnapshot(next);
      }
      store.nexus.docs = await api.nexusReadDocs().catch(() => store.nexus.docs);
      rerenderDrawer();
      return;
    }

    const memDel = e.target.closest("[data-orch-mem-del]");
    if (memDel) {
      const { takingOver, svc } = getDreamingTakeoverContext();
      if (takingOver && svc?.deleteItem) {
        await svc.deleteItem(memDel.dataset.orchMemDel);
      } else {
        const next = await api.nexusDeleteMemory(memDel.dataset.orchMemDel);
        applyNexusStateSnapshot(next);
      }
      store.nexus.docs = await api.nexusReadDocs().catch(() => store.nexus.docs);
      rerenderDrawer();
      return;
    }

    const schedToggle = e.target.closest("[data-orch-sched-toggle]");
    if (schedToggle) {
      applyNexusStateSnapshot(
        await api.nexusToggleSchedule(schedToggle.dataset.orchSchedToggle, schedToggle.dataset.on !== "1")
      );
      rerenderDrawer();
      return;
    }

    const schedRun = e.target.closest("[data-orch-sched-run]");
    if (schedRun) {
      applyNexusStateSnapshot(await api.nexusRunScheduleNow(schedRun.dataset.orchSchedRun));
      rerenderDrawer();
      return;
    }

    const schedDel = e.target.closest("[data-orch-sched-del]");
    if (schedDel) {
      applyNexusStateSnapshot(await api.nexusDeleteSchedule(schedDel.dataset.orchSchedDel));
      rerenderDrawer();
    }
  };

  drawerBodyEl.onsubmit = async (e) => {
    e.preventDefault();
    const formType = e.target.dataset.orchForm;
    if (formType === "memory") {
      const fd = new FormData(e.target);
      const tag = String(fd.get("tag") || "").trim() || "笔记";
      const content = String(fd.get("content") || "").trim();
      const pinned = Boolean(fd.get("pinned"));
      if (!content) return;
      const { takingOver, svc } = getDreamingTakeoverContext();
      if (takingOver && svc?.upsertItem) {
        await svc.upsertItem({
          category: tag,
          content,
          pinned,
          scope: "global",
          temporal_state: "active",
          sources: ["nexus"],
        });
      } else {
        applyNexusStateSnapshot(await api.nexusAddMemory(tag, content, pinned));
      }
      store.nexus.docs = await api.nexusReadDocs().catch(() => store.nexus.docs);
      rerenderDrawer();
    } else if (formType === "schedule") {
      const fd = new FormData(e.target);
      const name = String(fd.get("name") || "").trim();
      const target = String(fd.get("target") || "").trim();
      const payload = String(fd.get("payload") || "").trim();
      const intervalMinutes = Math.max(1, Number(fd.get("interval")) || 60);
      if (!name || !target || !payload) return;
      applyNexusStateSnapshot(
        await api.nexusUpsertSchedule({
          name,
          kind: uiState.schedKindValue || "agent",
          target,
          payload,
          intervalMinutes,
          enabled: true,
        })
      );
      rerenderDrawer();
    }
  };
}

export function openProfileModal({ onSaved } = {}) {
  const existing = document.getElementById("hub-profile-modal");
  if (existing) existing.remove();

  let selectedAvatar = store.nexus.chief_avatar || DEFAULT_CHIEF_AVATAR;
  const backdrop = document.createElement("div");
  backdrop.id = "hub-profile-modal";
  backdrop.className = "hub-modal-backdrop";
  backdrop.innerHTML = `
    <div class="hub-modal" style="width:min(460px, 92vw);">
      <div class="hub-modal-head">
        <h4>自定义 Stella 主 Bot 形象与昵称</h4>
        <button class="icon-mini-btn" type="button" id="prof-close">✕</button>
      </div>
      <div class="inline-field">
        <label for="prof-name-input">主 Bot 称呼</label>
        <input class="input" id="prof-name-input" type="text" value="${escapeHtml(store.nexus.chief_name || "Stella")}" placeholder="如：Stella / 主 Bot / Assistant" />
      </div>
      <div class="inline-field">
        <label>选择头像</label>
        <div class="chief-avatar-grid" id="prof-avatar-grid">
          ${PRESET_AVATARS.map(
            (a) => `
            <button type="button" class="chief-avatar-opt ${selectedAvatar === a.id ? "is-active" : ""}" data-avatar-path="${escapeHtml(a.id)}" title="${escapeHtml(a.label)}">
              <img src="${escapeHtml(a.id)}" alt="${escapeHtml(a.label)}" />
            </button>
          `
          ).join("")}
          <label class="chief-avatar-opt is-upload" title="从本地上传图片作为头像">
            <span>+ 本地</span>
            <input type="file" id="prof-avatar-upload" accept="image/*" style="display:none;" />
          </label>
        </div>
      </div>
      <div class="hub-modal-foot">
        <button class="btn btn-sm" type="button" id="prof-cancel">取消</button>
        <button class="btn btn-sm btn-primary" type="button" id="prof-save">保存档案</button>
      </div>
    </div>
  `;
  document.body.appendChild(backdrop);

  const grid = backdrop.querySelector("#prof-avatar-grid");
  const nameInput = backdrop.querySelector("#prof-name-input");
  const uploadInput = backdrop.querySelector("#prof-avatar-upload");

  grid.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-avatar-path]");
    if (!btn) return;
    selectedAvatar = btn.dataset.avatarPath;
    for (const el of grid.querySelectorAll(".chief-avatar-opt")) {
      el.classList.toggle("is-active", el === btn);
    }
  });

  uploadInput.addEventListener("change", () => {
    const file = uploadInput.files?.[0];
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      if (typeof reader.result === "string") {
        selectedAvatar = reader.result;
        for (const el of grid.querySelectorAll(".chief-avatar-opt")) el.classList.remove("is-active");
      }
    };
    reader.readAsDataURL(file);
  });

  const close = () => backdrop.remove();
  backdrop.querySelector("#prof-close").addEventListener("click", close);
  backdrop.querySelector("#prof-cancel").addEventListener("click", close);

  backdrop.querySelector("#prof-save").addEventListener("click", async () => {
    const nextName = nameInput.value.trim() || "Stella";
    const nextState = await api.nexusUpdateProfile(nextName, selectedAvatar);
    applyNexusStateSnapshot(nextState);
    onSaved?.(nextState);
    close();
  });
}

export function openNewSwarmModal({
  agentSvgFn,
  projectFolders = [],
  getAgentModelOptions = null,
  ensureAgentCatalog = null,
  isAgentCatalogLoaded = null,
  onCreated,
} = {}) {
  const existing = document.getElementById("hub-swarm-modal");
  if (existing) existing.remove();

  const agents = getPluginSwarmAgents();
  let chosenDir = projectFolders[0]?.path || "";
  let draftSeq = 1;
  const makeDraft = (agentId, overrides = {}) => {
    const ag = agents.find((a) => a.id === agentId) || agents[0] || { id: agentId || "antigravity", label: agentId || "Agent" };
    return {
      uid: `d-${draftSeq++}`,
      agent_type: ag.id,
      display_name: overrides.display_name ?? ag.label,
      role: overrides.role ?? "",
      avatar: overrides.avatar ?? "",
      model: overrides.model ?? "",
    };
  };
  const preferred = ["claude", "codex", "antigravity"];
  const initAgents = preferred.filter((id) => agents.some((a) => a.id === id)).slice(0, 2);
  for (const a of agents) {
    if (initAgents.length >= 2) break;
    if (!initAgents.includes(a.id)) initAgents.push(a.id);
  }
  const draftMembers = initAgents.map((id) => makeDraft(id));

  const folderOptions = [
    ...(projectFolders.length
      ? projectFolders.map((f) => ({
          value: f.path || "",
          label: f.alias || f.name || f.path,
          sub: f.git_branch || f.path,
        }))
      : [{ value: "", label: "默认工作区", sub: "未检测到项目文件夹" }]),
  ];

  const backdrop = document.createElement("div");
  backdrop.id = "hub-swarm-modal";
  backdrop.className = "hub-modal-backdrop";
  backdrop.innerHTML = `
    <div class="hub-modal swarm-create-modal" style="width:min(660px, 95vw);">
      <div class="hub-modal-head">
        <h4>新建多 Agent 群聊</h4>
        <button class="icon-mini-btn" type="button" id="swm-close">✕</button>
      </div>
      <div class="swarm-create-grid">
        <div class="inline-field">
          <label for="swm-title-input">群聊名称</label>
          <input class="input" id="swm-title-input" type="text" placeholder="如：前后端联调群 / 漏洞排查群" value="协同工作群" />
        </div>
        <div class="inline-field">
          <label>共用项目文件夹</label>
          <div id="swm-folder-host"></div>
        </div>
      </div>
      <div class="inline-field">
        <label for="swm-goal-input">群聊总目标 <span class="account-note">（可选）</span></label>
        <input class="input" id="swm-goal-input" type="text" placeholder="描述本次群聊协作要达成的目标..." />
      </div>
      <div class="inline-field">
        <div class="swarm-builder-head">
          <label>群聊成员编排 <span class="account-note">（支持添加复数个同类型 Agent，自定义名称、职责与头像）</span></label>
          <button class="btn btn-sm" type="button" id="swm-add-row" ${agents.length ? "" : "disabled"}>+ 添加成员</button>
        </div>
        <div class="swarm-builder-list" id="swm-members"></div>
      </div>
      <div class="hub-modal-foot">
        <button class="btn btn-sm" type="button" id="swm-cancel">取消</button>
        <button class="btn btn-sm btn-primary" type="button" id="swm-create" ${agents.length ? "" : "disabled"}>创建并进群</button>
      </div>
    </div>
  `;
  document.body.appendChild(backdrop);

  mountPopoverSelect(backdrop.querySelector("#swm-folder-host"), {
    value: chosenDir,
    options: folderOptions,
    searchable: folderOptions.length > 5,
    dropDirection: "down",
    onChange: (val) => {
      chosenDir = val;
    },
  });

  const membersHost = backdrop.querySelector("#swm-members");
  const createBtn = backdrop.querySelector("#swm-create");

  function renderBuilderRows() {
    if (!agents.length) {
      membersHost.innerHTML = `<div class="account-note" style="padding:8px 0;">当前未启用任何 Agent 插件，请先在「插件」页启用本地代理插件。</div>`;
      createBtn.disabled = true;
      return;
    }
    createBtn.disabled = draftMembers.length === 0;
    if (!draftMembers.length) {
      membersHost.innerHTML = `<div class="empty-state" style="padding:12px;">暂无成员，请点击右上角「+ 添加成员」。</div>`;
      return;
    }
    membersHost.innerHTML = draftMembers
      .map(
        (row, idx) => `
      <div class="swarm-builder-row" data-row-uid="${escapeHtml(row.uid)}">
        <button type="button" class="swarm-avatar-btn" data-row-avatar="${escapeHtml(row.uid)}" title="点击自定义头像">
          ${renderMemberAvatarHtml(row, agentSvgFn, "is-md")}
        </button>
        <div class="swarm-builder-fields">
          <div class="swarm-builder-top">
            <div class="swarm-builder-agent" data-row-agent="${escapeHtml(row.uid)}" data-row-idx="${idx}"></div>
            <input class="input input-sm swarm-builder-name" type="text" data-row-name="${escapeHtml(row.uid)}" value="${escapeHtml(row.display_name)}" placeholder="成员名称（如：后端架构师）" />
            <div class="swarm-builder-model" data-row-model="${escapeHtml(row.uid)}" data-row-idx="${idx}"></div>
          </div>
          <input class="input input-sm swarm-builder-role" type="text" data-row-role="${escapeHtml(row.uid)}" value="${escapeHtml(row.role)}" placeholder="职责描述（可选，留空使用默认职责）" />
        </div>
        <div class="swarm-builder-acts">
          <button type="button" class="icon-mini-btn" data-row-dup="${escapeHtml(row.uid)}" title="复制该成员">⧉</button>
          <button type="button" class="icon-mini-btn" data-row-del="${escapeHtml(row.uid)}" title="移除成员">✕</button>
        </div>
      </div>
    `
      )
      .join("");

    const total = draftMembers.length;
    for (const row of draftMembers) {
      const idx = draftMembers.indexOf(row);
      const dropDir = total > 2 && idx >= total - 1 ? "up" : "down";
      const agentHost = membersHost.querySelector(`[data-row-agent="${row.uid}"]`);
      const modelHost = membersHost.querySelector(`[data-row-model="${row.uid}"]`);
      const mountRowModel = (ensured = false) => {
        if (!modelHost || !modelHost.isConnected) return;
        mountPopoverSelect(modelHost, {
          value: row.model || "",
          placeholder: "默认模型",
          compact: true,
          searchable: true,
          dropDirection: dropDir,
          options: getSwarmMemberModelOptions(row.agent_type, getAgentModelOptions),
          onChange: (val) => {
            row.model = val || "";
          },
        });
        const loaded =
          typeof isAgentCatalogLoaded === "function"
            ? isAgentCatalogLoaded(row.agent_type)
            : (getAgentModelOptions?.(row.agent_type) || []).length > 0;
        if (!ensured && !loaded && typeof ensureAgentCatalog === "function") {
          ensureAgentCatalog(row.agent_type).then(() => mountRowModel(true));
        }
      };
      if (agentHost) {
        mountPopoverSelect(agentHost, {
          value: row.agent_type,
          compact: true,
          dropDirection: dropDir,
          options: agents.map((a) => ({
            value: a.id,
            label: a.label,
            iconHtml: agentSvgFn ? agentSvgFn(a.id) : "",
          })),
          onChange: (nextAgent) => {
            const prevLabel = agents.find((a) => a.id === row.agent_type)?.label || row.agent_type;
            const nextLabel = agents.find((a) => a.id === nextAgent)?.label || nextAgent;
            row.agent_type = nextAgent;
            row.model = "";
            if (!row.display_name.trim() || row.display_name.trim() === prevLabel) {
              row.display_name = nextLabel;
              const nameEl = membersHost.querySelector(`[data-row-name="${row.uid}"]`);
              if (nameEl) nameEl.value = nextLabel;
            }
            if (!row.avatar) {
              const avBtn = membersHost.querySelector(`[data-row-avatar="${row.uid}"]`);
              if (avBtn) avBtn.innerHTML = renderMemberAvatarHtml(row, agentSvgFn, "is-md");
            }
            mountRowModel();
          },
        });
      }
      mountRowModel();
    }
  }

  renderBuilderRows();

  backdrop.querySelector("#swm-add-row")?.addEventListener("click", () => {
    if (!agents.length) return;
    const nextAgent = agents[draftMembers.length % agents.length];
    const countSame = draftMembers.filter((r) => r.agent_type === nextAgent.id).length;
    draftMembers.push(
      makeDraft(nextAgent.id, {
        display_name: countSame ? `${nextAgent.label} ${countSame + 1}` : nextAgent.label,
      })
    );
    renderBuilderRows();
  });

  membersHost.addEventListener("input", (e) => {
    const nameEl = e.target.closest("[data-row-name]");
    if (nameEl) {
      const row = draftMembers.find((r) => r.uid === nameEl.dataset.rowName);
      if (row) row.display_name = nameEl.value;
      return;
    }
    const roleEl = e.target.closest("[data-row-role]");
    if (roleEl) {
      const row = draftMembers.find((r) => r.uid === roleEl.dataset.rowRole);
      if (row) row.role = roleEl.value;
    }
  });

  membersHost.addEventListener("click", (e) => {
    const avBtn = e.target.closest("[data-row-avatar]");
    if (avBtn) {
      const row = draftMembers.find((r) => r.uid === avBtn.dataset.rowAvatar);
      if (!row) return;
      openAvatarPickerModal({
        currentAvatar: row.avatar,
        agentType: row.agent_type,
        agentSvg: agentSvgFn,
        onSelect: (nextAvatar) => {
          row.avatar = nextAvatar || "";
          avBtn.innerHTML = renderMemberAvatarHtml(row, agentSvgFn, "is-md");
        },
      });
      return;
    }
    const dupBtn = e.target.closest("[data-row-dup]");
    if (dupBtn) {
      const row = draftMembers.find((r) => r.uid === dupBtn.dataset.rowDup);
      if (!row) return;
      const idx = draftMembers.indexOf(row);
      const countSame = draftMembers.filter((r) => r.agent_type === row.agent_type).length;
      const baseLabel = agents.find((a) => a.id === row.agent_type)?.label || row.agent_type;
      draftMembers.splice(
        idx + 1,
        0,
        makeDraft(row.agent_type, {
          display_name: `${baseLabel} ${countSame + 1}`,
          role: row.role,
          avatar: row.avatar,
          model: row.model,
        })
      );
      renderBuilderRows();
      return;
    }
    const delBtn = e.target.closest("[data-row-del]");
    if (delBtn) {
      const idx = draftMembers.findIndex((r) => r.uid === delBtn.dataset.rowDel);
      if (idx >= 0) {
        draftMembers.splice(idx, 1);
        renderBuilderRows();
      }
    }
  });

  const close = () => backdrop.remove();
  backdrop.querySelector("#swm-close").addEventListener("click", close);
  backdrop.querySelector("#swm-cancel").addEventListener("click", close);

  createBtn.addEventListener("click", async () => {
    const title = backdrop.querySelector("#swm-title-input").value.trim() || "协同工作群";
    const goal = backdrop.querySelector("#swm-goal-input").value.trim();
    if (!draftMembers.length) return;
    const memberSpecs = draftMembers.map((r) => ({
      agent_type: r.agent_type,
      display_name: r.display_name.trim() || null,
      role: r.role.trim() || null,
      avatar: r.avatar.trim() || null,
      model: r.model.trim() || null,
    }));
    const nextState = await api.swarmCreateRoom(
      title,
      memberSpecs.map((s) => s.agent_type),
      null,
      chosenDir || null,
      memberSpecs,
      goal || null
    );
    applyNexusStateSnapshot(nextState);
    const createdRoom = nextState.swarm_rooms?.[0];
    close();
    if (createdRoom) onCreated?.(createdRoom.id);
  });
}

const sharedUiState = {
  chiefDrawerTab: "cloud",
  swarmDrawerTab: "overview",
  swarmViewMode: "board",
  swarmTopoSelectedAgent: "",
  drawerCollapsed: false,
  swarmDrawerCollapsed: false,
  cloudTag: "",
  cloudMemId: "",
  activeDoc: "SOUL.md",
  docTip: "",
  schedKindValue: "agent",
  dispatchingMsgId: null,
  stellaStarmapOpen: false,
};

export function renderChiefWorkspace(paneEl, { renderSafeMarkdown, agentSvg, agentDisplayName, openHerdrSession, openSwarmRoom, openPlugins, onStateChange } = {}) {
  ensureGalaxiaStarmapOverlay();
  const chiefName = store.nexus.chief_name || "Stella";
  const chiefAvatar = store.nexus.chief_avatar || DEFAULT_CHIEF_AVATAR;
  const starters=gateway() ? STARTER_PROMPTS.filter(p=>!p.service || getService(p.service)) : [];
  const curBrainModel = store.nexus.brain_model || "agy-cli/gemini-4-hydrogen";
  const galaxiaRooms = store.nexus.swarm_rooms || [];
  const hasLiveGalaxia = galaxiaRooms.some((r) => ["planning", "running", "working"].includes(r.hive?.status));
  const awaitingDispersion = galaxiaRooms.some((r) => r.hive?.pending_dispersion?.status === "awaiting_confirm");
  const stellaStarIcon = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="M12 2.4L14.35 9.65L21.6 12L14.35 14.35L12 21.6L9.65 14.35L2.4 12L9.65 9.65L12 2.4Z" fill="currentColor" fill-opacity="0.22" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/><circle cx="12" cy="12" r="2" fill="currentColor"/></svg>`;

  if (paneEl.__stellaStarmapCtrl) {
    paneEl.__stellaStarmapCtrl.destroy?.();
    paneEl.__stellaStarmapCtrl = null;
  }

  if (!store.nexus.docs?.docs_dir) {
    api.nexusReadDocs().then((d) => {
      if (d) {
        store.nexus.docs = d;
        if (sharedUiState.chiefDrawerTab === "docs") paintDrawerBody();
      }
    }).catch(() => {});
  }

  paneEl.innerHTML = `
    <div class="orch-shell">
      <div class="stella-starmap-host" id="stella-starmap-host" ${sharedUiState.stellaStarmapOpen ? "" : "hidden"}></div>
      <div class="nexus-layout" id="stella-chat-layout" ${sharedUiState.stellaStarmapOpen ? "hidden" : ""}>
        <section class="nexus-chat-col">
          <div class="nexus-feed" id="chief-feed"></div>
          <div class="nexus-composer-wrap">
            <div class="harness-composer-card">
              <textarea class="harness-textarea" id="chief-input" rows="2" placeholder="向 ${escapeHtml(chiefName)} 下达目标、读取 Lumen 状态或发起 Galaxia 色散..." ${store.nexus.thinking ? "disabled" : ""}></textarea>
              <div class="harness-composer-foot">
                <div class="composer-foot-left" style="gap:6px;">
                  <div class="model-picker-wrap" id="chief-brain-picker-host"></div>
                  <span class="nexus-perm-pill" title="只读工具（项目/目录/文件/Git/会话/状态）免确认自动执行；写操作、命令执行、下载与派发须经你确认">只读自动 · 变更审批</span>
                </div>
                <button class="send-circle-btn" id="chief-send-btn" title="发送 (Enter)" ${store.nexus.thinking ? "disabled" : ""}>
                  <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2">
                    <line x1="22" y1="2" x2="11" y2="13" />
                    <polygon points="22 2 15 22 11 13 2 9 22 2" />
                  </svg>
                </button>
              </div>
            </div>
          </div>
        </section>

        <aside class="nexus-drawer ${sharedUiState.drawerCollapsed ? "is-collapsed" : ""}" id="chief-drawer">
          <div class="nexus-drawer-tabs" id="chief-drawer-tabs" style="grid-template-columns:repeat(4,1fr);">
            <button class="tab-btn ${sharedUiState.chiefDrawerTab === "cloud" ? "is-active" : ""}" data-tab="cloud">云图</button>
            <button class="tab-btn ${sharedUiState.chiefDrawerTab === "docs" ? "is-active" : ""}" data-tab="docs">档案 MD</button>
            <button class="tab-btn ${sharedUiState.chiefDrawerTab === "missions" ? "is-active" : ""}" data-tab="missions">任务</button>
            <button class="tab-btn ${sharedUiState.chiefDrawerTab === "schedules" ? "is-active" : ""}" data-tab="schedules">定时</button>
          </div>
          <div class="nexus-drawer-body" id="chief-drawer-body"></div>
        </aside>
      </div>
    </div>
  `;

  const feedEl = paneEl.querySelector("#chief-feed");
  const inputEl = paneEl.querySelector("#chief-input");
  const sendBtn = paneEl.querySelector("#chief-send-btn");
  const drawerEl = paneEl.querySelector("#chief-drawer");
  const drawerTabsEl = paneEl.querySelector("#chief-drawer-tabs");
  const drawerBodyEl = paneEl.querySelector("#chief-drawer-body");
  const brainHostEl = paneEl.querySelector("#chief-brain-picker-host");
  const starmapHostEl = paneEl.querySelector("#stella-starmap-host");
  const chatLayoutEl = paneEl.querySelector("#stella-chat-layout");

  function syncTopbarStarmapBtn() {
    const btn = document.querySelector("#chief-starmap-open");
    if (!btn) return;
    btn.setAttribute("aria-expanded", sharedUiState.stellaStarmapOpen ? "true" : "false");
  }

  function closeStellaStarmap() {
    sharedUiState.stellaStarmapOpen = false;
    if (paneEl.__stellaStarmapCtrl) {
      paneEl.__stellaStarmapCtrl.destroy?.();
      paneEl.__stellaStarmapCtrl = null;
    }
    if (starmapHostEl) {
      starmapHostEl.hidden = true;
      starmapHostEl.replaceChildren();
    }
    if (chatLayoutEl) chatLayoutEl.hidden = false;
    syncTopbarStarmapBtn();
    inputEl?.focus?.();
  }

  function openStellaStarmap() {
    if (!starmapHostEl) return;
    sharedUiState.stellaStarmapOpen = true;
    if (chatLayoutEl) chatLayoutEl.hidden = true;
    starmapHostEl.hidden = false;
    syncTopbarStarmapBtn();
    if (paneEl.__stellaStarmapCtrl) {
      paneEl.__stellaStarmapCtrl.destroy?.();
      paneEl.__stellaStarmapCtrl = null;
    }
    paneEl.__stellaStarmapCtrl = mountGalaxiaStarmap(starmapHostEl, {
      level: "global",
      exitLabel: "退出星图",
      enableEscape: true,
      avatar: agentSvg,
      markdown: renderSafeMarkdown,
      onExit: closeStellaStarmap,
      onOpenSession: (sid) => {
        closeStellaStarmap();
        openHerdrSession?.(sid);
      },
      onOpenRoom: (rid) => {
        closeStellaStarmap();
        openSwarmRoom?.(rid);
      },
      onRoomUpdate: (next) => {
        if (!next?.id) return;
        const rooms = store.nexus.swarm_rooms || [];
        const idx = rooms.findIndex((r) => r.id === next.id);
        if (idx >= 0) rooms[idx] = { ...rooms[idx], ...next };
        else rooms.push(next);
        onStateChange?.();
      },
    });
  }

  syncTopbarStarmapBtn();
  paneEl.__toggleChiefStarmap = () => {
    if (sharedUiState.stellaStarmapOpen) closeStellaStarmap();
    else openStellaStarmap();
  };
  if (sharedUiState.stellaStarmapOpen) {
    openStellaStarmap();
  }

  function syncTopbarDrawerBtn() {
    const btn = document.querySelector("#chief-drawer-open");
    if (!btn) return;
    btn.setAttribute("aria-expanded", sharedUiState.drawerCollapsed ? "false" : "true");
  }
  syncTopbarDrawerBtn();
  paneEl.__toggleChiefDrawer = () => {
    sharedUiState.drawerCollapsed = !sharedUiState.drawerCollapsed;
    drawerEl.classList.toggle("is-collapsed", sharedUiState.drawerCollapsed);
    syncTopbarDrawerBtn();
  };

  function mountChiefModelPicker() {
    if (!brainHostEl) return;
    const options = getGatewayModelOptions();
    let currentModel = store.nexus.brain_model || curBrainModel;
    let currentEffort = String(store.nexus.brain_reasoning_effort || "").trim();

    brainHostEl.innerHTML = `
      <button type="button" class="model-picker-trigger popover-select-trigger is-compact" data-mtp-trigger aria-expanded="false">
        <span class="model-picker-label"></span><span class="mtp-level"></span>
        <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polyline points="6 9 12 15 18 9"/></svg>
      </button>
      <div class="model-popover mtp-menu is-hidden" data-mtp-menu>
        <div class="mtp-search">
          <svg width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" viewBox="0 0 24 24"><circle cx="10" cy="10" r="7"/><path d="m15 15 6 6"/></svg>
          <input type="search" placeholder="搜索模型或服务商" aria-label="搜索模型或服务商" autocomplete="off">
          <span data-mtp-count></span>
        </div>
        <div class="model-popover-list" data-mtp-models></div>
        <div data-mtp-think-section></div>
      </div>`;

    const trigger = brainHostEl.querySelector("[data-mtp-trigger]");
    const menu = brainHostEl.querySelector("[data-mtp-menu]");
    const search = menu.querySelector("input");
    const list = menu.querySelector("[data-mtp-models]");
    const levelsHost = menu.querySelector("[data-mtp-think-section]");

    const paintSelection = () => {
      const selected = options.find((o) => o.value === currentModel);
      const effortOpts = getGatewayReasoningOptions(currentModel);
      trigger.title = currentModel || "选择模型";
      trigger.querySelector(".model-picker-label").textContent = selected?.label || currentModel || "选择模型";
      trigger.querySelector(".mtp-level").textContent = effortOpts.length > 1
        ? (currentEffort ? formatReasoningShort(currentEffort) : "默认")
        : "";
      levelsHost.hidden = effortOpts.length <= 1;
      levelsHost.innerHTML = effortOpts.length > 1
        ? `<span>思考强度</span><div class="mtp-levels">${effortOpts
            .map((opt) => {
              const pressed = (opt.value || "") === (currentEffort || "");
              const shortText = opt.value ? formatReasoningShort(opt.value) : "默认";
              return `<button type="button" data-mtp-think-val="${escapeHtml(opt.value)}" aria-pressed="${pressed}" title="${escapeHtml(opt.label)}">${escapeHtml(shortText)}</button>`;
            })
            .join("")}</div>`
        : "";
    };

    const paintModels = () => {
      const tokens = search.value.trim().toLowerCase().split(/\s+/).filter(Boolean);
      const matches = options.filter((o) => {
        const hay = `${o.label} ${o.value} ${o.sub || ""}`.toLowerCase();
        return tokens.every((t) => hay.includes(t));
      });
      menu.querySelector("[data-mtp-count]").textContent = String(matches.length);
      list.innerHTML =
        matches
          .map((o) => {
            const active = o.value === currentModel;
            return `<button type="button" class="model-option-btn ${active ? "is-active" : ""}" aria-pressed="${active}" title="${escapeHtml(o.value)}" data-mtp-model-val="${escapeHtml(o.value)}">
              <span class="mtp-name">${escapeHtml(o.label)}<small>${escapeHtml(o.sub || "")}</small></span>
              ${active ? "✓" : ""}
            </button>`;
          })
          .join("") || `<div class="account-note">没有找到匹配的模型</div>`;
      list.scrollTop = 0;
    };

    const close = () => {
      menu.classList.add("is-hidden");
      trigger.setAttribute("aria-expanded", "false");
    };

    paintSelection();

    trigger.addEventListener("click", (e) => {
      e.stopPropagation();
      if (!menu.classList.contains("is-hidden")) return close();
      for (const p of document.querySelectorAll(".model-popover, .telemetry-popover")) p.classList.add("is-hidden");
      menu.classList.remove("is-hidden");
      trigger.setAttribute("aria-expanded", "true");
      search.value = "";
      paintModels();
      search.focus({ preventScroll: true });
    });

    search.addEventListener("input", paintModels);
    menu.addEventListener("keydown", (e) => {
      if (e.isComposing) return;
      if (e.key === "Escape") {
        e.preventDefault();
        close();
        trigger.focus();
      }
    });
    menu.addEventListener("click", async (e) => {
      e.stopPropagation();
      const modelBtn = e.target.closest("[data-mtp-model-val]");
      const thinkBtn = e.target.closest("[data-mtp-think-val]");
      if (!modelBtn && !thinkBtn) return;
      if (modelBtn) {
        currentModel = modelBtn.dataset.mtpModelVal;
        paintSelection();
        close();
        applyNexusStateSnapshot(await api.nexusSetBrain(currentModel));
        onStateChange?.();
        return;
      }
      if (thinkBtn) {
        currentEffort = thinkBtn.dataset.mtpThinkVal || "";
        paintSelection();
        close();
        applyNexusStateSnapshot(await api.nexusSetBrain(null, currentEffort));
        onStateChange?.();
      }
    });
  }
  if (gateway()) {
    mountChiefModelPicker();
  } else {
    inputEl.disabled = sendBtn.disabled = true;
    inputEl.placeholder = "请先在插件面板启用模型网关";
  }

  if (gateway() && !gatewayModels().length) {
    gateway().loadModels()
      .then((list) => {
        if (Array.isArray(list) && list.length) {
          if (document.contains(brainHostEl)) {
            const isMenuOpen = Boolean(
              brainHostEl.querySelector(".model-popover:not(.is-hidden)")
            );
            if (!isMenuOpen) mountChiefModelPicker();
          }
        }
      })
      .catch(() => {});
  }

  function paintDrawerBody() {
    for (const b of drawerTabsEl.querySelectorAll("[data-tab]")) {
      b.classList.toggle("is-active", b.dataset.tab === sharedUiState.chiefDrawerTab);
    }
    drawerBodyEl.innerHTML = renderDrawerBodyHtml(sharedUiState.chiefDrawerTab, sharedUiState);
    wireDrawerInteractions(drawerBodyEl, sharedUiState, paintDrawerBody, { openHerdrSession });
  }

  function buildToolTracesHtml(traces, { live = false } = {}) {
    if (!Array.isArray(traces) || !traces.length) return "";
    const rowsHtml = traces
      .map((t) => {
        const status = t.status || "done";
        const dotCls =
          status === "running" ? "is-running" : status === "error" ? "is-err" : "is-done";
        const label = t.label || t.name || "只读工具";
        const summary = t.summary || "";
        const detail = t.detail || "";
        return `
          <div class="nexus-tool-row ${dotCls}">
            <span class="nexus-tool-dot ${dotCls}"></span>
            <span class="nexus-tool-label">${escapeHtml(label)}</span>
            ${summary ? `<span class="nexus-tool-summary">${escapeHtml(summary)}</span>` : ""}
            ${detail ? `<span class="nexus-tool-detail">${escapeHtml(detail)}</span>` : ""}
          </div>
        `;
      })
      .join("");

    if (live) {
      return `
        <div class="nexus-tool-live">
          <div class="nexus-tool-live-head">
            <span class="nexus-tool-ro-badge">只读自动</span>
            <span>正在核实本地信息（${traces.length} 项）</span>
          </div>
          <div class="nexus-tool-list">${rowsHtml}</div>
        </div>
      `;
    }

    const errCount = traces.filter((t) => t.status === "error").length;
    const summaryText = errCount
      ? `已自动执行 ${traces.length} 项只读核实（${errCount} 项受限或失败）`
      : `已自动执行 ${traces.length} 项只读核实`;
    return `
      <details class="nexus-tool-trace">
        <summary class="nexus-tool-trace-sum">
          <span class="nexus-tool-ro-badge">只读自动</span>
          <span>${escapeHtml(summaryText)}</span>
        </summary>
        <div class="nexus-tool-list">${rowsHtml}</div>
      </details>
    `;
  }

  function paintFeed() {
    const msgs = store.nexus.messages || [];
    if (!msgs.length && !store.nexus.thinking) {
      feedEl.innerHTML = `
        <div class="nexus-welcome">
          <img class="chief-welcome-avatar" src="${escapeHtml(chiefAvatar)}" alt="" />
          <h2>你好，我是 ${escapeHtml(chiefName)}</h2>
          <p>${gateway() ? "主 Bot 已接入 Lumen 状态与 Galaxia 集群：只读查询自动核实本地项目，Dispersion 拆解默认预览确认后派发。" : "启用模型网关插件后即可使用 Stella 主 Bot 对话。"}</p>
          <div class="nexus-starter-grid">
            ${starters.map(
              (item, idx) => `
              <button class="nexus-starter-card" type="button" data-starter-idx="${idx}">
                <strong>${escapeHtml(item.title)}</strong>
                <span>${escapeHtml(item.prompt)}</span>
              </button>
            `
            ).join("")}
          </div>
        </div>
      `;
      return;
    }

    const bodyHtml = msgs
      .map((msg) => {
        if (msg.role === "user") {
          return `
            <div class="nexus-msg-row is-user">
              <div class="nexus-msg-col is-user">
                <div class="nexus-msg-meta is-user">
                  <span class="nexus-msg-name">你</span>
                  ${msg.timestamp_ms ? `<span class="nexus-bot-time">${escapeHtml(formatTime(msg.timestamp_ms))}</span>` : ""}
                </div>
                <div class="nexus-msg-user">${escapeHtml(msg.content)}</div>
              </div>
            </div>`;
        }
        const plan = msg.plan;
        const planHtml = plan ? buildPlanCardHtml(msg, plan) : "";
        const tracesHtml = buildToolTracesHtml(msg.tool_traces, { live: false });
        const modelLabel = getGatewayModelDisplay(msg.model || store.nexus.brain_model || curBrainModel);
        return `
          <div class="nexus-msg-row is-bot">
            <img class="nexus-chat-avatar" src="${escapeHtml(chiefAvatar)}" alt="" draggable="false" />
            <div class="nexus-msg-col is-bot">
              <div class="nexus-msg-meta">
                <span class="nexus-msg-name">${escapeHtml(chiefName)}</span>
                <span class="nexus-msg-model">${escapeHtml(modelLabel)}</span>
                ${store.nexus.brain_reasoning_effort ? `<span class="tag">${escapeHtml(formatReasoningShort(store.nexus.brain_reasoning_effort))}</span>` : ""}
                <span class="nexus-bot-time">${escapeHtml(formatTime(msg.timestamp_ms))}</span>
              </div>
              <div class="nexus-msg-bot">
                ${tracesHtml}
                <div class="md-body">${renderSafeMarkdown ? renderSafeMarkdown(msg.content || "") : escapeHtml(msg.content || "")}</div>
                ${planHtml}
              </div>
            </div>
          </div>
        `;
      })
      .join("");

    const liveToolsHtml = buildToolTracesHtml(store.nexus.streamingTools, { live: true });
    const streamHtml = store.nexus.thinking
      ? `
        <div class="nexus-msg-row is-bot">
          <img class="nexus-chat-avatar" src="${escapeHtml(chiefAvatar)}" alt="" draggable="false" />
          <div class="nexus-msg-col is-bot">
            <div class="nexus-msg-meta">
              <span class="nexus-msg-name">${escapeHtml(chiefName)}</span>
              <span class="nexus-msg-model">${escapeHtml(getGatewayModelDisplay(store.nexus.brain_model || curBrainModel))}</span>
              <span class="nexus-bot-time">${store.nexus.streamingTools?.length ? "只读核实中..." : "思考中..."}</span>
            </div>
            <div class="nexus-msg-bot is-streaming">
              ${liveToolsHtml}
              <div class="md-body">${
                store.nexus.streamingText
                  ? renderSafeMarkdown
                    ? renderSafeMarkdown(store.nexus.streamingText)
                    : escapeHtml(store.nexus.streamingText)
                  : store.nexus.streamingTools?.length
                  ? `<p style="color:var(--ink-muted);">正在汇总只读检查结果...</p>`
                  : `<p style="color:var(--ink-muted);">正在思考...</p>`
              }</div>
            </div>
          </div>
        </div>
      `
      : "";

    feedEl.innerHTML = bodyHtml + streamHtml;

    for (const host of feedEl.querySelectorAll("[data-step-agent-host]")) {
      const msgId = host.dataset.msgId;
      const stepIdx = Number(host.dataset.stepIdx);
      const isDraft = host.dataset.draft === "1";
      const msg = store.nexus.messages.find((m) => m.id === msgId);
      const step = msg?.plan?.steps?.[stepIdx];
      if (!step) continue;
      mountPopoverSelect(host, {
        value: normalizeAgentKey(step.target),
        compact: true,
        disabled: !isDraft,
        options: getAgentSelectOptions(agentSvg, agentDisplayName),
        onChange: (val) => {
          step.target = val;
        },
      });
    }

    feedEl.scrollTop = feedEl.scrollHeight;
  }
  paneEl.__orchPaintFeed = paintFeed;

  function buildPlanCardHtml(msg, plan) {
    const isDraft = plan.status === "draft";
    const isCancelled = plan.status === "cancelled";
    const isDispatched = plan.status === "dispatched";
    const statusText = isCancelled ? "已取消" : isDispatched ? "已派发执行" : "待确认方案";
    const statusCls = isCancelled ? "" : isDispatched ? "is-done" : "is-live";
    const stepsHtml = (plan.steps || [])
      .map((st, idx) => {
        const badge = STEP_STATUS_MAP[st.status] || STEP_STATUS_MAP.pending;
        const targetControl =
          st.kind === "agent"
            ? `<div data-step-agent-host data-msg-id="${escapeHtml(msg.id)}" data-step-idx="${idx}" data-draft="${isDraft ? "1" : "0"}"></div>`
            : `<input class="nexus-step-input" data-step-field="target" data-step-idx="${idx}" placeholder="${st.kind === "swarm" ? "群聊总目标" : ""}" value="${escapeHtml(st.target || "")}" ${isDraft ? "" : "disabled"} />`;
        const jumpBtn =
          st.kind === "agent" && st.ref_id
            ? `<button class="btn btn-sm" type="button" data-orch-jump-session="${escapeHtml(st.ref_id)}">前往会话</button>`
            : st.kind === "swarm" && st.ref_id
            ? `<button class="btn btn-sm btn-primary" type="button" data-orch-jump-swarm="${escapeHtml(st.ref_id)}">进入群聊</button>`
            : st.kind === "aria2" && st.status === "done"
            ? `<button class="btn btn-sm" type="button" data-orch-jump-aria2>查看下载</button>`
            : "";
        const swarmMembersHtml =
          st.kind === "swarm" && Array.isArray(st.swarm_members) && st.swarm_members.length
            ? `<div class="nexus-plan-swarm-members">${st.swarm_members
                .map(
                  (m, mi) => `
                <div class="nexus-plan-member-pill">
                  ${renderMemberAvatarHtml(m, agentSvg, "is-xs")}
                  <div class="nexus-plan-member-info">
                    ${
                      isDraft
                        ? `<div class="nexus-plan-member-edit">
                            <input class="input input-sm" type="text" data-swarm-plan-name="${idx}:${mi}" value="${escapeHtml(m.display_name || m.agent_type)}" placeholder="成员名称" />
                            <span class="tag">${escapeHtml(m.agent_type)}</span>
                            <input class="input input-sm" type="text" data-swarm-plan-role="${idx}:${mi}" value="${escapeHtml(m.role || "")}" placeholder="职责分工" />
                          </div>`
                        : `<strong>${escapeHtml(m.display_name || m.agent_type)}</strong> <span class="tag">${escapeHtml(m.agent_type)}</span>${m.role ? `<span class="account-note">· ${escapeHtml(m.role)}</span>` : ""}`
                    }
                  </div>
                </div>
              `
                )
                .join("")}</div>`
            : "";

        return `
          <div class="nexus-plan-step ${!st.enabled ? "is-disabled" : ""}">
            <div class="nexus-step-top">
              <label class="nexus-step-check">
                <input type="checkbox" data-step-field="enabled" data-step-idx="${idx}" ${st.enabled ? "checked" : ""} ${isDraft ? "" : "disabled"} />
                <span class="nexus-step-title">${escapeHtml(st.title || `步骤 ${idx + 1}`)}</span>
              </label>
              <div class="nexus-step-badges">
                <span class="tag">${escapeHtml(KIND_LABELS[st.kind] || st.kind)}</span>
                ${targetControl}
                <span class="nexus-pill-state ${badge.cls}">${escapeHtml(badge.text)}</span>
                ${jumpBtn}
              </div>
            </div>
            ${
              (st.kind === "agent" || st.kind === "swarm") && (isDraft || st.cwd)
                ? isDraft
                  ? `<input class="nexus-step-cwd" data-step-field="cwd" data-step-idx="${idx}" placeholder="${st.kind === "swarm" ? "共用项目目录（可选，留空用默认目录）" : "工作目录（可选，留空用默认目录）"}" value="${escapeHtml(st.cwd || "")}" />`
                  : `<div class="nexus-step-cwd-readonly">目录: ${escapeHtml(st.cwd || "")}</div>`
                : ""
            }
            ${swarmMembersHtml}
            ${
              isDraft
                ? `<textarea class="nexus-step-payload" data-step-field="payload" data-step-idx="${idx}" rows="2" placeholder="${st.kind === "swarm" ? "可选：建群后由中枢发出的开场分工消息（可 @成员名）" : ""}">${escapeHtml(st.payload || "")}</textarea>`
                : st.payload
                ? `<div class="nexus-step-readonly">${escapeHtml(st.payload)}</div>`
                : ""
            }
            ${st.error ? `<div class="nexus-step-err">${escapeHtml(st.error)}</div>` : ""}
          </div>
        `;
      })
      .join("");

    return `
      <div class="nexus-plan-card ${isCancelled ? "is-cancelled" : ""}" data-plan-msg-id="${escapeHtml(msg.id)}">
        <div class="nexus-plan-head">
          <div class="nexus-plan-title"><span class="gold-diamond"></span><span>${escapeHtml(plan.summary || "执行调度方案")}</span></div>
          <span class="nexus-pill-state ${statusCls}">${statusText}</span>
        </div>
        <div class="nexus-plan-steps">${stepsHtml}</div>
        ${
          isDraft
            ? `
            <div class="nexus-plan-foot">
              <span class="account-note">可改派成员、勾选步骤或修改指令</span>
              <div style="display:flex;gap:8px;">
                <button class="btn btn-sm" type="button" data-cancel-plan="${escapeHtml(msg.id)}" ${sharedUiState.dispatchingMsgId === msg.id ? "disabled" : ""}>取消</button>
                <button class="btn btn-sm btn-primary" type="button" data-dispatch-plan="${escapeHtml(msg.id)}" ${sharedUiState.dispatchingMsgId === msg.id ? "disabled" : ""}>${
                sharedUiState.dispatchingMsgId === msg.id ? "派发中..." : "确认派发执行"
              }</button>
              </div>
            </div>
          `
            : ""
        }
      </div>
    `;
  }

  paintFeed();
  paintDrawerBody();

  subscribeStore((topic) => {
    if (
      (topic === "plugin:mirage" || topic === "plugins") &&
      sharedUiState.chiefDrawerTab === "cloud" &&
      drawerBodyEl.isConnected
    ) {
      paintDrawerBody();
    }
  });

  async function askChief(text) {
    if (!gateway()) return openPlugins?.();
    const clean = String(text || "").trim();
    if (!clean || store.nexus.thinking) return;
    store.nexus.thinking = true;
    store.nexus.streamingText = "";
    store.nexus.streamingTools = [];
    store.nexus.messages = [
      ...store.nexus.messages,
      { id: `u-${Date.now()}`, role: "user", content: clean, plan: null, timestamp_ms: Date.now() },
    ];
    inputEl.value = "";
    paintFeed();
    sendBtn.disabled = true;
    inputEl.disabled = true;
    try {
      const res = await api.nexusAskBrain(clean, buildLiveContextSnapshot());
      store.nexus.thinking = false;
      store.nexus.streamingText = "";
      store.nexus.streamingTools = [];
      if (res?.state) applyNexusStateSnapshot(res.state);
      else applyNexusStateSnapshot(await api.nexusLoadState());
    } catch (err) {
      store.nexus.thinking = false;
      store.nexus.streamingText = "";
      store.nexus.streamingTools = [];
      store.nexus.messages.push({
        id: `err-${Date.now()}`,
        role: "nexus",
        content: `调用失败: ${String(err?.message || err)}`,
        timestamp_ms: Date.now(),
      });
    } finally {
      onStateChange?.();
    }
  }

  drawerTabsEl.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-tab]");
    if (!btn) return;
    sharedUiState.chiefDrawerTab = btn.dataset.tab;
    paintDrawerBody();
    if (sharedUiState.chiefDrawerTab === "cloud" && dreaming()?.isTakingOverNexus?.()) {
      void dreaming()?.refresh?.().catch(() => {});
    }
  });

  sendBtn.addEventListener("click", () => askChief(inputEl.value));
  inputEl.addEventListener("keydown", (e) => {
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      askChief(inputEl.value);
    }
  });

  feedEl.addEventListener("click", async (e) => {
    const starter = e.target.closest("[data-starter-idx]");
    if (starter) {
      const item = starters[Number(starter.dataset.starterIdx)];
      if (item) askChief(item.prompt);
      return;
    }
    const dispatchBtn = e.target.closest("[data-dispatch-plan]");
    if (dispatchBtn) {
      const msgId = dispatchBtn.dataset.dispatchPlan;
      const msg = store.nexus.messages.find((m) => m.id === msgId);
      const cardEl = dispatchBtn.closest("[data-plan-msg-id]");
      if (!msg?.plan || !cardEl) return;
      const editedPlan = structuredClone(msg.plan);
      editedPlan.steps = (editedPlan.steps || []).map((st, idx) => {
        const chk = cardEl.querySelector(`[data-step-field="enabled"][data-step-idx="${idx}"]`);
        const tgt = cardEl.querySelector(`[data-step-field="target"][data-step-idx="${idx}"]`);
        const pay = cardEl.querySelector(`[data-step-field="payload"][data-step-idx="${idx}"]`);
        const cwd = cardEl.querySelector(`[data-step-field="cwd"][data-step-idx="${idx}"]`);
        const cwdVal = cwd ? cwd.value.trim() : (st.cwd || "");
        const swarmMembers = Array.isArray(st.swarm_members)
          ? st.swarm_members.map((m, mi) => {
              const nameEl = cardEl.querySelector(`[data-swarm-plan-name="${idx}:${mi}"]`);
              const roleEl = cardEl.querySelector(`[data-swarm-plan-role="${idx}:${mi}"]`);
              return {
                ...m,
                display_name: nameEl ? (nameEl.value.trim() || null) : (m.display_name || null),
                role: roleEl ? (roleEl.value.trim() || null) : (m.role || null),
              };
            })
          : [];
        return {
          ...st,
          enabled: chk ? chk.checked : st.enabled,
          target: tgt ? tgt.value.trim() : st.target,
          payload: pay ? pay.value.trim() : st.payload,
          cwd: cwdVal || null,
          swarm_members: swarmMembers,
        };
      });
      if (!downloads() && editedPlan.steps.some(s=>s.enabled && s.kind==="aria2")) {
        dispatchBtn.textContent="请启用下载插件或取消勾选下载步骤";
        return;
      }
      sharedUiState.dispatchingMsgId = msgId;
      paintFeed();
      try {
        const nextState = await api.nexusDispatchPlan(msgId, editedPlan);
        applyNexusStateSnapshot(nextState);
        if (editedPlan.steps.some((s) => s.enabled && s.kind === "aria2")) downloads()?.refresh();
      } finally {
        sharedUiState.dispatchingMsgId = null;
        onStateChange?.();
      }
      return;
    }
    const cancelBtn = e.target.closest("[data-cancel-plan]");
    if (cancelBtn) {
      applyNexusStateSnapshot(await api.nexusCancelPlan(cancelBtn.dataset.cancelPlan));
      onStateChange?.();
      return;
    }
    const jumpSess = e.target.closest("[data-orch-jump-session]");
    if (jumpSess) {
      openHerdrSession?.(jumpSess.dataset.orchJumpSession);
      return;
    }
    const jumpSwarm = e.target.closest("[data-orch-jump-swarm]");
    if (jumpSwarm) {
      openSwarmRoom?.(jumpSwarm.dataset.orchJumpSwarm);
      return;
    }
    if (e.target.closest("[data-orch-jump-aria2]")) {
      if (downloads()) downloads().open(); else openPlugins?.();
    }
  });
}

function buildSwarmOverviewHtml(room, chiefName, { agentSvg = null } = {}) {
  const ov = buildSwarmOverviewData(room, chiefName);

  const threadsHtml = ov.threads.length
    ? ov.threads
        .map((t) => {
          const tid = t.id || t.agent_type;
          const badgeCls =
            t.state === "working"
              ? "is-live"
              : t.state === "error"
              ? "is-err"
              : t.state === "active"
              ? "is-done"
              : "";
          const badgeText =
            t.state === "working"
              ? "执行中"
              : t.state === "error"
              ? "异常"
              : t.state === "active"
              ? `已发言 ${t.count}`
              : "待命";
          return `
            <div class="swarm-thread-card ${sharedUiState.swarmTopoSelectedAgent === tid ? "is-selected" : ""}" data-swarm-thread-agent="${escapeHtml(tid)}">
              <div class="swarm-thread-head">
                <span class="swarm-member-id">
                  ${renderMemberAvatarHtml(t, agentSvg, "is-xs")}
                  <strong>${escapeHtml(t.display_name)}</strong>
                </span>
                <span class="nexus-pill-state ${badgeCls}">${escapeHtml(badgeText)}</span>
              </div>
              <div class="swarm-thread-meta">
                <span class="tag">${escapeHtml(t.agent_type)}</span>
                <span class="tag">${escapeHtml(t.model)}</span>
                ${t.reasoning_effort ? `<span class="tag">${escapeHtml(formatReasoningShort(t.reasoning_effort))}</span>` : ""}
              </div>
              <div class="swarm-thread-summary">${escapeHtml(t.summary)}</div>
              <div class="swarm-thread-foot">
                <span class="account-note">${escapeHtml(t.role || "群聊成员")}</span>
                <button class="swarm-pill-act" type="button" data-swarm-ping="${escapeHtml(tid)}">触发发言</button>
              </div>
            </div>
          `;
        })
        .join("")
    : `<div class="empty-state" style="padding:10px;">暂无群聊成员</div>`;

  const timelineHtml = ov.timeline.length
    ? ov.timeline
        .slice(0, large ? 10 : 6)
        .map(
          (item) => `
          <div class="swarm-timeline-row is-${escapeHtml(item.kind)}">
            <span class="swarm-timeline-time">${escapeHtml(item.time)}</span>
            <span class="swarm-timeline-dot"></span>
            <div class="swarm-timeline-body">
              <strong>${escapeHtml(item.sender)}</strong>
              <span>${escapeHtml(item.title)}</span>
              ${item.screenshotPath ? `<div class="account-note" style="font-family:var(--font-mono);">${escapeHtml(item.screenshotPath)}</div>` : ""}
            </div>
          </div>
        `
        )
        .join("")
    : `<div class="account-note" style="padding:6px 0;">暂无协作时间线动态</div>`;

  const goalBlock = `
    <div class="swarm-goal-card">
      <div class="swarm-goal-head">
        <span class="swarm-goal-kicker">群聊目标</span>
        <span class="tag">${escapeHtml(ov.dirLabel)}</span>
      </div>
      <div class="swarm-goal-title">${escapeHtml(ov.goalTitle)}</div>
      <div class="swarm-goal-line">${escapeHtml(ov.goalLine)}</div>
      <div class="swarm-goal-edit-row">
        <input class="input input-sm" type="text" data-swarm-goal-input value="${escapeHtml(room.goal || "")}" placeholder="设定群聊总目标..." />
        <button class="btn btn-sm" type="button" data-swarm-goal-save>保存</button>
      </div>
      <div class="swarm-ov-stats">
        <span class="tag">成员 ${ov.totalMembers}</span>
        <span class="tag">已连接 ${ov.connectedCount}</span>
        <span class="tag">消息 ${ov.totalMessages}</span>
        <span class="tag">接力 ${ov.relayEdges.length}</span>
      </div>
    </div>
  `;

  const topoBlock = `
    <div class="swarm-hive-topo-host" id="swarm-hive-topo-host" style="height:360px;min-height:320px;display:flex;flex-direction:column;"></div>
  `;

  return `
    <div class="swarm-drawer-stack">
      ${goalBlock}
      ${topoBlock}
      <div class="swarm-ov-section-title">分工线程</div>
      <div class="swarm-threads-grid">${threadsHtml}</div>
      <div class="swarm-ov-section-title">协作时间线</div>
      <div class="swarm-timeline">${timelineHtml}</div>
    </div>
  `;
}

export function renderSwarmWorkspace(
  paneEl,
  roomId,
  {
    renderSafeMarkdown,
    agentSvg,
    getProjectFolders = null,
    getAgentModelOptions = null,
    getAgentReasoningOptions = null,
    ensureAgentCatalog = null,
    isAgentCatalogLoaded = null,
    onRoomDeleted = null,
    onSwarm = null,
    onStateChange,
  } = {}
) {
  const room = (store.nexus.swarm_rooms || []).find((r) => r.id === roomId);
  if (!room) {
    paneEl.innerHTML = `<div class="empty-state">群聊不存在或已被删除，请在左侧点击「+」新建群聊。</div>`;
    return;
  }

  const chiefName = store.nexus.chief_name || "Stella";
  const chiefAvatar = store.nexus.chief_avatar || DEFAULT_CHIEF_AVATAR;
  const folders = typeof getProjectFolders === "function" ? getProjectFolders() || [] : [];
  const availableToAdd = enabledKnownAgents();

  const folderOptions = [
    ...(room.project_dir && !folders.some((f) => f.path === room.project_dir)
      ? [{ value: room.project_dir, label: room.project_dir, sub: "当前目录" }]
      : []),
    ...folders.map((f) => ({
      value: f.path || "",
      label: f.alias || f.name || f.path,
      sub: f.git_branch || f.path,
    })),
  ];
  if (!folderOptions.length) {
    folderOptions.push({ value: "", label: "默认工作区", sub: "" });
  }

  paneEl.innerHTML = `
    <div class="orch-shell">
      <div class="swarm-roster-bar">
        <div class="swarm-bar-top">
          <div class="swarm-roster-left">
            <strong style="font-size:13.5px;">${escapeHtml(room.title)}</strong>
            <div class="swarm-folder-wrap" title="各 Agent 独立上下文 · 共用同一项目文件夹">
              <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/></svg>
              <div id="swarm-folder-picker-host"></div>
            </div>
            <span class="tag">独立上下文</span>
          </div>

          <div class="orch-top-right">
            <label class="toggle-check" title="开启后当 Agent 在群内 @ 其他成员时，对方会自动主动接力回复">
              <input type="checkbox" id="swarm-relay-toggle" ${room.relay_enabled !== false ? "checked" : ""} />
              <span>主动接力</span>
            </label>
            <button class="btn btn-sm" type="button" id="swarm-toggle-drawer">${sharedUiState.swarmDrawerCollapsed ? "展开侧栏" : "收起侧栏"}</button>
          </div>
        </div>
      </div>

      <div class="nexus-layout">
        <section class="nexus-chat-col">
          <div class="nexus-feed" id="swarm-feed"></div>
          <div class="nexus-composer-wrap">
            <div class="swarm-mention-bar" id="swarm-mention-bar">
              <button class="swarm-mention-chip" type="button" data-mention="@all">@all 全员</button>
              ${(room.members || [])
                .map(
                  (m) =>
                    `<button class="swarm-mention-chip" type="button" data-mention="@${escapeHtml(m.display_name)}">@${escapeHtml(m.display_name)}</button>`
                )
                .join("")}
            </div>
            <div class="harness-composer-card">
              <textarea class="harness-textarea" id="swarm-input" rows="2" placeholder="在「${escapeHtml(room.title)}」发言，支持 @成员 或 @all"></textarea>
              <div class="harness-composer-foot">
                <span class="account-note">${room.relay_enabled !== false ? "各 Agent 上下文独立 · 仅共享项目文件夹 · 支持 @ 自动接力" : "各 Agent 上下文独立 · 已关闭自动接力"}</span>
                <button class="send-circle-btn" id="swarm-send-btn" title="发送到群聊">
                  <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2">
                    <line x1="22" y1="2" x2="11" y2="13" />
                    <polygon points="22 2 15 22 11 13 2 9 22 2" />
                  </svg>
                </button>
              </div>
            </div>
          </div>
        </section>

        <aside class="nexus-drawer ${sharedUiState.swarmDrawerCollapsed ? "is-collapsed" : ""}" id="swarm-drawer">
          <div class="nexus-drawer-tabs" id="swarm-drawer-tabs" style="grid-template-columns:repeat(3,1fr);">
            <button class="tab-btn ${sharedUiState.swarmDrawerTab === "overview" ? "is-active" : ""}" data-swarm-tab="overview">星图概览</button>
            <button class="tab-btn ${sharedUiState.swarmDrawerTab === "members" ? "is-active" : ""}" data-swarm-tab="members">成员</button>
            <button class="tab-btn ${sharedUiState.swarmDrawerTab === "settings" ? "is-active" : ""}" data-swarm-tab="settings">群聊设定</button>
          </div>
          <div class="nexus-drawer-body" id="swarm-drawer-body"></div>
        </aside>
      </div>
    </div>
  `;

  const feedEl = paneEl.querySelector("#swarm-feed");
  const inputEl = paneEl.querySelector("#swarm-input");
  const sendBtn = paneEl.querySelector("#swarm-send-btn");
  const swarmDrawerEl = paneEl.querySelector("#swarm-drawer");
  const swarmDrawerTabsEl = paneEl.querySelector("#swarm-drawer-tabs");
  const swarmDrawerBodyEl = paneEl.querySelector("#swarm-drawer-body");
  const toggleDrawerBtn = paneEl.querySelector("#swarm-toggle-drawer");

  const folderHost = paneEl.querySelector("#swarm-folder-picker-host");
  if (folderHost) {
    mountPopoverSelect(folderHost, {
      value: room.project_dir || folderOptions[0]?.value || "",
      compact: true,
      searchable: folderOptions.length > 5,
      dropDirection: "down",
      options: folderOptions,
      onChange: async (dir) => {
        applyNexusStateSnapshot(await api.swarmSetProjectDir(roomId, dir));
        onStateChange?.();
      },
    });
  }

  function paintSwarmDrawer() {
    const activeTab = ["overview", "members", "settings"].includes(sharedUiState.swarmDrawerTab)
      ? sharedUiState.swarmDrawerTab
      : "overview";
    for (const b of swarmDrawerTabsEl.querySelectorAll("[data-swarm-tab]")) {
      b.classList.toggle("is-active", b.dataset.swarmTab === activeTab);
    }

    if (paneEl.__swarmStarmapCtrl) {
      paneEl.__swarmStarmapCtrl.destroy?.();
      paneEl.__swarmStarmapCtrl = null;
    }

    if (activeTab === "overview") {
      swarmDrawerBodyEl.innerHTML = buildSwarmOverviewHtml(room, chiefName, {
        agentSvg,
      });
      const topoHost = swarmDrawerBodyEl.querySelector("#swarm-hive-topo-host");
      if (topoHost) {
        paneEl.__swarmStarmapCtrl = mountGalaxiaStarmap(topoHost, {
          level: "session",
          room,
          roomId: room.id,
          projectPath: room.project_dir || "",
          sessionTitle: room.goal || room.title || "",
          compact: true,
          exitLabel: "成员",
          enableEscape: false,
          avatar: agentSvg,
          markdown: renderSafeMarkdown,
          onExit: () => {
            sharedUiState.swarmDrawerTab = "members";
            paintSwarmDrawer();
          },
          onRoomUpdate: (next) => {
            if (!next?.id) return;
            const rooms = store.nexus.swarm_rooms || [];
            const idx = rooms.findIndex((r) => r.id === next.id);
            if (idx >= 0) rooms[idx] = { ...rooms[idx], ...next };
            else rooms.push(next);
            onStateChange?.();
          },
        });
      }
      return;
    }

    if (activeTab === "members") {
      let addSelectedAgent = availableToAdd[0]?.id || "";
      let addSelectedModel = "";
      let addSelectedAvatar = "";

      swarmDrawerBodyEl.innerHTML = `
        <div class="swarm-drawer-stack">
          ${(room.members || [])
            .map((m) => {
              const mid = memberKeyOf(m);
              return `
            <div class="swarm-member-card">
              <div class="swarm-member-card-head">
                <div class="swarm-member-card-id">
                  ${renderMemberAvatarHtml(m, agentSvg, "is-sm")}
                  <div style="min-width:0;">
                    <div style="display:flex;align-items:center;gap:5px;flex-wrap:wrap;">
                      <strong style="font-size:12.5px;">${escapeHtml(m.display_name)}</strong>
                      <span class="tag" style="font-size:10px;">${escapeHtml(m.agent_type)}</span>
                      <span class="swarm-state-dot ${m.status === "working" ? "is-working" : ""}"></span>
                      <span class="account-note">${m.status === "working" ? "发言中" : "等待中"}</span>
                    </div>
                    <div class="account-note" style="margin-top:2px;">${escapeHtml(m.role || "群聊成员")}</div>
                  </div>
                </div>
                <div style="display:flex;gap:4px;flex-shrink:0;">
                  <button class="btn btn-sm" type="button" data-swarm-edit="${escapeHtml(mid)}" title="编辑名称、职责与头像">编辑</button>
                  <button class="btn btn-sm" type="button" data-swarm-ping="${escapeHtml(mid)}" title="触发该成员基于当前共享目录主动发言">发言</button>
                  <button class="btn btn-sm btn-danger" type="button" data-swarm-remove="${escapeHtml(mid)}" title="移出群聊">移出</button>
                </div>
              </div>
              <div class="swarm-member-card-fields">
                <div class="swarm-field-row">
                  <span class="swarm-field-label">模型</span>
                  <div class="swarm-field-control" data-swarm-model-host="${escapeHtml(mid)}"></div>
                </div>
                <div class="swarm-field-row">
                  <span class="swarm-field-label">推理</span>
                  <div class="swarm-field-control" data-swarm-reasoning-host="${escapeHtml(mid)}"></div>
                </div>
              </div>
            </div>
          `;
            })
            .join("")}

          ${
            availableToAdd.length
              ? `
            <div class="swarm-add-member-card">
              <div style="display:flex;align-items:center;justify-content:space-between;">
                <div style="font-size:12px;font-weight:700;color:var(--ink);">+ 拉入新成员 <span class="account-note">（可重复添加同类型 Agent）</span></div>
                <button type="button" class="swarm-avatar-btn is-sm" id="swarm-add-avatar-btn" title="选择成员头像">
                  ${agentSvg ? agentSvg(addSelectedAgent) : "头像"}
                </button>
              </div>
              <div class="swarm-field-row">
                <span class="swarm-field-label">Agent</span>
                <div class="swarm-field-control" id="swarm-add-agent-host"></div>
              </div>
              <div class="swarm-field-row">
                <span class="swarm-field-label">名称</span>
                <input class="input input-sm swarm-field-control" id="swarm-add-name-input" type="text" placeholder="自定义名称（留空自动编号）" />
              </div>
              <div class="swarm-field-row">
                <span class="swarm-field-label">职责</span>
                <input class="input input-sm swarm-field-control" id="swarm-add-role-input" type="text" placeholder="自定义职责（如：代码审查 / 测试）" />
              </div>
              <div class="swarm-field-row">
                <span class="swarm-field-label">模型</span>
                <div class="swarm-field-control" id="swarm-add-model-host"></div>
              </div>
              <button class="btn btn-sm btn-primary" type="button" id="swarm-add-member-confirm">拉入群聊</button>
            </div>
          `
              : `<div class="account-note" style="text-align:center;padding:8px 0;">当前未启用任何 Agent 插件</div>`
          }
        </div>
      `;

      for (const mHost of swarmDrawerBodyEl.querySelectorAll("[data-swarm-model-host]")) {
        const memId = mHost.dataset.swarmModelHost;
        const member = (room.members || []).find((m) => memberKeyOf(m) === memId);
        if (!member) continue;
        const agentType = member.agent_type;
        const mountMemberPicker = (ensured = false) => {
          if (!mHost.isConnected) return;
          const modelOptions = getSwarmMemberModelOptions(agentType, getAgentModelOptions);
          const curVal = member.model || "";
          if (curVal && !modelOptions.some((o) => o.value === curVal)) {
            modelOptions.splice(1, 0, { value: curVal, label: curVal, sub: "已选" });
          }
          mountPopoverSelect(mHost, {
            value: curVal,
            placeholder: "默认模型",
            compact: true,
            searchable: true,
            dropDirection: "down",
            options: modelOptions,
            onChange: async (nextModel) => {
              applyNexusStateSnapshot(await api.swarmSetMemberModel(roomId, memId, nextModel || null));
              onStateChange?.();
            },
          });
          const loaded =
            typeof isAgentCatalogLoaded === "function"
              ? isAgentCatalogLoaded(agentType)
              : (getAgentModelOptions?.(agentType) || []).length > 0;
          if (!ensured && !loaded && typeof ensureAgentCatalog === "function") {
            ensureAgentCatalog(agentType).then(() => mountMemberPicker(true));
          }
        };
        mountMemberPicker();
      }

      for (const rHost of swarmDrawerBodyEl.querySelectorAll("[data-swarm-reasoning-host]")) {
        const memId = rHost.dataset.swarmReasoningHost;
        const member = (room.members || []).find((m) => memberKeyOf(m) === memId);
        if (!member) continue;
        const agentType = member.agent_type;
        const rOpts = getSwarmMemberReasoningOptions(
          agentType,
          typeof getAgentReasoningOptions === "function"
            ? (type) => getAgentReasoningOptions(type, member.model || null)
            : null
        );
        const curR = member.reasoning_effort || "";
        if (curR && !rOpts.some((o) => o.value === curR)) {
          rOpts.push({ value: curR, label: formatReasoningLabel(curR), sub: "当前" });
        }
        mountPopoverSelect(rHost, {
          value: curR,
          placeholder: "默认推理",
          compact: true,
          searchable: false,
          dropDirection: "down",
          options: rOpts,
          onChange: async (nextEffort) => {
            applyNexusStateSnapshot(
              await api.swarmSetMemberReasoning(roomId, memId, nextEffort || "")
            );
            onStateChange?.();
          },
        });
      }

      const addAgentHost = swarmDrawerBodyEl.querySelector("#swarm-add-agent-host");
      const addModelHost = swarmDrawerBodyEl.querySelector("#swarm-add-model-host");
      const addAvatarBtn = swarmDrawerBodyEl.querySelector("#swarm-add-avatar-btn");
      const paintAddAvatarBtn = () => {
        if (!addAvatarBtn) return;
        addAvatarBtn.innerHTML = renderMemberAvatarHtml(
          { agent_type: addSelectedAgent, avatar: addSelectedAvatar },
          agentSvg,
          "is-sm"
        );
      };
      addAvatarBtn?.addEventListener("click", () => {
        openAvatarPickerModal({
          currentAvatar: addSelectedAvatar,
          agentType: addSelectedAgent,
          agentSvg,
          onSelect: (nextAvatar) => {
            addSelectedAvatar = nextAvatar || "";
            paintAddAvatarBtn();
          },
        });
      });

      const mountAddModelPicker = (agentId, ensured = false, keepValue = false) => {
        if (!addModelHost) return;
        if (!keepValue) addSelectedModel = "";
        mountPopoverSelect(addModelHost, {
          value: addSelectedModel || "",
          placeholder: "默认模型",
          compact: true,
          searchable: true,
          dropDirection: "up",
          options: getSwarmMemberModelOptions(agentId, getAgentModelOptions),
          onChange: (val) => {
            addSelectedModel = val || "";
          },
        });
        const loaded =
          typeof isAgentCatalogLoaded === "function"
            ? isAgentCatalogLoaded(agentId)
            : (getAgentModelOptions?.(agentId) || []).length > 0;
        if (!ensured && !loaded && typeof ensureAgentCatalog === "function") {
          ensureAgentCatalog(agentId).then(() => mountAddModelPicker(agentId, true, true));
        }
      };

      if (addAgentHost && availableToAdd.length) {
        mountPopoverSelect(addAgentHost, {
          value: addSelectedAgent,
          compact: true,
          dropDirection: "up",
          options: availableToAdd.map((a) => ({
            value: a.id,
            label: a.label,
            iconHtml: agentSvg ? agentSvg(a.id) : "",
          })),
          onChange: (agentId) => {
            addSelectedAgent = agentId;
            paintAddAvatarBtn();
            mountAddModelPicker(agentId);
          },
        });
        mountAddModelPicker(addSelectedAgent);
      }

      swarmDrawerBodyEl
        .querySelector("#swarm-add-member-confirm")
        ?.addEventListener("click", async () => {
          if (!addSelectedAgent) return;
          const customName = swarmDrawerBodyEl.querySelector("#swarm-add-name-input")?.value?.trim() || null;
          const customRole = swarmDrawerBodyEl.querySelector("#swarm-add-role-input")?.value?.trim() || null;
          applyNexusStateSnapshot(
            await api.swarmAddMember(
              roomId,
              addSelectedAgent,
              customRole,
              addSelectedModel || null,
              customName,
              addSelectedAvatar || null
            )
          );
          onStateChange?.();
        });

      return;
    }

    swarmDrawerBodyEl.innerHTML = `
      <div class="swarm-drawer-stack">
        <div class="nexus-drawer-card">
          <div class="nexus-drawer-card-head">
            <strong>共用项目目录</strong>
            <span class="tag">独立上下文</span>
          </div>
          <div class="account-note" style="font-family:var(--font-mono);word-break:break-all;">${escapeHtml(room.project_dir || "默认工作区")}</div>
          <div id="swarm-settings-folder-host" style="margin-top:4px;"></div>
          <button class="btn btn-sm" type="button" id="swarm-browse-folder-btn" style="margin-top:6px;">浏览系统文件夹...</button>
        </div>

        <div class="nexus-drawer-card">
          <div class="nexus-drawer-card-head">
            <strong>群聊协作规则</strong>
          </div>
          <label class="toggle-check">
            <input type="checkbox" id="swarm-settings-relay" ${room.relay_enabled !== false ? "checked" : ""} />
            <span>开启主动 @ 接力回复</span>
          </label>
          <div class="account-note" style="margin-top:6px;line-height:1.5;">
            每位成员维护独立 Agent 会话与模型/推理配置，仅共享同一个项目目录。使用 <code>@all</code> 或 <code>@成员</code> 可精准触发响应。
          </div>
        </div>

        <div class="nexus-drawer-card swarm-drawer-actions">
          <button class="btn btn-sm btn-danger" type="button" id="swarm-settings-delete">删除当前群聊</button>
        </div>
      </div>
    `;

    const settingsFolderHost = swarmDrawerBodyEl.querySelector("#swarm-settings-folder-host");
    if (settingsFolderHost) {
      mountPopoverSelect(settingsFolderHost, {
        value: room.project_dir || folderOptions[0]?.value || "",
        compact: true,
        searchable: folderOptions.length > 5,
        dropDirection: "down",
        options: folderOptions,
        onChange: async (dir) => {
          applyNexusStateSnapshot(await api.swarmSetProjectDir(roomId, dir));
          onStateChange?.();
        },
      });
    }

    swarmDrawerBodyEl
      .querySelector("#swarm-browse-folder-btn")
      ?.addEventListener("click", async () => {
        const picked = await api.pickFolder(room.project_dir || null).catch(() => null);
        if (picked) {
          applyNexusStateSnapshot(await api.swarmSetProjectDir(roomId, picked));
          onStateChange?.();
        }
      });

    swarmDrawerBodyEl
      .querySelector("#swarm-settings-relay")
      ?.addEventListener("change", async (e) => {
        applyNexusStateSnapshot(await api.swarmToggleRelay(roomId, e.target.checked));
        onStateChange?.();
      });

    swarmDrawerBodyEl
      .querySelector("#swarm-settings-delete")
      ?.addEventListener("click", async () => {
        applyNexusStateSnapshot(await api.swarmDeleteRoom(roomId));
        onRoomDeleted?.(roomId);
        onStateChange?.();
      });
  }

  paintSwarmDrawer();

  swarmDrawerTabsEl.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-swarm-tab]");
    if (!btn) return;
    sharedUiState.swarmDrawerTab = btn.dataset.swarmTab;
    paintSwarmDrawer();
  });

  toggleDrawerBtn.addEventListener("click", () => {
    sharedUiState.swarmDrawerCollapsed = !sharedUiState.swarmDrawerCollapsed;
    swarmDrawerEl.classList.toggle("is-collapsed", sharedUiState.swarmDrawerCollapsed);
    toggleDrawerBtn.textContent = sharedUiState.swarmDrawerCollapsed ? "展开侧栏" : "收起侧栏";
  });

  function renderDelegateFeedHtml() {
    const feed = Array.isArray(store.nexus.delegateFeed) ? store.nexus.delegateFeed : [];
    if (!feed.length) return "";
    const rows = feed
      .map((d) => {
        const running = d.phase !== "end";
        const taskShort = String(d.task || "").slice(0, 80);
        const badge = running ? `<span class="tag">运行中</span>` : `<span class="tag">完成</span>`;
        const head = `<span class="orch-delegate-dot${running ? " is-run" : ""}"></span><span class="orch-delegate-agent">委派 → ${escapeHtml(d.agent)}</span><span class="orch-delegate-task">${escapeHtml(taskShort)}</span>${badge}`;
        const tailText = String(d.text || "").slice(-220);
        if (running) {
          return `<div class="orch-delegate-row is-run">${head}${
            tailText ? `<div class="orch-delegate-tail">${escapeHtml(tailText)}</div>` : ""
          }</div>`;
        }
        return `<details class="orch-delegate-row"><summary>${head}</summary>${
          tailText ? `<div class="orch-delegate-tail">${escapeHtml(tailText)}</div>` : ""
        }</details>`;
      })
      .join("");
    return `<div class="orch-delegate-card"><div class="orch-delegate-title">委派动态</div>${rows}</div>`;
  }

  let callsSignature;
  function paintSwarmFeed(onlyCalls = false) {
    const calls = swarmCalls(store.nexus.swarm_rooms, "swarm:" + roomId);
    const signature = JSON.stringify(calls.map(c => [c.id, c.updated_at_ms, (c.messages || []).length, c.hive.status, c.hive.active_agent, c.hive.turn, c.hive.steps]));
    if (onlyCalls === true && signature === callsSignature) return;
    callsSignature = signature;
    const msgs = [...(room.messages || []), ...calls.map(call => ({call, timestamp_ms:call.created_at_ms}))];
    if (calls.length) msgs.sort((a,b) => a.timestamp_ms - b.timestamp_ms);
    const curStreamMap = store.nexus.swarmStreaming?.[roomId] || {};
    const activeStreams = Object.entries(curStreamMap).filter(([, txt]) => Boolean(txt));
    const delegateHtml = renderDelegateFeedHtml();
    if (!msgs.length && !activeStreams.length) {
      feedEl.innerHTML = delegateHtml + `
        <div class="empty-state" style="margin:auto;max-width:480px;">
          群聊消息板已就绪！各成员保持独立对话上下文，共用项目目录 <code>${escapeHtml(room.project_dir || "默认工作区")}</code>。可在上方为每个 Agent 切换模型，或用 <strong>@all</strong> / <strong>@成员</strong> 发起协作。
        </div>
      `;
      return;
    }

    const renderedMsgs = msgs
      .map((m) => {
        if (m.call) return swarmResult(m.call, renderSafeMarkdown);
        if (m.sender_type === "user") {
          return `<div class="nexus-msg-row is-user"><div class="nexus-msg-user">${escapeHtml(m.content)}</div></div>`;
        }
        if (m.sender_type === "system") {
          return `<div class="swarm-sys-note">${escapeHtml(m.content)}</div>`;
        }
        const memberObj = m.member_id
          ? (room.members || []).find((x) => memberKeyOf(x) === m.member_id)
          : m.agent_type
          ? (room.members || []).find((x) => x.agent_type === m.agent_type && x.display_name === m.sender_name) ||
            (room.members || []).find((x) => x.agent_type === m.agent_type)
          : null;
        const avatarHtml =
          m.sender_type === "chief"
            ? `<img class="agent-avatar-img" src="${escapeHtml(chiefAvatar)}" alt="" />`
            : memberObj
            ? renderMemberAvatarHtml(memberObj, agentSvg, "is-xs")
            : agentSvg
            ? agentSvg(m.agent_type || m.sender_name)
            : "";
        const modelTag =
          m.sender_type === "chief"
            ? getGatewayModelDisplay(store.nexus.brain_model)
            : memberObj?.model || "";
        return `
          <div class="nexus-msg-row is-bot">
            <div class="nexus-msg-bot swarm-board-msg">
              <div class="nexus-bot-head">
                <span class="nexus-bot-badge">
                  ${avatarHtml}
                  <span>${escapeHtml(m.sender_name)}</span>
                  ${memberObj?.role ? `<span class="account-note">${escapeHtml(memberObj.role)}</span>` : ""}
                  ${modelTag ? `<span class="tag">${escapeHtml(modelTag)}</span>` : ""}
                  ${memberObj?.reasoning_effort ? `<span class="tag">${escapeHtml(formatReasoningShort(memberObj.reasoning_effort))}</span>` : ""}
                  ${m.proactive ? `<span class="tag is-proactive">主动发言</span>` : ""}
                </span>
                <span class="nexus-bot-time">${escapeHtml(formatTime(m.timestamp_ms))}</span>
              </div>
              <div class="md-body">${renderSafeMarkdown ? renderSafeMarkdown(m.content) : escapeHtml(m.content)}</div>
            </div>
          </div>
        `;
      })
      .join("");

    const streamHtml = activeStreams
      .map(([streamKey, text]) => {
        const memberObj =
          streamKey === "chief"
            ? null
            : (room.members || []).find((x) => memberKeyOf(x) === streamKey) ||
              (room.members || []).find((x) => x.agent_type === streamKey);
        const sAvatar =
          streamKey === "chief"
            ? `<img class="agent-avatar-img" src="${escapeHtml(chiefAvatar)}" alt="" />`
            : memberObj
            ? renderMemberAvatarHtml(memberObj, agentSvg, "is-xs")
            : agentSvg
            ? agentSvg(streamKey)
            : "";
        const sName =
          streamKey === "chief"
            ? chiefName
            : memberObj?.display_name || streamKey;
        return `
        <div class="nexus-msg-row is-bot">
          <div class="nexus-msg-bot is-streaming swarm-board-msg">
            <div class="nexus-bot-head">
              <span class="nexus-bot-badge">
                ${sAvatar}
                <span>${escapeHtml(sName)} 正在输入...</span>
              </span>
            </div>
            <div class="md-body">${renderSafeMarkdown ? renderSafeMarkdown(text) : escapeHtml(text)}</div>
          </div>
        </div>
      `;
      })
      .join("");

    const opened = new Map([...feedEl.querySelectorAll("[data-swarm-call]")].map(el =>
      [el.dataset.swarmCall, [...el.querySelectorAll("details")].map(d => d.open)]));
    feedEl.innerHTML = delegateHtml + renderedMsgs + streamHtml;
    for (const el of feedEl.querySelectorAll("[data-swarm-call]")) {
      const flags = opened.get(el.dataset.swarmCall);
      if (flags) el.querySelectorAll("details").forEach((d,i) => d.open = !!flags[i]);
    }
    feedEl.scrollTop = feedEl.scrollHeight;
  }

  paintSwarmFeed();
  paneEl.__orchPaintSwarmFeed = paintSwarmFeed;

  inputEl.addEventListener("input",()=>inputEl.setCustomValidity(""));
  async function postToSwarm(text) {
    if (sendBtn.disabled) return;
    const clean = String(text || "").trim();
    if (!clean) return;
    if (!gateway() && !clean.includes("@")) {
      inputEl.setCustomValidity("模型网关已停用，请先 @ 群成员发起对话。");
      inputEl.reportValidity();
      return;
    }
    sendBtn.disabled=true;
    try {
      const nextState=await api.swarmPostMessage(roomId,clean,buildLiveContextSnapshot());
      if (inputEl.value.trim()===clean) inputEl.value="";
      applyNexusStateSnapshot(nextState);
      onStateChange?.();
    } catch(e) {
      inputEl.setCustomValidity(String(e?.message||e));
      inputEl.reportValidity();
    } finally {
      sendBtn.disabled=false;
    }
  }

  paneEl.querySelector(".orch-shell").addEventListener("click", async (e) => {
    const saveGoalBtn = e.target.closest("[data-swarm-goal-save]");
    if (saveGoalBtn) {
      const card = saveGoalBtn.closest(".swarm-goal-card");
      const val = card?.querySelector("[data-swarm-goal-input]")?.value?.trim() || "";
      applyNexusStateSnapshot(await api.swarmSetGoal(roomId, val));
      onStateChange?.();
      return;
    }
    const editBtn = e.target.closest("[data-swarm-edit]");
    if (editBtn) {
      const targetId = editBtn.dataset.swarmEdit;
      const member = (room.members || []).find((m) => memberKeyOf(m) === targetId);
      if (member) {
        openMemberEditModal({
          roomId,
          member,
          agentSvg,
          onSaved: () => onStateChange?.(),
        });
      }
      return;
    }
    const pingBtn = e.target.closest("[data-swarm-ping]");
    if (pingBtn) {
      applyNexusStateSnapshot(
        await api.swarmProactivePing(roomId, pingBtn.dataset.swarmPing, buildLiveContextSnapshot())
      );
      onStateChange?.();
      return;
    }
    const rmBtn = e.target.closest("[data-swarm-remove]");
    if (rmBtn) {
      applyNexusStateSnapshot(await api.swarmRemoveMember(roomId, rmBtn.dataset.swarmRemove));
      onStateChange?.();
    }
  });

  paneEl.querySelector("#swarm-relay-toggle").addEventListener("change", async (e) => {
    applyNexusStateSnapshot(await api.swarmToggleRelay(roomId, e.target.checked));
    onStateChange?.();
  });

  paneEl.querySelector("#swarm-mention-bar").addEventListener("click", (e) => {
    const chip = e.target.closest("[data-mention]");
    if (!chip) return;
    const tag = `${chip.dataset.mention} `;
    const cur = inputEl.value;
    inputEl.value = cur && !cur.endsWith(" ") ? `${cur} ${tag}` : `${cur}${tag}`;
    inputEl.focus();
  });

  sendBtn.addEventListener("click", () => postToSwarm(inputEl.value));
  inputEl.addEventListener("keydown", (e) => {
    if (e.isComposing || e.keyCode === 229) return;
    if (e.repeat) return;
    if (isSendKey(e)) {
      e.preventDefault();
      postToSwarm(inputEl.value);
    }
  });
}
