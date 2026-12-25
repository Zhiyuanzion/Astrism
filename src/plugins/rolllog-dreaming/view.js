import { renderMemoryCloudSvg } from "../../scripts/memory-cloud.js";
import { mountPopoverSelect } from "../../scripts/popover-select.js";
import { escapeHtml, store } from "../../scripts/store.js";
import { BUILTIN_AGENT_KEYS } from "../agents/shared.js";

const CATEGORY_LABELS = {
  profile: "画像",
  preference: "偏好",
  constraint: "约束",
  project: "项目",
  timeline: "时间线",
  fact: "事实",
};

const LABEL_TO_CATEGORY = Object.fromEntries(
  Object.entries(CATEGORY_LABELS).map(([k, v]) => [v, k]),
);

const TEMPORAL_LABELS = {
  active: { text: "生效中", cls: "is-live" },
  planned: { text: "计划中", cls: "is-violet" },
  completed: { text: "已完成", cls: "is-muted" },
  expired: { text: "已过期", cls: "is-warn" },
};

const INJECTION_LABELS = {
  "hub-system-prompt": "中枢总控提示词",
  "swarm-context": "Swarm 协同上下文",
  "native-system-prompt": "原生 System Prompt",
  "prompt-context-prefix": "提示词前置块",
};

const MODE_LABELS = {
  "llm-synthesis": "LLM 异步合成",
  "local-heuristic": "本地启发归纳",
  "legacy-import": "旧记忆导入",
};

const INTERVAL_PRESETS = [
  { min: 0, label: "手动" },
  { min: 15, label: "15m" },
  { min: 30, label: "30m" },
  { min: 60, label: "1h" },
  { min: 180, label: "3h" },
];

function formatAge(ms) {
  const n = Number(ms || 0);
  if (!n) return "尚未做梦";
  const diff = Math.max(0, Math.floor((Date.now() - n) / 60000));
  if (diff < 1) return "刚刚";
  if (diff < 60) return `${diff} 分钟前`;
  const h = Math.floor(diff / 60);
  if (h < 24) return `${h} 小时前`;
  return `${Math.floor(h / 24)} 天前`;
}

function formatClock(ms) {
  const n = Number(ms || 0);
  if (!n) return "--";
  return new Date(n).toLocaleString("zh-CN", {
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12: false,
  });
}

function errMsg(err) {
  return String(err?.message || err || "未知错误").slice(0, 260);
}

function toBool(v, fallback = true) {
  if (typeof v === "boolean") return v;
  const s = String(v ?? "").trim().toLowerCase();
  if (["true", "1", "yes", "on"].includes(s)) return true;
  if (["false", "0", "no", "off"].includes(s)) return false;
  return fallback;
}

export function createState() {
  return {
    loaded: false,
    dreaming: false,
    busy: false,
    tab: "memory", // "memory" | "agents" | "runs"
    categoryFilter: "all",
    scopeFilter: "all", // "all" | "global" | "scoped"
    showExpired: false,
    selectedItemId: "",
    statusText: "",
    statusError: false,
    previewTarget: "",
    previewData: null,
    confirmReset: false,
    summaryDraft: null,
    budgetDraft: null,
    data: {
      enabled: true,
      takeover_nexus: true,
      unified_memory: true,
      default_for_custom: false,
      settings: {
        takeover_nexus: "true",
        unified_memory: "true",
        synthesis_model: "",
        auto_dream_minutes: 30,
        scan_agent_logs: "true",
        max_prompt_chars: 3200,
        default_for_custom: "false",
      },
      apply_agents: {},
      source_agents: {},
      agents_catalog: [],
      summary_md: "",
      cross_agent_brief: "",
      agent_signals: [],
      items: [],
      runs: [],
      last_dream_at_ms: 0,
      last_source_watermark_ms: 0,
      stats: {
        total_items: 0,
        pinned_items: 0,
        unified_items: 0,
        active_items: 0,
        expired_items: 0,
        applied_agent_count: 0,
        source_agent_count: 0,
        total_agent_count: 0,
        legacy_memory_count: 0,
      },
    },
  };
}

export function initDreamingView(ctx, state) {
  const root = ctx.root;
  root.innerHTML = `
    <div class="view-header">
      <div class="view-title-group">
        <span class="view-title">RollLog-Dreaming</span>
        <span class="rld-pill is-violet" data-rld-takeover-badge>已接管中枢记忆</span>
        <span class="rld-pill is-blue" data-rld-unified-badge>跨 Agent 统一记忆</span>
      </div>
      <div class="rld-header-actions">
        <button class="btn btn-sm btn-primary" type="button" data-rld-action="dream">立即做梦</button>
        <button class="btn btn-sm" type="button" data-rld-action="copy-unified">复制统一记忆</button>
        <button class="btn btn-sm" type="button" data-rld-action="import-legacy">导入旧记忆</button>
        <button class="btn btn-sm" type="button" data-rld-action="preview-nexus">预览注入</button>
      </div>
    </div>
    <div class="rld-kpi-strip" data-rld-kpis></div>
    <div class="rld-tuning-bar" data-rld-tuning></div>
    <div class="rld-toolbar">
      <div class="tab-group" role="tablist">
        <button class="tab-btn is-active" type="button" role="tab" data-rld-tab="memory">云图 &amp; 记忆摘要</button>
        <button class="tab-btn" type="button" role="tab" data-rld-tab="agents">统一记忆 &amp; Agent 开关</button>
        <button class="tab-btn" type="button" role="tab" data-rld-tab="runs">做梦日志</button>
      </div>
      <div class="rld-status-msg" data-rld-status role="status"></div>
    </div>
    <div class="rld-body" data-rld-body></div>
  `;

  const takeoverBadgeEl = root.querySelector("[data-rld-takeover-badge]");
  const unifiedBadgeEl = root.querySelector("[data-rld-unified-badge]");
  const dreamBtn = root.querySelector('[data-rld-action="dream"]');
  const kpisEl = root.querySelector("[data-rld-kpis]");
  const tuningEl = root.querySelector("[data-rld-tuning]");
  const statusEl = root.querySelector("[data-rld-status]");
  const bodyEl = root.querySelector("[data-rld-body]");

  function setStatus(text, isErr = false) {
    state.statusText = text;
    state.statusError = isErr;
    statusEl.textContent = text;
    statusEl.classList.toggle("is-err", isErr);
  }

  function buildGatewayModelOptions(currentValue = "") {
    const gw = ctx.services.get("modelGateway");
    const models = Array.isArray(gw?.models) ? gw.models : [];
    const brain = String(store.nexus?.brain_model || "").trim();
    const opts = [
      {
        value: "",
        label: "跟随中枢主脑模型",
        sub: brain || "默认",
      },
    ];
    for (const m of models) {
      const id = String(m?.id || "").trim();
      if (!id || opts.some((o) => o.value === id)) continue;
      opts.push({
        value: id,
        label: String(m.display_name || id),
        sub: String(m.owned_by || gw?.name || ""),
      });
    }
    const cur = String(currentValue || "").trim();
    if (cur && !opts.some((o) => o.value === cur)) {
      opts.splice(1, 0, { value: cur, label: cur, sub: "当前已选" });
    }
    return opts;
  }

  function ensureGatewayModelsLoaded() {
    const gw = ctx.services.get("modelGateway");
    if (gw && (!gw.models || !gw.models.length) && typeof gw.loadModels === "function") {
      void gw
        .loadModels()
        .then(() => {
          if (!ctx.signal.aborted) renderTuningBar();
        })
        .catch(() => {});
    }
  }

  function applySnapshot(next) {
    if (!next || typeof next !== "object") return;
    state.data = {
      ...state.data,
      ...next,
      settings: { ...state.data.settings, ...(next.settings || {}) },
      stats: { ...state.data.stats, ...(next.stats || {}) },
      items: Array.isArray(next.items) ? next.items : [],
      runs: Array.isArray(next.runs) ? next.runs : [],
      agent_signals: Array.isArray(next.agent_signals) ? next.agent_signals : [],
      agents_catalog: Array.isArray(next.agents_catalog) ? next.agents_catalog : [],
      apply_agents: next.apply_agents && typeof next.apply_agents === "object" ? next.apply_agents : {},
      source_agents: next.source_agents && typeof next.source_agents === "object" ? next.source_agents : {},
    };
    state.loaded = true;
    state.summaryDraft = null;
    state.budgetDraft = null;

    const stats = state.data.stats;
    const totalTargets = stats.total_agent_count || state.data.agents_catalog.length;
    const applied = stats.applied_agent_count ?? state.data.agents_catalog.filter((a) => a.enabled).length;
    ctx.metric("记忆", `${stats.active_items} 条 · ${applied}/${totalTargets}`);
    ctx.status(
      state.data.takeover_nexus ? "active" : "online",
      `${state.data.takeover_nexus ? "已接管中枢" : "未接管中枢"} · ${state.data.unified_memory ? "跨 Agent 统一" : "按 Agent 隔离"} · ${applied}/${totalTargets} 目标`,
    );
    ctx.changed();
    render();
  }

  async function refresh() {
    ensureGatewayModelsLoaded();
    const snapshot = await ctx.call("state");
    applySnapshot(snapshot);
    return snapshot;
  }

  async function runDreamNow({ force = true, prefer_llm = true } = {}) {
    if (state.dreaming) return;
    state.dreaming = true;
    setStatus("正在扫描中枢对话、Swarm 与各 Agent RollLog 并巩固跨 Agent 记忆…");
    renderHeaderAndKpis();
    try {
      const next = await ctx.call("dreamNow", { force, prefer_llm });
      applySnapshot(next);
      const latest = state.data.runs[0];
      const modeText = latest ? MODE_LABELS[latest.mode] || latest.mode : "完成";
      setStatus(`做梦巩固完成（${modeText}）：${latest?.note || "活体记忆已更新"}`);
    } catch (err) {
      setStatus(`做梦失败：${errMsg(err)}`, true);
    } finally {
      state.dreaming = false;
      renderHeaderAndKpis();
    }
  }

  async function openPreview(target) {
    state.previewTarget = target || "nexus";
    setStatus(`正在生成 ${state.previewTarget} 的注入预览…`);
    try {
      state.previewData = await ctx.call("previewPrompt", { target: state.previewTarget });
      setStatus(`已生成 ${state.previewData.canonical_target} 注入预览（${state.previewData.chars} 字符）`);
      renderBody();
    } catch (err) {
      setStatus(`预览失败：${errMsg(err)}`, true);
    }
  }

  async function updateTuning(patch, label) {
    if (state.busy) return;
    state.busy = true;
    try {
      const next = await ctx.call("setTuning", patch);
      applySnapshot(next);
      if (state.previewTarget) {
        state.previewData = await ctx.call("previewPrompt", { target: state.previewTarget }).catch(() => null);
        renderBody();
      }
      setStatus(label || "参数已更新并保存");
    } catch (err) {
      setStatus(`保存失败：${errMsg(err)}`, true);
    } finally {
      state.busy = false;
    }
  }

  async function updatePolicies(patch, label) {
    if (state.busy) return;
    state.busy = true;
    try {
      const next = await ctx.call("setAgentPolicies", patch);
      applySnapshot(next);
      if (state.previewTarget) {
        state.previewData = await ctx.call("previewPrompt", { target: state.previewTarget }).catch(() => null);
        renderBody();
      }
      setStatus(label || "应用策略已更新");
    } catch (err) {
      setStatus(`策略更新失败：${errMsg(err)}`, true);
    } finally {
      state.busy = false;
    }
  }

  function openFullscreenCloudModal() {
    const existing = document.getElementById("rld-cloud-modal");
    if (existing) existing.remove();
    const items = (state.data.items || []).filter((it) => state.showExpired || it.temporal_state !== "expired");
    const cloudInputs = items.map((it) => ({
      id: it.id,
      tag: CATEGORY_LABELS[it.category] || it.category || "事实",
      content: it.content,
      pinned: Boolean(it.pinned),
    }));

    const backdrop = document.createElement("div");
    backdrop.id = "rld-cloud-modal";
    backdrop.className = "hub-modal-backdrop";
    backdrop.innerHTML = `
      <div class="hub-modal" style="width:min(820px, 94vw);max-width:94vw;">
        <div class="hub-modal-head">
          <h4>RollLog-Dreaming 跨 Agent 知识云图</h4>
          <button class="icon-mini-btn" type="button" data-rld-modal-close>✕</button>
        </div>
        <div class="mem-cloud-modal-stage" data-rld-modal-stage></div>
        <div class="account-note" data-rld-modal-info>点击标签中心聚焦分类，或点击任意记忆圆点查看完整条目</div>
      </div>
    `;
    document.body.appendChild(backdrop);

    const stage = backdrop.querySelector("[data-rld-modal-stage]");
    const info = backdrop.querySelector("[data-rld-modal-info]");
    let selTag = "";
    let selId = state.selectedItemId;

    const paint = () => {
      stage.innerHTML = renderMemoryCloudSvg(cloudInputs, {
        selectedTag: selTag,
        selectedId: selId,
        width: 740,
        height: 380,
      });
    };
    paint();

    stage.addEventListener("click", (e) => {
      const tagNode = e.target.closest("[data-cloud-tag]");
      if (tagNode) {
        selTag = selTag === tagNode.dataset.cloudTag ? "" : tagNode.dataset.cloudTag;
        selId = "";
        info.textContent = selTag ? `已聚焦分类：${selTag}` : "显示全部分类节点";
        paint();
        return;
      }
      const leaf = e.target.closest("[data-cloud-mem]");
      if (leaf) {
        const hit = items.find((x) => x.id === leaf.dataset.cloudMem);
        selId = hit?.id || "";
        if (hit) {
          const scopeLabel = !hit.scope || hit.scope === "global" ? "跨 Agent 统一" : `专属:${hit.scope}`;
          info.textContent = `[${CATEGORY_LABELS[hit.category] || hit.category} · ${scopeLabel}] ${hit.content}`;
        }
        paint();
      }
    });

    const close = () => backdrop.remove();
    backdrop.querySelector("[data-rld-modal-close]").addEventListener("click", close);
    backdrop.addEventListener("click", (e) => {
      if (e.target === backdrop) close();
    });
    ctx.onDispose(close);
  }

  function renderHeaderAndKpis() {
    const d = state.data;
    const stats = d.stats || {};
    const totalTargets = stats.total_agent_count || d.agents_catalog.length;
    const applied = stats.applied_agent_count ?? d.agents_catalog.filter((a) => a.enabled).length;
    const sourcesCount = stats.source_agent_count ?? d.agents_catalog.filter((a) => a.source_enabled !== false).length;
    const latestRun = d.runs[0] || null;

    takeoverBadgeEl.textContent = d.takeover_nexus ? "已接管中枢记忆" : "原生记忆模式";
    takeoverBadgeEl.className = `rld-pill ${d.takeover_nexus ? "is-violet" : "is-muted"}`;

    unifiedBadgeEl.textContent = d.unified_memory ? "跨 Agent 统一记忆" : "按 Agent 隔离";
    unifiedBadgeEl.className = `rld-pill ${d.unified_memory ? "is-blue" : "is-warn"}`;

    dreamBtn.disabled = state.dreaming;
    dreamBtn.textContent = state.dreaming ? "做梦巩固中…" : "立即做梦";

    kpisEl.innerHTML = `
      <div class="rld-kpi-card">
        <div class="rld-kpi-top"><span class="rld-kpi-label">活体记忆</span><span class="rld-pill is-live">${stats.pinned_items || 0} 置顶</span></div>
        <div class="rld-kpi-value">${stats.active_items || 0} <span class="rld-panel-sub">/ 共 ${stats.total_items || 0} 条</span></div>
        <div class="rld-kpi-sub">跨 Agent 统一 ${stats.unified_items ?? stats.active_items ?? 0} 条 · 已过期 ${stats.expired_items || 0} 条</div>
      </div>
      <div class="rld-kpi-card">
        <div class="rld-kpi-top">
          <span class="rld-kpi-label">跨 Agent 统一记忆</span>
          <button
            type="button"
            class="rld-switch"
            role="switch"
            aria-label="跨 Agent 统一记忆"
            aria-checked="${d.unified_memory ? "true" : "false"}"
            data-rld-toggle-unified
          ></button>
        </div>
        <div class="rld-kpi-value">${d.unified_memory ? "已开启统一共享" : "按 Agent 隔离"}</div>
        <div class="rld-kpi-sub">采集源 ${sourcesCount}/${totalTargets} · 注入目标 ${applied}/${totalTargets}</div>
      </div>
      <div class="rld-kpi-card">
        <div class="rld-kpi-top"><span class="rld-kpi-label">最近做梦</span><span class="rld-pill is-muted">${escapeHtml(latestRun ? MODE_LABELS[latestRun.mode] || latestRun.mode : "待运行")}</span></div>
        <div class="rld-kpi-value">${escapeHtml(formatAge(d.last_dream_at_ms))}</div>
        <div class="rld-kpi-sub">${escapeHtml(latestRun ? `RollLog ${latestRun.scanned_rollout_sessions} 会话 · 中枢 ${latestRun.scanned_nexus_msgs} 条` : "点击「立即做梦」启动首次巩固")}</div>
      </div>
      <div class="rld-kpi-card">
        <div class="rld-kpi-top">
          <span class="rld-kpi-label">接管中枢记忆</span>
          <button
            type="button"
            class="rld-switch"
            role="switch"
            aria-label="接管中枢记忆"
            aria-checked="${d.takeover_nexus ? "true" : "false"}"
            data-rld-toggle-takeover
          ></button>
        </div>
        <div class="rld-kpi-value">${d.takeover_nexus ? "接管中" : "已暂停接管"}</div>
        <div class="rld-kpi-sub">${d.takeover_nexus ? "同步总控提示词与 MEMORY.md" : "中枢回退至原生静态记忆列表"}</div>
      </div>
    `;
  }

  function renderTuningBar() {
    const d = state.data;
    const s = d.settings || {};
    const curModel = String(s.synthesis_model ?? "");
    const curMinutes = Number(s.auto_dream_minutes ?? 30);
    const curBudget = Number(state.budgetDraft ?? s.max_prompt_chars ?? 3200);
    const scanLogs = toBool(s.scan_agent_logs, true);

    tuningEl.innerHTML = `
      <div class="rld-tune-group">
        <div class="rld-tune-head">
          <span>合成模型（复用网关模型选择器）</span>
          <span class="rld-tune-val">${curModel ? "指定" : "跟随主脑"}</span>
        </div>
        <div class="rld-tune-model-host" data-rld-model-picker></div>
      </div>

      <div class="rld-tune-group">
        <div class="rld-tune-head">
          <span>自动做梦间隔</span>
          <span class="rld-tune-val">${curMinutes === 0 ? "仅手动" : `${curMinutes} 分钟`}</span>
        </div>
        <div class="rld-tune-presets">
          ${INTERVAL_PRESETS.map(
            (p) =>
              `<button class="rld-mini-pill ${curMinutes === p.min ? "is-active" : ""}" type="button" data-rld-interval="${p.min}">${p.label}</button>`,
          ).join("")}
        </div>
      </div>

      <div class="rld-tune-group">
        <div class="rld-tune-head">
          <span>注入字符预算</span>
          <span class="rld-tune-val" data-rld-budget-label>${curBudget} 字</span>
        </div>
        <input
          class="rld-range"
          type="range"
          min="400"
          max="12000"
          step="200"
          value="${Math.min(12000, Math.max(400, curBudget))}"
          aria-label="注入字符预算"
          data-rld-budget-range
        />
      </div>

      <div class="rld-tune-switches">
        <label class="rld-switch-item">
          <button
            type="button"
            class="rld-switch"
            role="switch"
            aria-label="扫描本地 Agent RollLog"
            aria-checked="${scanLogs ? "true" : "false"}"
            data-rld-toggle-scan
          ></button>
          <span>扫描 RollLog</span>
        </label>
        <button class="btn btn-sm" type="button" data-rld-action="settings" title="打开插件设置">更多设置</button>
      </div>
    `;

    const modelHost = tuningEl.querySelector("[data-rld-model-picker]");
    if (modelHost) {
      mountPopoverSelect(modelHost, {
        value: curModel,
        options: buildGatewayModelOptions(curModel),
        placeholder: "跟随中枢主脑模型",
        searchable: true,
        compact: true,
        dropDirection: "down",
        onChange: (val) => {
          void updateTuning(
            { synthesis_model: val },
            val ? `合成模型已切换为 ${val}` : "合成模型已设为跟随中枢主脑",
          );
        },
      });
    }
  }

  function renderPreviewPanel() {
    if (!state.previewData) return "";
    const p = state.previewData;
    const modeLabel = INJECTION_LABELS[p.injection_mode] || p.injection_mode;
    return `
      <div class="rld-preview-box" data-rld-preview-box>
        <div class="rld-panel-head">
          <div>
            <span class="rld-panel-title">注入上下文预览 · ${escapeHtml(p.canonical_target)}</span>
            <span class="rld-pill ${p.enabled ? "is-live" : "is-warn"}" style="margin-left:6px;">${p.enabled ? "已启用注入" : "当前目标已关闭"}</span>
            <span class="rld-pill is-blue" style="margin-left:4px;">${state.data.unified_memory ? "统一记忆" : "隔离记忆"}</span>
            <span class="rld-pill is-muted" style="margin-left:4px;">${escapeHtml(modeLabel)} · ${p.chars} 字符</span>
          </div>
          <div style="display:flex;gap:6px;">
            ${p.prompt ? `<button class="btn btn-sm" type="button" data-rld-copy-preview>复制注入块</button>` : ""}
            <button class="btn btn-sm" type="button" data-rld-close-preview>关闭</button>
          </div>
        </div>
        <pre class="rld-preview-code">${escapeHtml(
          p.prompt || (p.enabled ? "（当前没有可注入的活跃记忆内容，请先写入条目或执行一次做梦巩固）" : "（该目标已关闭 RollLog-Dreaming 记忆注入）"),
        )}</pre>
      </div>
    `;
  }

  function renderMemoryTab() {
    const d = state.data;
    const items = d.items || [];
    const filtered = items.filter((it) => {
      if (!state.showExpired && it.temporal_state === "expired") return false;
      if (state.categoryFilter !== "all" && it.category !== state.categoryFilter) return false;
      const scope = it.scope || "global";
      if (state.scopeFilter === "global" && scope !== "global") return false;
      if (state.scopeFilter === "scoped" && scope === "global") return false;
      return true;
    });
    const cloudInputs = items
      .filter((it) => state.showExpired || it.temporal_state !== "expired")
      .map((it) => ({
        id: it.id,
        tag: CATEGORY_LABELS[it.category] || it.category || "事实",
        content: it.content,
        pinned: Boolean(it.pinned),
      }));
    const selectedCloudTag = state.categoryFilter !== "all" ? CATEGORY_LABELS[state.categoryFilter] || "" : "";
    const selectedItem = state.selectedItemId ? items.find((x) => x.id === state.selectedItemId) : null;
    const summaryVal = state.summaryDraft !== null ? state.summaryDraft : d.summary_md || "";
    const budget = Math.max(400, Number(d.settings?.max_prompt_chars) || 3200);
    const budgetPct = Math.min(100, Math.round((summaryVal.length / budget) * 100));
    const scopeOptions = [
      { value: "global", label: "跨 Agent 统一" },
      ...(d.agents_catalog || [])
        .filter((a) => a.kind !== "hub")
        .map((a) => ({ value: a.key, label: `仅 ${a.label}` })),
    ];

    return `
      ${renderPreviewPanel()}
      <div class="rld-split">
        <div class="rld-col rld-col-left">
          <div class="rld-panel">
            <div class="rld-panel-head">
              <div>
                <div class="rld-panel-title">长期记忆知识云图</div>
                <div class="rld-panel-sub">点击分类节点筛选条目，点击记忆圆点查看详情</div>
              </div>
              <div style="display:flex;gap:6px;">
                ${state.categoryFilter !== "all" ? `<button class="btn btn-sm" type="button" data-rld-cat="all">显示全部</button>` : ""}
                <button class="btn btn-sm" type="button" data-rld-cloud-expand>放大云图</button>
              </div>
            </div>
            <div class="rld-cloud-box">
              ${renderMemoryCloudSvg(cloudInputs, {
                selectedTag: selectedCloudTag,
                selectedId: state.selectedItemId,
                width: 460,
                height: 228,
              })}
            </div>
            ${
              selectedItem
                ? `<div class="rld-cloud-selected">
                    <strong>[${escapeHtml(CATEGORY_LABELS[selectedItem.category] || selectedItem.category)} · ${
                      !selectedItem.scope || selectedItem.scope === "global" ? "跨 Agent 统一" : `专属:${escapeHtml(selectedItem.scope)}`
                    }]</strong> ${escapeHtml(selectedItem.content)}
                  </div>`
                : ""
            }
          </div>

          <div class="rld-panel rld-panel-summary">
            <div class="rld-panel-head">
              <div>
                <div class="rld-panel-title">活体记忆摘要（Memory Summary）</div>
                <div class="rld-panel-sub">每次 Dream 综合多源 RollLog 重写画像，可随时手动修订并同步 MEMORY.md</div>
              </div>
              <button class="btn btn-sm btn-primary" type="button" data-rld-save-summary>保存摘要</button>
            </div>
            <textarea
              class="input rld-summary-editor"
              data-rld-summary-input
              placeholder="尚未生成活体摘要。可点击「立即做梦」自动合成，或直接在此编辑用户画像、约束与项目上下文…"
            >${escapeHtml(summaryVal)}</textarea>
            <div class="rld-budget-bar">
              <div class="rld-budget-fill ${budgetPct > 85 ? "is-warn" : ""}" style="width:${budgetPct}%"></div>
            </div>
            <div class="rld-panel-head">
              <span class="rld-panel-sub">摘要长度：${summaryVal.length} / 单次注入预算 ${budget} 字符（${budgetPct}%）</span>
              <span class="rld-panel-sub">${d.takeover_nexus ? "保存后自动同步中枢 MEMORY.md" : "未接管中枢，仅保存于插件"}</span>
            </div>
          </div>
        </div>

        <div class="rld-col rld-col-right">
          <div class="rld-col-right-inner">
          ${
            d.unified_memory && (d.cross_agent_brief?.trim() || (d.agent_signals || []).length)
              ? `<div class="rld-unified-brief">
                  <div class="rld-panel-head">
                    <span class="rld-panel-title">跨 Agent 统一交接上下文（自动融合各 Agent RollLog）</span>
                    <span class="rld-pill is-blue">${(d.agent_signals || []).length} 个活跃来源</span>
                  </div>
                  ${
                    d.cross_agent_brief?.trim()
                      ? `<div class="rld-unified-brief-body">${escapeHtml(d.cross_agent_brief.trim())}</div>`
                      : ""
                  }
                  ${
                    (d.agent_signals || []).length
                      ? `<div class="rld-signal-row">
                          ${d.agent_signals
                            .map(
                              (sig) =>
                                `<span class="rld-src-tag" title="${escapeHtml(sig.latest_cwd || sig.latest_title)}">${escapeHtml(sig.agent)} · ${sig.session_count} 会话</span>`,
                            )
                            .join("")}
                        </div>`
                      : ""
                  }
                </div>`
              : ""
          }

          <div class="rld-panel rld-panel-items">
            <div class="rld-panel-head">
              <div>
                <div class="rld-panel-title">结构化记忆条目（${filtered.length}）</div>
                <div class="rld-panel-sub">置顶条目受保护不被裁剪；「跨 Agent 统一」条目将共享给全部已开启 Agent</div>
              </div>
              <label class="toggle-check" style="font-size:11.5px;">
                <input type="checkbox" data-rld-show-expired ${state.showExpired ? "checked" : ""} />
                <span>显示已过期</span>
              </label>
            </div>

            <div class="rld-chip-bar">
              ${[
                ["all", "全部作用域"],
                ["global", "跨 Agent 统一"],
                ["scoped", "单 Agent 专属"],
              ]
                .map(
                  ([k, label]) =>
                    `<button class="rld-chip ${state.scopeFilter === k ? "is-active" : ""}" type="button" data-rld-scope-filter="${k}">${label}</button>`,
                )
                .join("")}
            </div>

            <div class="rld-chip-bar">
              ${[["all", "全部分类"], ...Object.entries(CATEGORY_LABELS)]
                .map(
                  ([k, label]) =>
                    `<button class="rld-chip ${state.categoryFilter === k ? "is-active" : ""}" type="button" data-rld-cat="${k}">${label}</button>`,
                )
                .join("")}
            </div>

            <form class="rld-add-form" data-rld-add-form>
              <div class="rld-add-row">
                <select class="input" name="category" aria-label="记忆分类">
                  ${Object.entries(CATEGORY_LABELS)
                    .map(([k, label]) => `<option value="${k}">${label}</option>`)
                    .join("")}
                </select>
                <select class="input" name="scope" aria-label="记忆作用域">
                  ${scopeOptions
                    .map((opt) => `<option value="${escapeHtml(opt.value)}">${escapeHtml(opt.label)}</option>`)
                    .join("")}
                </select>
                <select class="input" name="temporal_state" aria-label="时效状态">
                  <option value="active">生效中</option>
                  <option value="planned">计划中</option>
                  <option value="completed">已完成</option>
                </select>
                <label class="toggle-check" style="font-size:12px;">
                  <input type="checkbox" name="pinned" checked />
                  <span>置顶</span>
                </label>
              </div>
              <textarea class="input" name="content" rows="2" placeholder="写入一条长期记忆（跨 Agent 统一共享或单 Agent 专属规则）…" required></textarea>
              <div style="display:flex;justify-content:flex-end;">
                <button class="btn btn-sm btn-primary" type="submit">写入记忆条目</button>
              </div>
            </form>

            <div class="rld-item-list">
              ${
                filtered.length
                  ? filtered
                      .map((it) => {
                        const temp = TEMPORAL_LABELS[it.temporal_state] || TEMPORAL_LABELS.active;
                        const catLabel = CATEGORY_LABELS[it.category] || it.category || "事实";
                        const scope = it.scope || "global";
                        const isGlobal = scope === "global";
                        return `
                          <article class="rld-item-card ${it.pinned ? "is-pinned" : ""} ${it.temporal_state === "expired" ? "is-expired" : ""}" data-rld-item="${escapeHtml(it.id)}">
                            <div class="rld-item-head">
                              <div class="rld-item-badges">
                                <span class="rld-pill ${isGlobal ? "is-blue" : "is-warn"}">${isGlobal ? "跨 Agent 统一" : `专属: ${escapeHtml(scope)}`}</span>
                                <span class="rld-pill is-violet">${escapeHtml(catLabel)}</span>
                                <span class="rld-pill ${temp.cls}">${escapeHtml(temp.text)}</span>
                                ${it.pinned ? `<span class="rld-pill is-live">置顶</span>` : ""}
                              </div>
                              <span class="rld-panel-sub">${escapeHtml(formatAge(it.updated_at_ms || it.created_at_ms))}</span>
                            </div>
                            <div class="rld-item-content">${escapeHtml(it.content)}</div>
                            <div class="rld-item-foot">
                              <div class="rld-sources">
                                <span>来源：</span>
                                ${(it.sources && it.sources.length ? it.sources : ["manual"])
                                  .map((s) => `<span class="rld-src-tag">${escapeHtml(s)}</span>`)
                                  .join("")}
                              </div>
                              <div class="rld-item-actions">
                                <button class="btn btn-sm" type="button" data-rld-toggle-scope="${escapeHtml(it.id)}">${isGlobal ? "设为专属" : "升为统一"}</button>
                                <button class="btn btn-sm ${it.pinned ? "btn-primary" : ""}" type="button" data-rld-pin="${escapeHtml(it.id)}">${it.pinned ? "取消置顶" : "置顶"}</button>
                                <button class="btn btn-sm" type="button" data-rld-cycle-temporal="${escapeHtml(it.id)}">切状态</button>
                                <button class="btn btn-sm btn-danger" type="button" data-rld-del="${escapeHtml(it.id)}">删除</button>
                              </div>
                            </div>
                          </article>
                        `;
                      })
                      .join("")
                  : `<div class="empty-state">当前筛选条件下暂无记忆条目。</div>`
              }
            </div>
          </div>
          </div>
        </div>
      </div>
    `;
  }

  function renderAgentCard(agent) {
    const modeLabel = INJECTION_LABELS[agent.injection_mode] || agent.injection_mode;
    const sourceOn = agent.source_enabled !== false;
    const signal = (state.data.agent_signals || []).find((s) => s.agent === agent.key);
    return `
      <div class="rld-agent-card ${agent.enabled ? "is-on" : "is-off"}" data-rld-agent-card="${escapeHtml(agent.key)}">
        <div class="rld-agent-top">
          <div class="rld-agent-id">
            <span class="rld-agent-name">${escapeHtml(agent.label)}</span>
            <span class="rld-agent-key">${escapeHtml(agent.key)}</span>
          </div>
          <span class="rld-pill ${agent.enabled ? "is-live" : "is-muted"}">${escapeHtml(modeLabel)}</span>
        </div>
        <div class="rld-agent-toggles">
          <div class="rld-agent-toggle-cell">
            <span>接收记忆注入</span>
            <button
              type="button"
              class="rld-switch"
              role="switch"
              aria-label="应用记忆到 ${escapeHtml(agent.label)}"
              aria-checked="${agent.enabled ? "true" : "false"}"
              data-rld-agent-toggle="${escapeHtml(agent.key)}"
            ></button>
          </div>
          <div class="rld-agent-toggle-cell">
            <span>贡献 RollLog</span>
            <button
              type="button"
              class="rld-switch"
              role="switch"
              aria-label="从 ${escapeHtml(agent.label)} 采集 RollLog"
              aria-checked="${sourceOn ? "true" : "false"}"
              data-rld-source-toggle="${escapeHtml(agent.key)}"
            ></button>
          </div>
        </div>
        ${
          signal
            ? `<div class="rld-agent-signal" title="${escapeHtml(signal.excerpt || signal.latest_title)}">近期日志：${signal.session_count} 会话 · ${escapeHtml(signal.latest_title || signal.excerpt)}</div>`
            : `<div class="rld-agent-signal">近期日志：暂无扫描记录</div>`
        }
        <div class="rld-agent-meta">
          <span class="rld-panel-sub">${agent.enabled ? (state.data.unified_memory ? "注入跨 Agent 统一记忆" : "仅注入本 Agent 隔离记忆") : "当前不注入记忆"}</span>
          <button class="btn btn-sm" type="button" data-rld-preview-target="${escapeHtml(agent.key)}">预览注入</button>
        </div>
      </div>
    `;
  }

  function renderAgentsTab() {
    const d = state.data;
    const catalog = d.agents_catalog || [];
    const hubs = catalog.filter((a) => a.kind === "hub");
    const builtins = catalog.filter((a) => a.kind === "agent");
    const customs = catalog.filter((a) => a.kind === "custom");

    return `
      ${renderPreviewPanel()}
      <div class="rld-policy-banner">
        <div>
          <div class="rld-panel-title">跨 Agent 统一记忆矩阵（双向控制：采集源 × 注入目标）</div>
          <div class="rld-panel-sub">开启「跨 Agent 统一记忆」后，所有开启「贡献 RollLog」的 Agent 会融合为共享画像与交接简报，并注入到每个开启「接收记忆注入」的 Agent</div>
        </div>
        <div style="display:flex;align-items:center;gap:6px;flex-wrap:wrap;">
          <button class="btn btn-sm btn-primary" type="button" data-rld-preset="all">全部开启</button>
          <button class="btn btn-sm" type="button" data-rld-preset="hub-only">仅中枢 &amp; Swarm</button>
          <button class="btn btn-sm" type="button" data-rld-preset="none">全部关闭</button>
          <label class="toggle-check" style="margin-left:6px;font-size:12px;">
            <input type="checkbox" data-rld-default-custom ${d.default_for_custom ? "checked" : ""} />
            <span>自定义 Agent 默认开启</span>
          </label>
        </div>
      </div>

      ${
        hubs.length
          ? `<div class="rld-policy-group-title">中枢与群聊控制面</div>
             <div class="rld-agent-grid">${hubs.map(renderAgentCard).join("")}</div>`
          : ""
      }

      ${
        builtins.length
          ? `<div class="rld-policy-group-title">内置本地 Agent（6 个）</div>
             <div class="rld-agent-grid">${builtins.map(renderAgentCard).join("")}</div>`
          : ""
      }

      ${
        customs.length
          ? `<div class="rld-policy-group-title">自定义 Agent</div>
             <div class="rld-agent-grid">${customs.map(renderAgentCard).join("")}</div>`
          : ""
      }
    `;
  }

  function renderRunsTab() {
    const runs = state.data.runs || [];
    return `
      <div class="rld-policy-banner">
        <div>
          <div class="rld-panel-title">异步巩固与扫描历史（最近 ${runs.length} 次）</div>
          <div class="rld-panel-sub">每次做梦会读取中枢对话、Swarm 讨论与已启用采集的 Agent RollLog，并自动剥离已注入记忆块防止循环回声</div>
        </div>
        <div style="display:flex;gap:6px;align-items:center;">
          ${
            state.confirmReset
              ? `<span class="rld-panel-sub" style="color:var(--danger);">确认清空记忆条目与摘要？</span>
                 <button class="btn btn-sm btn-danger" type="button" data-rld-reset-confirm>确认清空</button>
                 <button class="btn btn-sm" type="button" data-rld-reset-cancel>取消</button>`
              : `<button class="btn btn-sm" type="button" data-rld-clear-runs>清空日志</button>
                 <button class="btn btn-sm btn-danger" type="button" data-rld-reset-ask>重置记忆库</button>`
          }
        </div>
      </div>
      <div class="rld-run-list">
        ${
          runs.length
            ? runs
                .map((r) => {
                  const durMs = Math.max(0, Number(r.finished_at_ms || 0) - Number(r.started_at_ms || 0));
                  return `
                    <div class="rld-run-card">
                      <div class="rld-run-head">
                        <div style="display:flex;align-items:center;gap:6px;flex-wrap:wrap;">
                          <span class="rld-pill is-violet">${escapeHtml(MODE_LABELS[r.mode] || r.mode)}</span>
                          <strong>${escapeHtml(r.model || "local")}</strong>
                          <span class="rld-panel-sub">${escapeHtml(formatClock(r.finished_at_ms || r.started_at_ms))}</span>
                        </div>
                        <span class="rld-panel-sub">${durMs >= 1000 ? `${(durMs / 1000).toFixed(1)}s` : `${durMs}ms`}</span>
                      </div>
                      <div class="rld-run-metrics">
                        <span>中枢消息 ${r.scanned_nexus_msgs || 0}</span>
                        <span>Swarm ${r.scanned_swarm_msgs || 0}</span>
                        <span>RollLog 会话 ${r.scanned_rollout_sessions || 0}</span>
                        <span>+${r.added || 0} 新增</span>
                        <span>~${r.updated || 0} 更新</span>
                        <span>⏱${r.expired || 0} 过期</span>
                        <span>⚡${r.conflicts_resolved || 0} 冲突消解</span>
                      </div>
                      ${r.note ? `<div class="rld-panel-sub">${escapeHtml(r.note)}</div>` : ""}
                    </div>
                  `;
                })
                .join("")
            : `<div class="empty-state">暂无做梦记录，点击「立即做梦」触发首次巩固。</div>`
        }
      </div>
    `;
  }

  function renderBody() {
    for (const btn of root.querySelectorAll("[data-rld-tab]")) {
      btn.classList.toggle("is-active", btn.dataset.rldTab === state.tab);
    }
    if (state.tab === "agents") bodyEl.innerHTML = renderAgentsTab();
    else if (state.tab === "runs") bodyEl.innerHTML = renderRunsTab();
    else bodyEl.innerHTML = renderMemoryTab();
  }

  function render() {
    renderHeaderAndKpis();
    renderTuningBar();
    renderBody();
  }

  ctx.listen(root, "click", async (e) => {
    const tabBtn = e.target.closest("[data-rld-tab]");
    if (tabBtn) {
      state.tab = tabBtn.dataset.rldTab;
      state.confirmReset = false;
      renderBody();
      return;
    }

    const actionBtn = e.target.closest("[data-rld-action]");
    if (actionBtn) {
      const act = actionBtn.dataset.rldAction;
      if (act === "dream") return void runDreamNow({ force: true, prefer_llm: true });
      if (act === "settings") return void ctx.settings.open();
      if (act === "preview-nexus") return void openPreview(state.previewTarget || "nexus");
      if (act === "copy-unified") {
        try {
          const prev = await ctx.call("previewPrompt", { target: "nexus" });
          const text = prev?.prompt || state.data.summary_md || "";
          if (!text) {
            setStatus("暂无可复制的统一记忆内容", true);
            return;
          }
          await ctx.copy(text);
          setStatus(`已复制跨 Agent 统一记忆（${text.length} 字符）`);
        } catch (err) {
          setStatus(`复制失败：${errMsg(err)}`, true);
        }
        return;
      }
      if (act === "import-legacy") {
        setStatus("正在导入中枢旧版静态记忆…");
        try {
          applySnapshot(await ctx.call("importLegacy"));
          setStatus("已完成中枢旧记忆导入");
        } catch (err) {
          setStatus(`导入失败：${errMsg(err)}`, true);
        }
      }
      return;
    }

    if (e.target.closest("[data-rld-toggle-takeover]")) {
      const nextVal = !state.data.takeover_nexus;
      await updateTuning(
        { takeover_nexus: nextVal },
        nextVal ? "已启用 RollLog-Dreaming 接管中枢记忆" : "已暂停中枢接管，中枢回退原生静态记忆",
      );
      return;
    }

    if (e.target.closest("[data-rld-toggle-unified]")) {
      const nextVal = !state.data.unified_memory;
      await updateTuning(
        { unified_memory: nextVal },
        nextVal ? "已开启跨 Agent 统一记忆共享" : "已切换为按 Agent 隔离记忆模式",
      );
      return;
    }

    if (e.target.closest("[data-rld-toggle-scan]")) {
      const cur = toBool(state.data.settings?.scan_agent_logs, true);
      await updateTuning(
        { scan_agent_logs: !cur },
        !cur ? "已开启本地 Agent RollLog 自动扫描" : "已关闭本地 Agent RollLog 扫描",
      );
      return;
    }

    const intervalBtn = e.target.closest("[data-rld-interval]");
    if (intervalBtn) {
      const minutes = Number(intervalBtn.dataset.rldInterval);
      await updateTuning(
        { auto_dream_minutes: minutes },
        minutes === 0 ? "自动做梦已设为仅手动" : `自动做梦间隔已调为 ${minutes} 分钟`,
      );
      return;
    }

    if (e.target.closest("[data-rld-cloud-expand]")) {
      openFullscreenCloudModal();
      return;
    }

    const scopeChip = e.target.closest("[data-rld-scope-filter]");
    if (scopeChip) {
      state.scopeFilter = scopeChip.dataset.rldScopeFilter;
      renderBody();
      return;
    }

    const catChip = e.target.closest("[data-rld-cat]");
    if (catChip) {
      state.categoryFilter = catChip.dataset.rldCat;
      renderBody();
      return;
    }

    const cloudTag = e.target.closest("[data-cloud-tag]");
    if (cloudTag) {
      const mapped = LABEL_TO_CATEGORY[cloudTag.dataset.cloudTag] || "all";
      state.categoryFilter = state.categoryFilter === mapped ? "all" : mapped;
      state.selectedItemId = "";
      renderBody();
      return;
    }

    const cloudLeaf = e.target.closest("[data-cloud-mem]");
    if (cloudLeaf) {
      state.selectedItemId = state.selectedItemId === cloudLeaf.dataset.cloudMem ? "" : cloudLeaf.dataset.cloudMem;
      renderBody();
      return;
    }

    if (e.target.closest("[data-rld-save-summary]")) {
      const editor = bodyEl.querySelector("[data-rld-summary-input]");
      if (!editor) return;
      setStatus("正在保存活体记忆摘要…");
      try {
        applySnapshot(await ctx.call("saveSummary", { summary_md: editor.value }));
        setStatus("活体记忆摘要已保存");
      } catch (err) {
        setStatus(`保存失败：${errMsg(err)}`, true);
      }
      return;
    }

    const scopeBtn = e.target.closest("[data-rld-toggle-scope]");
    if (scopeBtn) {
      const id = scopeBtn.dataset.rldToggleScope;
      const item = (state.data.items || []).find((x) => x.id === id);
      if (!item) return;
      const curScope = item.scope || "global";
      const fallbackAgent =
        (item.sources || []).find((s) => BUILTIN_AGENT_KEYS.includes(s)) || BUILTIN_AGENT_KEYS[0] || "codex";
      const nextScope = curScope === "global" ? fallbackAgent : "global";
      try {
        applySnapshot(
          await ctx.call("upsertItem", {
            id: item.id,
            category: item.category,
            content: item.content,
            temporal_state: item.temporal_state,
            scope: nextScope,
            pinned: item.pinned,
            confidence: item.confidence,
            sources: item.sources,
          }),
        );
        setStatus(nextScope === "global" ? "已升级为跨 Agent 统一记忆" : `已切换为 ${nextScope} 专属记忆`);
      } catch (err) {
        setStatus(`切换作用域失败：${errMsg(err)}`, true);
      }
      return;
    }

    const pinBtn = e.target.closest("[data-rld-pin]");
    if (pinBtn) {
      try {
        applySnapshot(await ctx.call("togglePin", { id: pinBtn.dataset.rldPin }));
        setStatus("置顶状态已更新");
      } catch (err) {
        setStatus(`操作失败：${errMsg(err)}`, true);
      }
      return;
    }

    const cycleBtn = e.target.closest("[data-rld-cycle-temporal]");
    if (cycleBtn) {
      const id = cycleBtn.dataset.rldCycleTemporal;
      const item = (state.data.items || []).find((x) => x.id === id);
      if (!item) return;
      const order = ["active", "planned", "completed", "expired"];
      const nextState = order[(order.indexOf(item.temporal_state) + 1) % order.length];
      try {
        applySnapshot(
          await ctx.call("upsertItem", {
            id: item.id,
            category: item.category,
            content: item.content,
            temporal_state: nextState,
            scope: item.scope || "global",
            pinned: item.pinned,
            confidence: item.confidence,
            sources: item.sources,
          }),
        );
        setStatus(`已切换时效状态为 ${TEMPORAL_LABELS[nextState]?.text || nextState}`);
      } catch (err) {
        setStatus(`切换失败：${errMsg(err)}`, true);
      }
      return;
    }

    const delBtn = e.target.closest("[data-rld-del]");
    if (delBtn) {
      try {
        applySnapshot(await ctx.call("deleteItem", { id: delBtn.dataset.rldDel }));
        setStatus("记忆条目已删除");
      } catch (err) {
        setStatus(`删除失败：${errMsg(err)}`, true);
      }
      return;
    }

    const agentToggle = e.target.closest("[data-rld-agent-toggle]");
    if (agentToggle) {
      const key = agentToggle.dataset.rldAgentToggle;
      const cur = agentToggle.getAttribute("aria-checked") === "true";
      await updatePolicies(
        { apply_agents: { [key]: !cur } },
        `${key} 已${!cur ? "开启" : "关闭"}记忆注入`,
      );
      return;
    }

    const sourceToggle = e.target.closest("[data-rld-source-toggle]");
    if (sourceToggle) {
      const key = sourceToggle.dataset.rldSourceToggle;
      const cur = sourceToggle.getAttribute("aria-checked") === "true";
      await updatePolicies(
        { source_agents: { [key]: !cur } },
        `${key} 已${!cur ? "加入" : "移出"}统一记忆 RollLog 采集源`,
      );
      return;
    }

    const presetBtn = e.target.closest("[data-rld-preset]");
    if (presetBtn) {
      const preset = presetBtn.dataset.rldPreset;
      const nextMap = {};
      for (const a of state.data.agents_catalog || []) {
        if (preset === "all") nextMap[a.key] = true;
        else if (preset === "none") nextMap[a.key] = false;
        else if (preset === "hub-only") nextMap[a.key] = a.kind === "hub";
      }
      await updatePolicies({ apply_agents: nextMap }, "已批量更新 Agent 记忆注入策略");
      return;
    }

    const prevTarget = e.target.closest("[data-rld-preview-target]");
    if (prevTarget) {
      await openPreview(prevTarget.dataset.rldPreviewTarget);
      return;
    }

    if (e.target.closest("[data-rld-close-preview]")) {
      state.previewData = null;
      state.previewTarget = "";
      renderBody();
      return;
    }

    if (e.target.closest("[data-rld-copy-preview]")) {
      if (state.previewData?.prompt) {
        await ctx.copy(state.previewData.prompt);
        setStatus("已复制记忆注入上下文");
      }
      return;
    }

    if (e.target.closest("[data-rld-clear-runs]")) {
      try {
        applySnapshot(await ctx.call("reset", { clear_runs: true }));
        setStatus("已清空做梦日志");
      } catch (err) {
        setStatus(`清空失败：${errMsg(err)}`, true);
      }
      return;
    }

    if (e.target.closest("[data-rld-reset-ask]")) {
      state.confirmReset = true;
      renderBody();
      return;
    }
    if (e.target.closest("[data-rld-reset-cancel]")) {
      state.confirmReset = false;
      renderBody();
      return;
    }
    if (e.target.closest("[data-rld-reset-confirm]")) {
      state.confirmReset = false;
      try {
        applySnapshot(await ctx.call("reset", { clear_items: true, clear_summary: true }));
        setStatus("已重置 RollLog-Dreaming 记忆库");
      } catch (err) {
        setStatus(`重置失败：${errMsg(err)}`, true);
      }
    }
  });

  ctx.listen(root, "input", (e) => {
    if (e.target.matches("[data-rld-summary-input]")) {
      state.summaryDraft = e.target.value;
    } else if (e.target.matches("[data-rld-budget-range]")) {
      state.budgetDraft = Number(e.target.value);
      const lbl = tuningEl.querySelector("[data-rld-budget-label]");
      if (lbl) lbl.textContent = `${state.budgetDraft} 字`;
    }
  });

  ctx.listen(root, "change", async (e) => {
    if (e.target.matches("[data-rld-budget-range]")) {
      const val = Number(e.target.value);
      await updateTuning({ max_prompt_chars: val }, `单次注入字符预算已调为 ${val} 字符`);
      return;
    }
    if (e.target.matches("[data-rld-show-expired]")) {
      state.showExpired = Boolean(e.target.checked);
      renderBody();
      return;
    }
    if (e.target.matches("[data-rld-default-custom]")) {
      await updatePolicies(
        { default_for_custom: Boolean(e.target.checked) },
        `自定义 Agent 默认记忆注入已${e.target.checked ? "开启" : "关闭"}`,
      );
    }
  });

  ctx.listen(root, "submit", async (e) => {
    if (!e.target.matches("[data-rld-add-form]")) return;
    e.preventDefault();
    const fd = new FormData(e.target);
    const content = String(fd.get("content") || "").trim();
    if (!content) return;
    const scope = String(fd.get("scope") || "global").trim() || "global";
    try {
      applySnapshot(
        await ctx.call("upsertItem", {
          category: String(fd.get("category") || "fact"),
          scope,
          temporal_state: String(fd.get("temporal_state") || "active"),
          pinned: Boolean(fd.get("pinned")),
          content,
          sources: [scope === "global" ? "manual" : scope],
        }),
      );
      setStatus(scope === "global" ? "已写入跨 Agent 统一记忆条目" : `已写入 ${scope} 专属记忆条目`);
    } catch (err) {
      setStatus(`写入失败：${errMsg(err)}`, true);
    }
  });

  render();

  return {
    refresh,
    runDreamNow,
    refreshModelPicker: renderTuningBar,
    openAgentsTab() {
      state.tab = "agents";
      renderBody();
    },
    applySnapshot,
  };
}
