// Dual-layer Lumen right-side docked sidebar panel (#lumen-panel) inside .harness-workspace
// (Project-level & Session-level), matching #galaxia-panel's exact visual style.
import { api } from "../api.js";
import { mountPopoverSelect } from "../popover-select.js";
import { getService } from "../plugins/services.js";
import { escapeHtml as esc, store } from "../store.js";

const WIDTH_KEY = "astrism.lumenWidth";
const MIN_PANEL_WIDTH = 280;
const MIN_MAIN_WIDTH = 280;

const NEXT_STATUS = {
  active: "done",
  done: "paused",
  paused: "active",
};

const STATUS_LABEL = {
  active: "进行中",
  done: "已完成",
  paused: "已暂停",
};

const FILTER_OPTIONS = [
  { key: "all", label: "全部" },
  { key: "active", label: "进行中" },
  { key: "done", label: "已完成" },
  { key: "paused", label: "暂停" },
];

const FILL_MODE_LABEL = {
  agent: "Agent 填写",
  model: "模型填充",
  both: "双模",
};

const ICONS = {
  lumen: `<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="4.2"/><path d="M12 2.5v2.4M12 19.1v2.4M2.5 12h2.4M19.1 12h2.4M5.3 5.3l1.7 1.7M17 17l1.7 1.7M18.7 5.3L17 7M7 17l-1.7 1.7"/></svg>`,
  close: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>`,
  sparkle: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 3l1.9 5.3L19 10.2l-5.1 1.9L12 17.4l-1.9-5.3L5 10.2l5.1-1.9Z"/><path d="M19 3v3"/><path d="M20.5 4.5h-3"/></svg>`,
  refresh: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M20.5 12a8.5 8.5 0 1 1-2.5-6"/><polyline points="20.5 3.5 20.5 8.5 15.5 8.5"/></svg>`,
  starmap: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="8.5" stroke-dasharray="3.5 2.5" opacity="0.65"/><path d="M12 6.8l1.2 3.9 3.9 1.3-3.9 1.3-1.2 3.9-1.2-3.9-3.9-1.3 3.9-1.3Z"/></svg>`,
  settings: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33h.01a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82v.01a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/></svg>`,
  edit: `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 20h9"/><path d="M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4Z"/></svg>`,
  trash: `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="3 6 5 6 21 6"/><path d="M19 6l-1 14H6L5 6"/><path d="M10 11v6"/><path d="M14 11v6"/><path d="M9 6V4h6v2"/></svg>`,
  gitBranch: `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><line x1="6" y1="3" x2="6" y2="15"/><circle cx="18" cy="6" r="3"/><circle cx="6" cy="18" r="3"/><path d="M18 9a9 9 0 0 1-9 9"/></svg>`,
  plus: `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true"><line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/></svg>`,
  chevron: `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="9 18 15 12 9 6"/></svg>`,
};

let activeController = null;
let openSeq = 0;
let globalListenersInstalled = false;

function ensureGlobalListeners() {
  if (globalListenersInstalled) return;
  globalListenersInstalled = true;
  window.addEventListener("lumen:close-panel", () => {
    closeLumenPopover({ restoreFocus: false });
  });
  window.addEventListener("galaxia:open-starmap", () => {
    closeLumenPopover({ restoreFocus: false });
  });
}

function normalizeFillMode(raw) {
  const mode = String(raw || "").trim().toLowerCase();
  if (mode === "model" || mode === "both") return mode;
  return "agent";
}

function formatRelative(atMs) {
  const ts = Number(atMs) || 0;
  if (!ts) return "";
  const diffSec = Math.max(0, Math.floor((Date.now() - ts) / 1000));
  if (diffSec < 60) return "刚刚";
  if (diffSec < 3600) return `${Math.floor(diffSec / 60)}m 前`;
  if (diffSec < 86400) return `${Math.floor(diffSec / 3600)}h 前`;
  return `${Math.floor(diffSec / 86400)}d 前`;
}

function formatFullTime(atMs) {
  const ts = Number(atMs) || 0;
  if (!ts) return "";
  try {
    return new Date(ts).toLocaleString("zh-CN", {
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
      hour12: false,
    });
  } catch {
    return "";
  }
}

function buildGatewayModelOptions(currentValue = "") {
  const gw = getService("modelGateway");
  const models = Array.isArray(gw?.models) ? gw.models : [];
  const brainModel = String(store.stella?.brain_model || "").trim();
  const opts = [
    {
      value: "",
      label: "跟随 Stella 模型",
      sub: brainModel || "Magpie 默认",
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
    opts.splice(1, 0, { value: cur, label: cur, sub: "当前已保存" });
  }
  return opts;
}

function splitCommitLine(line) {
  const text = String(line || "").trim();
  const m = text.match(/^([0-9a-f]{7,12})\s+(.*)$/i);
  if (m) return { hash: m[1], message: m[2] };
  return { hash: "", message: text };
}

function dispatchStarMap(detail) {
  window.dispatchEvent(new CustomEvent("galaxia:open-starmap", { detail }));
}

function findWorkspaceHost() {
  const stage = document.getElementById("side-browser-stage");
  if (stage instanceof HTMLElement && stage.isConnected) {
    return stage;
  }
  const candidates = document.querySelectorAll(".harness-workspace");
  for (const el of candidates) {
    if (el instanceof HTMLElement && el.getClientRects().length > 0) {
      return el;
    }
  }
  return null;
}

function closeGalaxiaPanelIfOpen() {
  if (document.getElementById("side-browser-stage")) return;
  const galaxiaPanel = document.getElementById("galaxia-panel");
  if (!galaxiaPanel || galaxiaPanel.hidden) return;
  const closeBtn = galaxiaPanel.querySelector("[data-galaxia-close], [data-close]");
  if (closeBtn instanceof HTMLElement) {
    closeBtn.click();
  } else {
    galaxiaPanel.hidden = true;
  }
}

export function closeLumenPopover(options = {}) {
  if (!activeController) return;
  const ctrl = activeController;
  activeController = null;
  ctrl.cleanup(options);
}

function wirePanelResizer(resizer, panel, workspace) {
  const applyWidth = (px, persist = false) => {
    const hostW = workspace ? workspace.clientWidth || 960 : window.innerWidth || 960;
    const maxW = Math.max(MIN_PANEL_WIDTH, hostW - (workspace ? MIN_MAIN_WIDTH : 16));
    const clamped = Math.round(Math.max(MIN_PANEL_WIDTH, Math.min(maxW, px)));
    panel.style.setProperty("--lumen-width", `${clamped}px`);
    if (persist) {
      try {
        localStorage.setItem(WIDTH_KEY, String(clamped));
      } catch {
        /* ignore storage quota errors */
      }
    }
  };

  try {
    const saved = Number(localStorage.getItem(WIDTH_KEY));
    if (Number.isFinite(saved) && saved >= MIN_PANEL_WIDTH) {
      panel.style.setProperty("--lumen-width", `${Math.round(saved)}px`);
    }
  } catch {
    /* ignore */
  }

  if (!resizer) return () => {};

  let dragging = null;
  const onPointerDown = (e) => {
    if (e.button !== 0 || panel.hidden) return;
    e.preventDefault();
    dragging = {
      id: e.pointerId,
      startX: e.clientX,
      startW: panel.getBoundingClientRect().width,
    };
    resizer.classList.add("is-dragging");
    document.body.classList.add("is-resizing-col");
    try {
      resizer.setPointerCapture(e.pointerId);
    } catch {
      /* ignore */
    }
  };

  const onPointerMove = (e) => {
    if (!dragging || e.pointerId !== dragging.id) return;
    applyWidth(dragging.startW + (dragging.startX - e.clientX), false);
  };

  const endDrag = (e) => {
    if (!dragging || (e.pointerId != null && e.pointerId !== dragging.id)) return;
    const finalW = panel.getBoundingClientRect().width;
    dragging = null;
    resizer.classList.remove("is-dragging");
    document.body.classList.remove("is-resizing-col");
    try {
      resizer.releasePointerCapture(e.pointerId);
    } catch {
      /* ignore */
    }
    if (finalW >= MIN_PANEL_WIDTH) applyWidth(finalW, true);
  };

  const onDblClick = () => {
    panel.style.removeProperty("--lumen-width");
    try {
      localStorage.removeItem(WIDTH_KEY);
    } catch {
      /* ignore */
    }
  };

  const onKeyDown = (e) => {
    if (panel.hidden) return;
    if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
      e.preventDefault();
      const cur = panel.getBoundingClientRect().width;
      applyWidth(cur + (e.key === "ArrowLeft" ? 24 : -24), true);
    }
  };

  resizer.addEventListener("pointerdown", onPointerDown);
  resizer.addEventListener("pointermove", onPointerMove);
  resizer.addEventListener("pointerup", endDrag);
  resizer.addEventListener("pointercancel", endDrag);
  resizer.addEventListener("dblclick", onDblClick);
  resizer.addEventListener("keydown", onKeyDown);

  return () => {
    resizer.removeEventListener("pointerdown", onPointerDown);
    resizer.removeEventListener("pointermove", onPointerMove);
    resizer.removeEventListener("pointerup", endDrag);
    resizer.removeEventListener("pointercancel", endDrag);
    resizer.removeEventListener("dblclick", onDblClick);
    resizer.removeEventListener("keydown", onKeyDown);
    resizer.classList.remove("is-dragging");
    document.body.classList.remove("is-resizing-col");
  };
}

function mountPanelShell({ anchorEl, layer, title, subtitle, sessionId = "", forceReplace = false }) {
  ensureGlobalListeners();

  if (
    !forceReplace &&
    activeController &&
    activeController.anchorEl === anchorEl &&
    activeController.layer === layer &&
    (!sessionId || activeController.sessionId === sessionId)
  ) {
    closeLumenPopover({ restoreFocus: true });
    return null;
  }
  closeLumenPopover({ restoreFocus: false });
  closeGalaxiaPanelIfOpen();

  // Remove any stale orphaned lumen panel elements
  document.querySelectorAll(".lumen-resizer, #lumen-panel").forEach((node) => node.remove());

  const seq = ++openSeq;
  const headingText = layer === "project" ? `Lumen · ${title}` : `会话 Lumen · ${title}`;
  const starmapLabel = layer === "project" ? "打开项目星图" : "打开会话星图";
  const refreshLabel = layer === "project" ? "刷新 Git 状态" : "刷新会话状态";

  const workspace = findWorkspaceHost();
  const inSideBrowser = workspace?.id === "side-browser-stage";
  const isFloating = !workspace;

  const resizer = document.createElement("div");
  resizer.className = "lumen-resizer";
  resizer.setAttribute("role", "separator");
  resizer.setAttribute("aria-orientation", "vertical");
  resizer.setAttribute("aria-label", "调整 Lumen 侧栏宽度");
  resizer.setAttribute("tabindex", "0");

  const panel = document.createElement("aside");
  panel.id = "lumen-panel";
  panel.className = `lumen-side-panel${isFloating ? " is-floating" : ""}`;
  panel.dataset.lumenLayer = layer;
  panel.setAttribute("aria-label", headingText);
  panel.innerHTML = `
    <header class="lumen-panel-head">
      <span class="lumen-head-brand">
        ${ICONS.lumen}
        <strong class="lumen-head-title" title="${esc(headingText)}">${esc(headingText)}</strong>
      </span>
      <span class="lumen-badge lumen-mode-badge is-agent" data-lumen-mode-badge title="当前填充模式">Agent 填写</span>
      <button type="button" class="library-icon lumen-head-icon-btn" data-lumen-refresh title="${refreshLabel}" aria-label="${refreshLabel}">${ICONS.refresh}</button>
      <button type="button" class="library-icon lumen-head-icon-btn" data-lumen-close title="关闭 Lumen (Esc)" aria-label="关闭 Lumen">${ICONS.close}</button>
    </header>
    <div class="lumen-panel-toolbar">
      <div class="lumen-model-picker" data-lumen-model-host title="选择 AI 自动填充模型（复用 Magpie 模型目录）"></div>
      <button type="button" class="lumen-action-btn is-primary" data-lumen-ai-fill title="使用所选模型（留空跟随 Stella 默认）AI 自动填充">
        ${ICONS.sparkle}
        <span>AI 填充</span>
      </button>
      <button type="button" class="lumen-icon-btn" data-lumen-settings title="Lumen 设置" aria-label="Lumen 设置">${ICONS.settings}</button>
    </div>
    ${subtitle ? `<div class="lumen-panel-subtitle" title="${esc(subtitle)}">${esc(subtitle)}</div>` : ""}
    <div class="lumen-panel-body">
      <div class="lumen-loading-state">正在加载 Lumen 状态…</div>
    </div>
    <footer class="lumen-panel-foot">
      <span class="lumen-foot-status" data-lumen-status>就绪</span>
      <span class="lumen-foot-hint">Esc 关闭</span>
    </footer>
  `;

  if (workspace) {
    if (!inSideBrowser) workspace.appendChild(resizer);
    workspace.appendChild(panel);
  } else {
    document.body.appendChild(panel);
  }

  const detachResizer = wirePanelResizer(workspace && !inSideBrowser ? resizer : null, panel, workspace);
  const modelHost = panel.querySelector("[data-lumen-model-host]");
  const modeBadge = panel.querySelector("[data-lumen-mode-badge]");
  const closeBtn = panel.querySelector("[data-lumen-close]");

  if (anchorEl?.setAttribute) anchorEl.setAttribute("aria-expanded", "true");
  requestAnimationFrame(() => {
    if (closeBtn?.isConnected) closeBtn.focus({ preventScroll: true });
  });

  let closed = false;
  let modelSelectCtrl = null;
  let currentModelValue = "";
  let currentProvider = "magpie";
  let currentCliModel = "";
  let modelPickerMounted = false;
  let modelChangeListeners = [];

  const setFillMode = (modeRaw) => {
    const mode = normalizeFillMode(modeRaw);
    if (!modeBadge) return;
    modeBadge.className = `lumen-badge lumen-mode-badge is-${mode}`;
    modeBadge.textContent = FILL_MODE_LABEL[mode];
  };

  const setStatus = (msg, tone = "") => {
    const node = panel.querySelector("[data-lumen-status]");
    if (!node) return;
    node.textContent = msg;
    node.className = `lumen-foot-status${tone ? ` is-${tone}` : ""}`;
  };

  const closeOpenModelDropdowns = () => {
    for (const pop of panel.querySelectorAll(".model-popover:not(.is-hidden)")) {
      pop.classList.add("is-hidden");
    }
  };

  const mountModelPicker = (selectedValue = currentModelValue) => {
    if (!modelHost || closed) return;
    currentModelValue = String(selectedValue ?? "").trim();
    if (currentProvider !== "magpie") {
      modelPickerMounted = true;
      modelSelectCtrl = null;
      modelHost.textContent = (currentProvider === "qoder" ? "Qoder CN CLI" : currentProvider === "codebuddy" ? "CodeBuddy CLI" : currentProvider)
        + " · " + (currentCliModel || "CLI 默认模型");
      modelHost.title = "在插件设置中修改合成提供方和模型";
      return;
    }
    modelHost.removeAttribute("title");
    const gw = getService("modelGateway");
    const hasModels = Array.isArray(gw?.models) && gw.models.length > 0;
    modelPickerMounted = true;
    modelSelectCtrl = mountPopoverSelect(modelHost, {
      value: currentModelValue,
      options: buildGatewayModelOptions(currentModelValue),
      placeholder: hasModels ? "跟随 Stella 模型" : "跟随默认模型",
      searchable: true,
      compact: true,
      dropDirection: "down",
      onChange: async (nextVal) => {
        const prevVal = currentModelValue;
        currentModelValue = String(nextVal || "").trim();
        try {
          setStatus("正在保存填充模型…");
          await api.pluginConfigure("lumen", {
            settings: { synthesis_model: currentModelValue },
          });
          for (const fn of modelChangeListeners) fn(currentModelValue);
          setStatus(
            currentModelValue ? `已切换填充模型：${currentModelValue}` : "已切换为跟随 Stella 模型",
            "ok",
          );
        } catch (err) {
          currentModelValue = prevVal;
          modelSelectCtrl?.setValue?.(prevVal);
          setStatus(`模型保存失败：${err?.message || err}`, "error");
        }
      },
    });
  };

  // Mount immediately with current gateway cache, and refresh once if catalog is empty
  mountModelPicker("");
  const gw = getService("modelGateway");
  if (gw && (!Array.isArray(gw.models) || !gw.models.length) && typeof gw.loadModels === "function") {
    void Promise.resolve(gw.loadModels())
      .then(() => {
        if (
          !closed &&
          openSeq === seq &&
          modelPickerMounted &&
          !modelHost?.querySelector(".model-popover:not(.is-hidden)")
        ) {
          mountModelPicker(currentModelValue);
        }
      })
      .catch(() => {
        /* silently keep current fallback options */
      });
  }

  const onPanelClick = (e) => {
    if (!e.target.closest(".popover-select-wrap")) {
      closeOpenModelDropdowns();
    }
  };

  const onKeyDown = (e) => {
    if (e.key !== "Escape" || e.isComposing) return;
    const openMenu = panel.querySelector(".model-popover:not(.is-hidden)");
    if (openMenu) {
      e.preventDefault();
      e.stopPropagation();
      openMenu.classList.add("is-hidden");
      return;
    }
    const editingEl = panel.querySelector("[data-req-edit-form]");
    if (editingEl && editingEl.contains(e.target)) {
      return;
    }
    if (document.querySelector(".model-popover:not(.is-hidden)") && !panel.contains(e.target)) {
      return;
    }
    e.preventDefault();
    e.stopPropagation();
    closeLumenPopover({ restoreFocus: true });
  };

  panel.addEventListener("click", onPanelClick);
  document.addEventListener("keydown", onKeyDown, true);

  const cleanup = ({ restoreFocus = true } = {}) => {
    if (closed) return;
    closed = true;
    panel.removeEventListener("click", onPanelClick);
    document.removeEventListener("keydown", onKeyDown, true);
    detachResizer();
    if (anchorEl?.setAttribute && anchorEl.isConnected) {
      anchorEl.setAttribute("aria-expanded", "false");
    }
    resizer.remove();
    panel.remove();
    if (restoreFocus && anchorEl?.isConnected && typeof anchorEl.focus === "function") {
      try {
        const target = anchorEl.offsetHeight ? anchorEl : anchorEl.closest(".harness-topbar")?.querySelector("#library-more");
        target?.focus({ preventScroll: true });
      } catch {
        /* ignore */
      }
    }
  };

  activeController = { anchorEl, layer, sessionId, el: panel, cleanup };

  closeBtn?.addEventListener("click", () => closeLumenPopover({ restoreFocus: true }));

  return {
    el: panel,
    panel,
    seq,
    isAlive: () => !closed && openSeq === seq,
    bodyEl: panel.querySelector(".lumen-panel-body"),
    setStatus,
    setFillMode,
    syncModel: (modelVal, routeSettings = {}) => {
      const normalized = String(modelVal || "").trim();
      const provider = routeSettings.synthesis_provider || "magpie";
      const cliModel = routeSettings.synthesis_cli_model || "";
      const changed = provider !== currentProvider || cliModel !== currentCliModel;
      currentProvider = provider;
      currentCliModel = cliModel;
      if (changed || normalized !== currentModelValue || !modelPickerMounted) {
        mountModelPicker(normalized);
      }
    },
    onModelChange: (fn) => {
      if (typeof fn === "function") modelChangeListeners.push(fn);
    },
    getSelectedModel: () => currentProvider === "magpie" ? currentModelValue : (currentProvider === "qoder" ? "Qoder CN CLI" : currentProvider === "codebuddy" ? "CodeBuddy CLI" : currentProvider) + " · " + (currentCliModel || "CLI 默认模型"),
  };
}

function renderFilterPillsHtml(allReqs, activeFilter) {
  const counts = {
    all: allReqs.length,
    active: allReqs.filter((r) => (r.status || "active") === "active").length,
    done: allReqs.filter((r) => r.status === "done").length,
    paused: allReqs.filter((r) => r.status === "paused").length,
  };
  return `<div class="lumen-filter-bar" role="tablist" aria-label="需求状态筛选">
    ${FILTER_OPTIONS.map(
      (opt) => `<button
        type="button"
        role="tab"
        aria-selected="${activeFilter === opt.key ? "true" : "false"}"
        class="lumen-filter-pill ${activeFilter === opt.key ? "is-active" : ""}"
        data-req-filter="${opt.key}"
      >${opt.label}<span class="lumen-filter-count">${counts[opt.key]}</span></button>`,
    ).join("")}
  </div>`;
}

function renderRequirementsHtml(allReqs, activeFilter, editingId) {
  if (!allReqs.length) {
    return `<div class="lumen-empty">暂无需求记录，在上方输入即可添加</div>`;
  }
  const filtered =
    activeFilter === "all"
      ? allReqs
      : allReqs.filter((r) => (["active", "done", "paused"].includes(r.status) ? r.status : "active") === activeFilter);

  if (!filtered.length) {
    return `<div class="lumen-empty">当前筛选「${esc(STATUS_LABEL[activeFilter] || activeFilter)}」下暂无需求</div>`;
  }

  return `<div class="lumen-req-list">${filtered
    .map((req) => {
      const status = ["active", "done", "paused"].includes(req.status) ? req.status : "active";
      if (editingId === req.id) {
        return `<form class="lumen-req-item is-editing is-${status}" data-req-edit-form="${esc(req.id)}">
          <div class="lumen-req-edit-fields">
            <input class="lumen-input" type="text" data-req-edit-title value="${esc(req.title || "")}" placeholder="需求标题" required autocomplete="off" />
            <textarea class="lumen-textarea is-compact" data-req-edit-detail placeholder="补充说明（可选）">${esc(req.detail || "")}</textarea>
          </div>
          <div class="lumen-req-edit-actions">
            <span class="lumen-req-edit-hint">Enter 保存 · Esc 取消</span>
            <button type="button" class="lumen-btn-ghost" data-req-edit-cancel>取消</button>
            <button type="submit" class="lumen-save-btn">保存</button>
          </div>
        </form>`;
      }
      return `<div class="lumen-req-item is-${status}" data-req-id="${esc(req.id)}">
        <button type="button" class="lumen-req-toggle is-${status}" data-req-toggle="${esc(req.id)}" title="点击切换状态：进行中 → 已完成 → 已暂停">${esc(STATUS_LABEL[status])}</button>
        <div class="lumen-req-content">
          <div class="lumen-req-title">${esc(req.title)}</div>
          ${req.detail ? `<div class="lumen-req-detail">${esc(req.detail)}</div>` : ""}
        </div>
        <div class="lumen-req-item-actions">
          <button type="button" class="lumen-row-btn" data-req-edit="${esc(req.id)}" title="编辑需求" aria-label="编辑需求">${ICONS.edit}</button>
          <button type="button" class="lumen-row-btn is-danger" data-req-del="${esc(req.id)}" title="删除需求" aria-label="删除需求">${ICONS.trash}</button>
        </div>
      </div>`;
    })
    .join("")}</div>`;
}

function renderEditAttribution(items) {
  if (!Array.isArray(items) || !items.length) return "";
  return `<details class="lumen-card"><summary>文件修改来源（${items.length}）</summary><div class="lumen-timeline">${items.map(ev => {
    const model = ev.actual_model || (ev.requested_model ? `${ev.requested_model}（请求）` : "模型未知");
    const actor = ev.agent === "native" ? "Aureole" : ev.agent === "stella" ? "Stella" : ev.agent || "未知";
    return `<article class="lumen-timeline-item"><div class="lumen-timeline-card"><div class="lumen-trail-top"><span class="lumen-trail-actor">${esc(actor)} · ${esc(model)}</span><span class="lumen-trail-time">${esc(formatRelative(ev.timestamp_ms))}</span></div><div class="lumen-trail-title">${esc(ev.path)}</div><div class="lumen-trail-detail">${esc(ev.session_id)} · ${esc(ev.tool_id)}</div></div></article>`;
  }).join("")}</div></details>`;
}

function renderTrailHtml(items) {
  if (!items.length) {
    return `<div class="lumen-empty">暂无工作轨迹，可在上方记录关键进展或等待 Agent 自动写入</div>`;
  }
  const kindLabelMap = {
    commit: "提交",
    session: "对话总结",
    manual: "记录",
    git: "Git",
    edit: "改动",
    chat: "对话",
    galaxia: "协作",
  };
  return `<div class="lumen-timeline">${items
    .slice(0, 40)
    .map((ev) => {
      const kind = String(ev.kind || "manual").trim().toLowerCase();
      const kindLabel = kindLabelMap[kind] || kind || "manual";
      const files = Array.isArray(ev.files) ? ev.files.slice(0, 5) : [];
      const extraFiles = Array.isArray(ev.files) && ev.files.length > 5 ? ev.files.length - 5 : 0;
      const fullTime = formatFullTime(ev.at_ms);
      const isCommit = kind === "commit";
      const rawDetail = String(ev.detail || "").trim();
      const commitHash =
        isCommit && /^[0-9a-f]{7,40}$/i.test(rawDetail) ? rawDetail.slice(0, 12) : "";
      const detailText =
        isCommit && commitHash
          ? ""
          : kind === "session" && rawDetail === String(ev.title || "").trim()
            ? ""
            : rawDetail;
      return `<article class="lumen-timeline-item">
        <div class="lumen-timeline-node" aria-hidden="true"></div>
        <div class="lumen-timeline-card">
          <div class="lumen-trail-top">
            <span class="lumen-trail-kind">${esc(kindLabel)}</span>
            ${commitHash ? `<code class="lumen-commit-hash" title="${esc(rawDetail)}">${esc(commitHash)}</code>` : ""}
            <span class="lumen-trail-actor">${esc(ev.actor || "system")}</span>
            <span class="lumen-trail-time" title="${esc(fullTime)}">${esc(formatRelative(ev.at_ms))}</span>
          </div>
          <div class="lumen-trail-title">${esc(ev.title || "")}</div>
          ${detailText ? `<div class="lumen-trail-detail">${esc(detailText)}</div>` : ""}
          ${
            files.length
              ? `<div class="lumen-trail-files">${files
                  .map((f) => `<span class="lumen-file-chip" title="${esc(f)}">${esc(f)}</span>`)
                  .join("")}${extraFiles ? `<span class="lumen-file-chip is-more">+${extraFiles}</span>` : ""}</div>`
              : ""
          }
        </div>
      </article>`;
    })
    .join("")}</div>`;
}

function bindSharedInteractions({
  container,
  getReqs,
  setFilter,
  setEditingId,
  setConfirmClear,
  onToggleReq,
  onSaveReqEdit,
  onDeleteReq,
  onAddTrail,
  onClearTrail,
  repaint,
}) {
  container.querySelectorAll("[data-req-filter]").forEach((btn) => {
    btn.addEventListener("click", () => {
      setFilter(btn.dataset.reqFilter || "all");
      setEditingId(null);
      repaint();
    });
  });

  container.querySelectorAll("[data-req-toggle]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const id = btn.dataset.reqToggle;
      const target = getReqs().find((r) => r.id === id);
      if (target) void onToggleReq(target);
    });
  });

  container.querySelectorAll("[data-req-edit]").forEach((btn) => {
    btn.addEventListener("click", () => {
      setEditingId(btn.dataset.reqEdit || null);
      repaint();
      const input = container.querySelector("[data-req-edit-title]");
      if (input) {
        input.focus();
        input.setSelectionRange(input.value.length, input.value.length);
      }
    });
  });

  const editForm = container.querySelector("[data-req-edit-form]");
  if (editForm) {
    const reqId = editForm.dataset.reqEditForm;
    const target = getReqs().find((r) => r.id === reqId);
    const titleInput = editForm.querySelector("[data-req-edit-title]");
    const detailInput = editForm.querySelector("[data-req-edit-detail]");

    editForm.querySelector("[data-req-edit-cancel]")?.addEventListener("click", () => {
      setEditingId(null);
      repaint();
    });

    editForm.addEventListener("keydown", (e) => {
      if (e.key === "Escape" && !e.isComposing) {
        e.preventDefault();
        e.stopPropagation();
        setEditingId(null);
        repaint();
      } else if (e.key === "Enter" && !e.shiftKey && !e.isComposing && e.target === titleInput) {
        e.preventDefault();
        editForm.requestSubmit();
      }
    });

    editForm.addEventListener("submit", (e) => {
      e.preventDefault();
      if (!target) return;
      const title = String(titleInput?.value || "").trim();
      const detail = String(detailInput?.value || "").trim();
      if (!title) return;
      void onSaveReqEdit(target, title, detail);
    });
  }

  container.querySelectorAll("[data-req-del]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const id = btn.dataset.reqDel;
      if (id) void onDeleteReq(id);
    });
  });

  const trailForm = container.querySelector("[data-add-trail-form]");
  trailForm?.addEventListener("submit", (e) => {
    e.preventDefault();
    const titleInput = trailForm.querySelector("[data-add-trail-input]");
    const title = String(titleInput?.value || "").trim();
    if (!title) return;
    void onAddTrail(title);
  });

  const clearBtn = container.querySelector("[data-clear-trail]");
  clearBtn?.addEventListener("click", () => {
    if (clearBtn.dataset.confirm === "1") {
      setConfirmClear(false);
      void onClearTrail();
    } else {
      setConfirmClear(true);
      repaint();
    }
  });

  container.querySelector("[data-cancel-clear-trail]")?.addEventListener("click", () => {
    setConfirmClear(false);
    repaint();
  });
}

function createProjectLumenController({
  bodyEl,
  aiBtn,
  refreshBtn,
  isAlive,
  setStatus,
  setFillMode,
  syncModel,
  getSelectedModel,
  onModelChange,
  projectPath,
  lumen,
}) {
  const path = String(projectPath || "").trim();
  if (!lumen) {
    if (bodyEl) {
      bodyEl.innerHTML = `<div class="lumen-notice">Lumen 插件未启用，请在插件管理中开启后再查看项目级状态。</div>`;
    }
    setStatus?.("插件未启用", "error");
    return { refresh: async () => {} };
  }

  let data = null;
  let reqFilter = "all";
  let editingId = null;
  let confirmClear = false;
  let showAllDirty = false;
  let commitsOpen = false;
  let dirtyOpen = false;

  onModelChange?.((nextModel) => {
    if (data) {
      data.settings = { ...(data.settings || {}), synthesis_model: nextModel };
    }
  });

  const paint = () => {
    if (!isAlive() || !data) return;
    const ps = data.project_status || {};
    const branch = ps.branch || "";
    const dirtyFiles = Array.isArray(ps.dirty_files) ? ps.dirty_files : [];
    const recentCommits = Array.isArray(ps.recent_commits) ? ps.recent_commits : [];
    const reqs = Array.isArray(data.user_requirements) ? data.user_requirements : [];
    const trail = Array.isArray(data.work_trail) ? data.work_trail : [];
    const activeCount = reqs.filter((r) => (r.status || "active") === "active").length;
    const fillMode = normalizeFillMode(data.settings?.fill_mode ?? lumen.getFillMode?.());
    const synthesisModel = data.settings?.synthesis_model ?? "";

    setFillMode?.(fillMode);
    if (data.settings && Object.prototype.hasOwnProperty.call(data.settings, "synthesis_model")) {
      syncModel?.(synthesisModel, data.settings);
    }

    const visibleDirty = showAllDirty ? dirtyFiles : dirtyFiles.slice(0, 10);
    const hiddenDirtyCount = Math.max(0, dirtyFiles.length - visibleDirty.length);

    bodyEl.innerHTML = `
      <section class="lumen-card">
        <div class="lumen-card-head">
          <span class="lumen-card-title">项目现状</span>
          ${
            ps.manual_summary
              ? `<button type="button" class="lumen-link-btn" data-reset-summary title="恢复根据 Git 与需求自动生成">恢复自动</button>`
              : `<span class="lumen-card-meta">自动摘要</span>`
          }
        </div>
        <div class="lumen-meta-strip">
          <span class="lumen-badge is-mono">${ICONS.gitBranch}<span>${branch ? esc(branch) : "无 Git 分支"}</span></span>
          <span class="lumen-badge ${dirtyFiles.length ? "is-warn" : "is-ok"}">${dirtyFiles.length ? `${dirtyFiles.length} 个未提交改动` : "工作区干净"}</span>
          <span class="lumen-badge is-accent">${activeCount} 项进行中</span>
        </div>
        <div class="lumen-field-group">
          <textarea class="lumen-textarea" data-summary-input placeholder="输入项目当前状态摘要…">${esc(ps.summary || "")}</textarea>
          <div class="lumen-field-foot">
            <span>${ps.manual_summary ? "手动维护摘要" : "根据 Git 与需求自动生成"}</span>
            <button type="button" class="lumen-save-btn" data-save-summary>保存摘要</button>
          </div>
        </div>
        ${
          dirtyFiles.length
            ? `<details class="lumen-collapse" data-dirty-collapse ${dirtyOpen ? "open" : ""}>
                <summary class="lumen-collapse-summary">
                  ${ICONS.chevron}
                  <span>未提交改动</span>
                  <span class="lumen-collapse-count">${dirtyFiles.length}</span>
                </summary>
                <div class="lumen-collapse-body">
                  <div class="lumen-dirty-list">
                    ${visibleDirty.map((f) => `<span class="lumen-dirty-chip" title="${esc(f)}">${esc(f)}</span>`).join("")}
                    ${
                      hiddenDirtyCount
                        ? `<button type="button" class="lumen-link-btn" data-toggle-dirty>+${hiddenDirtyCount} 展开</button>`
                        : dirtyFiles.length > 10
                          ? `<button type="button" class="lumen-link-btn" data-toggle-dirty>收起</button>`
                          : ""
                    }
                  </div>
                </div>
              </details>`
            : ""
        }
        ${
          recentCommits.length
            ? `<details class="lumen-collapse" data-commits-collapse ${commitsOpen ? "open" : ""}>
                <summary class="lumen-collapse-summary">
                  ${ICONS.chevron}
                  <span>近期提交</span>
                  <span class="lumen-collapse-count">${recentCommits.length}</span>
                </summary>
                <div class="lumen-collapse-body">
                  <ul class="lumen-commit-list">
                    ${recentCommits
                      .slice(0, 8)
                      .map((line) => {
                        const { hash, message } = splitCommitLine(line);
                        return `<li class="lumen-commit-item" title="${esc(line)}">${
                          hash ? `<code class="lumen-commit-hash">${esc(hash)}</code>` : ""
                        }<span class="lumen-commit-msg">${esc(message)}</span></li>`;
                      })
                      .join("")}
                  </ul>
                </div>
              </details>`
            : ""
        }
      </section>

      <section class="lumen-card">
        <div class="lumen-card-head">
          <span class="lumen-card-title">用户需求 (${reqs.length})</span>
          ${renderFilterPillsHtml(reqs, reqFilter)}
        </div>
        <form class="lumen-add-form" data-add-req-form>
          <div class="lumen-add-row">
            <input class="lumen-input" type="text" data-add-req-input placeholder="添加项目级需求标题…" autocomplete="off" />
            <button type="submit" class="lumen-add-btn">${ICONS.plus}<span>添加</span></button>
          </div>
          <input class="lumen-input is-sub" type="text" data-add-req-detail placeholder="补充说明（可选）" autocomplete="off" />
        </form>
        ${renderRequirementsHtml(reqs, reqFilter, editingId)}
      </section>

      <section class="lumen-card">
        <div class="lumen-card-head">
          <span class="lumen-card-title">工作轨迹 (${trail.length})</span>
          ${
            trail.length
              ? confirmClear
                ? `<div class="lumen-confirm-group">
                    <button type="button" class="lumen-link-btn" data-cancel-clear-trail>取消</button>
                    <button type="button" class="lumen-link-btn is-danger-solid" data-clear-trail data-confirm="1">确认清空</button>
                  </div>`
                : `<button type="button" class="lumen-link-btn is-danger" data-clear-trail>清空</button>`
              : ""
          }
        </div>
        <form class="lumen-add-row" data-add-trail-form>
          <input class="lumen-input" type="text" data-add-trail-input placeholder="记录项目进展或决定…" autocomplete="off" />
          <button type="submit" class="lumen-add-btn">记录</button>
        </form>
        ${renderEditAttribution(data.edit_attribution)}
        ${renderTrailHtml(trail)}
      </section>
    `;

    bodyEl.querySelector("[data-dirty-collapse]")?.addEventListener("toggle", (e) => {
      dirtyOpen = Boolean(e.currentTarget.open);
    });
    bodyEl.querySelector("[data-commits-collapse]")?.addEventListener("toggle", (e) => {
      commitsOpen = Boolean(e.currentTarget.open);
    });
    bodyEl.querySelector("[data-toggle-dirty]")?.addEventListener("click", () => {
      dirtyOpen = true;
      showAllDirty = !showAllDirty;
      paint();
    });

    bodyEl.querySelector("[data-save-summary]")?.addEventListener("click", async () => {
      const val = bodyEl.querySelector("[data-summary-input]")?.value ?? "";
      try {
        setStatus?.("正在保存摘要…");
        data = await lumen.setSummary({ cwd: path, summary: val, manual: Boolean(val.trim()) });
        setStatus?.("摘要已保存", "ok");
        paint();
      } catch (err) {
        setStatus?.(`保存失败：${err?.message || err}`, "error");
      }
    });

    bodyEl.querySelector("[data-reset-summary]")?.addEventListener("click", async () => {
      try {
        setStatus?.("正在恢复自动摘要…");
        data = await lumen.setSummary({ cwd: path, summary: "", manual: false });
        setStatus?.("已恢复自动摘要", "ok");
        paint();
      } catch (err) {
        setStatus?.(`操作失败：${err?.message || err}`, "error");
      }
    });

    bodyEl.querySelector("[data-add-req-form]")?.addEventListener("submit", async (e) => {
      e.preventDefault();
      const titleInput = bodyEl.querySelector("[data-add-req-input]");
      const detailInput = bodyEl.querySelector("[data-add-req-detail]");
      const reqTitle = String(titleInput?.value || "").trim();
      const reqDetail = String(detailInput?.value || "").trim();
      if (!reqTitle) return;
      try {
        setStatus?.("正在添加需求…");
        data = await lumen.upsertRequirement({
          cwd: path,
          title: reqTitle,
          detail: reqDetail,
          status: "active",
        });
        setStatus?.("需求已添加", "ok");
        paint();
      } catch (err) {
        setStatus?.(`添加失败：${err?.message || err}`, "error");
      }
    });

    bindSharedInteractions({
      container: bodyEl,
      getReqs: () => (Array.isArray(data?.user_requirements) ? data.user_requirements : []),
      setFilter: (next) => {
        reqFilter = next;
      },
      setEditingId: (next) => {
        editingId = next;
      },
      setConfirmClear: (next) => {
        confirmClear = next;
      },
      onToggleReq: async (target) => {
        const nextStatus = NEXT_STATUS[target.status] || "active";
        try {
          setStatus?.("正在更新状态…");
          data = await lumen.upsertRequirement({
            cwd: path,
            id: target.id,
            title: target.title,
            detail: target.detail,
            status: nextStatus,
          });
          setStatus?.(`已切换为${STATUS_LABEL[nextStatus]}`, "ok");
          paint();
        } catch (err) {
          setStatus?.(`更新失败：${err?.message || err}`, "error");
        }
      },
      onSaveReqEdit: async (target, title, detail) => {
        try {
          setStatus?.("正在保存需求修改…");
          data = await lumen.upsertRequirement({
            cwd: path,
            id: target.id,
            title,
            detail,
            status: target.status || "active",
          });
          editingId = null;
          setStatus?.("需求已更新", "ok");
          paint();
        } catch (err) {
          setStatus?.(`更新失败：${err?.message || err}`, "error");
        }
      },
      onDeleteReq: async (id) => {
        try {
          setStatus?.("正在删除需求…");
          data = await lumen.deleteRequirement({ cwd: path, id });
          if (editingId === id) editingId = null;
          setStatus?.("需求已删除", "ok");
          paint();
        } catch (err) {
          setStatus?.(`删除失败：${err?.message || err}`, "error");
        }
      },
      onAddTrail: async (title) => {
        try {
          setStatus?.("正在记录工作轨迹…");
          data = await lumen.recordTrail({
            cwd: path,
            kind: "manual",
            actor: "user",
            title,
            detail: "",
            files: [],
          });
          setStatus?.("轨迹已记录", "ok");
          paint();
        } catch (err) {
          setStatus?.(`记录失败：${err?.message || err}`, "error");
        }
      },
      onClearTrail: async () => {
        try {
          setStatus?.("正在清空轨迹…");
          data = await lumen.clearTrail(path);
          setStatus?.("轨迹已清空", "ok");
          paint();
        } catch (err) {
          setStatus?.(`清空失败：${err?.message || err}`, "error");
        }
      },
      repaint: paint,
    });
  };

  aiBtn?.addEventListener("click", async () => {
    if (!lumen.synthesizeProject) return;
    aiBtn.disabled = true;
    aiBtn.classList.add("is-loading");
    try {
      const modelHint = getSelectedModel?.() || "";
      setStatus?.(modelHint ? `正在调用 ${modelHint} 合成项目状态…` : "正在调用默认模型合成项目状态…");
      data = await lumen.synthesizeProject(path, false);
      if (!isAlive()) return;
      setStatus?.("AI 填充已完成", "ok");
      paint();
    } catch (err) {
      if (!isAlive()) return;
      setStatus?.(`AI 填充失败：${err?.message || err}`, "error");
    } finally {
      aiBtn.disabled = false;
      aiBtn.classList.remove("is-loading");
    }
  });

  const refresh = async () => {
    if (!isAlive()) return;
    if (refreshBtn) {
      refreshBtn.disabled = true;
      refreshBtn.classList.add("is-spinning");
    }
    try {
      setStatus?.("正在刷新 Git 状态…");
      data = await lumen.refreshProject(path);
      if (!isAlive()) return;
      setStatus?.("Git 状态已刷新", "ok");
      paint();
    } catch (err) {
      if (!isAlive()) return;
      setStatus?.(`刷新失败：${err?.message || err}`, "error");
    } finally {
      if (refreshBtn) {
        refreshBtn.disabled = false;
        refreshBtn.classList.remove("is-spinning");
      }
    }
  };

  refreshBtn?.addEventListener("click", () => void refresh());

  void (async () => {
    try {
      data = await lumen.getState(path);
      if (!isAlive()) return;
      setStatus?.("项目状态已同步", "ok");
      paint();
    } catch (err) {
      if (!isAlive()) return;
      bodyEl.innerHTML = `<div class="lumen-notice">读取项目级 Lumen 失败：${esc(err?.message || String(err))}</div>`;
      setStatus?.("加载失败", "error");
    }
  })();

  return { refresh };
}

export function mountProjectLumenInto(containerEl, projectPath, projectName = "") {
  if (!containerEl) return { refresh: async () => {}, destroy() {} };
  const path = String(projectPath || "").trim();
  if (!path) {
    containerEl.innerHTML = `<div class="lumen-notice">缺少项目路径，无法加载 Lumen 状态。</div>`;
    return { refresh: async () => {}, destroy() {} };
  }

  const label = String(projectName || path.split(/[\\/]/).filter(Boolean).pop() || path);
  const lumen = getService("lumen");

  containerEl.innerHTML = `
    <div class="lumen-embedded" data-lumen-embedded>
      <div class="lumen-panel-toolbar lumen-embedded-toolbar">
        <div class="lumen-model-picker" data-lumen-model-host title="选择 AI 自动填充模型（复用 Magpie 模型目录）"></div>
        <span class="lumen-badge lumen-mode-badge is-agent" data-lumen-mode-badge title="当前填充模式">Agent 填写</span>
        <button type="button" class="lumen-action-btn is-primary" data-lumen-ai-fill title="使用所选模型（留空跟随 Stella 默认）AI 自动填充">
          ${ICONS.sparkle}
          <span>AI 填充</span>
        </button>
        <button type="button" class="library-icon lumen-head-icon-btn" data-lumen-refresh title="刷新 Git 状态" aria-label="刷新 Git 状态">${ICONS.refresh}</button>
        <button type="button" class="lumen-icon-btn" data-lumen-settings title="Lumen 设置" aria-label="Lumen 设置">${ICONS.settings}</button>
      </div>
      <div class="lumen-panel-subtitle" title="${esc(path)}">${esc(path)}</div>
      <div class="lumen-panel-body">
        <div class="lumen-loading-state">正在加载 Lumen 状态…</div>
      </div>
      <footer class="lumen-panel-foot">
        <span class="lumen-foot-status" data-lumen-status>就绪</span>
        <span class="lumen-foot-hint">${esc(label)}</span>
      </footer>
    </div>
  `;

  const root = containerEl.querySelector("[data-lumen-embedded]");
  const modelHost = root.querySelector("[data-lumen-model-host]");
  const modeBadge = root.querySelector("[data-lumen-mode-badge]");
  const aiBtn = root.querySelector("[data-lumen-ai-fill]");
  const refreshBtn = root.querySelector("[data-lumen-refresh]");
  const settingsBtn = root.querySelector("[data-lumen-settings]");
  const bodyEl = root.querySelector(".lumen-panel-body");

  let closed = false;
  let modelSelectCtrl = null;
  let currentModelValue = "";
  let currentProvider = "magpie";
  let currentCliModel = "";
  let modelPickerMounted = false;
  const modelChangeListeners = [];

  const setFillMode = (modeRaw) => {
    const mode = normalizeFillMode(modeRaw);
    if (!modeBadge) return;
    modeBadge.className = `lumen-badge lumen-mode-badge is-${mode}`;
    modeBadge.textContent = FILL_MODE_LABEL[mode];
  };

  const setStatus = (msg, tone = "") => {
    const node = root.querySelector("[data-lumen-status]");
    if (!node) return;
    node.textContent = msg;
    node.className = `lumen-foot-status${tone ? ` is-${tone}` : ""}`;
  };

  const closeOpenModelDropdowns = () => {
    for (const pop of root.querySelectorAll(".model-popover:not(.is-hidden)")) {
      pop.classList.add("is-hidden");
    }
  };

  const mountModelPicker = (selectedValue = currentModelValue) => {
    if (!modelHost || closed) return;
    currentModelValue = String(selectedValue ?? "").trim();
    if (currentProvider !== "magpie") {
      modelPickerMounted = true;
      modelSelectCtrl = null;
      modelHost.textContent = (currentProvider === "qoder" ? "Qoder CN CLI" : currentProvider === "codebuddy" ? "CodeBuddy CLI" : currentProvider)
        + " · " + (currentCliModel || "CLI 默认模型");
      modelHost.title = "在插件设置中修改合成提供方和模型";
      return;
    }
    modelHost.removeAttribute("title");
    const gw = getService("modelGateway");
    const hasModels = Array.isArray(gw?.models) && gw.models.length > 0;
    modelPickerMounted = true;
    modelSelectCtrl = mountPopoverSelect(modelHost, {
      value: currentModelValue,
      options: buildGatewayModelOptions(currentModelValue),
      placeholder: hasModels ? "跟随 Stella 模型" : "跟随默认模型",
      searchable: true,
      compact: true,
      dropDirection: "down",
      onChange: async (nextVal) => {
        const prevVal = currentModelValue;
        currentModelValue = String(nextVal || "").trim();
        try {
          setStatus("正在保存填充模型…");
          await api.pluginConfigure("lumen", {
            settings: { synthesis_model: currentModelValue },
          });
          for (const fn of modelChangeListeners) fn(currentModelValue);
          setStatus(
            currentModelValue ? `已切换填充模型：${currentModelValue}` : "已切换为跟随 Stella 模型",
            "ok",
          );
        } catch (err) {
          currentModelValue = prevVal;
          modelSelectCtrl?.setValue?.(prevVal);
          setStatus(`模型保存失败：${err?.message || err}`, "error");
        }
      },
    });
  };

  mountModelPicker("");
  const gw = getService("modelGateway");
  if (gw && (!Array.isArray(gw.models) || !gw.models.length) && typeof gw.loadModels === "function") {
    void Promise.resolve(gw.loadModels())
      .then(() => {
        if (
          !closed &&
          modelPickerMounted &&
          !modelHost?.querySelector(".model-popover:not(.is-hidden)")
        ) {
          mountModelPicker(currentModelValue);
        }
      })
      .catch(() => {
        /* silently keep current fallback options */
      });
  }

  settingsBtn?.addEventListener("click", () => {
    lumen?.openSettings?.();
  });

  const onRootClick = (e) => {
    if (!e.target.closest(".popover-select-wrap")) {
      closeOpenModelDropdowns();
    }
  };
  const onKeyDown = (e) => {
    if (e.key !== "Escape" || e.isComposing || closed) return;
    const openMenu = root.querySelector(".model-popover:not(.is-hidden)");
    if (openMenu) {
      e.preventDefault();
      e.stopPropagation();
      openMenu.classList.add("is-hidden");
    }
  };
  root.addEventListener("click", onRootClick);
  document.addEventListener("keydown", onKeyDown, true);

  const ctrl = createProjectLumenController({
    bodyEl,
    aiBtn,
    refreshBtn,
    isAlive: () => !closed && root.isConnected,
    setStatus,
    setFillMode,
    syncModel: (modelVal, routeSettings = {}) => {
      const normalized = String(modelVal || "").trim();
      const provider = routeSettings.synthesis_provider || "magpie";
      const cliModel = routeSettings.synthesis_cli_model || "";
      const changed = provider !== currentProvider || cliModel !== currentCliModel;
      currentProvider = provider;
      currentCliModel = cliModel;
      if (changed || normalized !== currentModelValue || !modelPickerMounted) {
        mountModelPicker(normalized);
      }
    },
    getSelectedModel: () => currentProvider === "magpie" ? currentModelValue : (currentProvider === "qoder" ? "Qoder CN CLI" : currentProvider === "codebuddy" ? "CodeBuddy CLI" : currentProvider) + " · " + (currentCliModel || "CLI 默认模型"),
    onModelChange: (fn) => {
      if (typeof fn === "function") modelChangeListeners.push(fn);
    },
    projectPath: path,
    lumen,
  });

  return {
    refresh: () => ctrl.refresh(),
    destroy: () => {
      if (closed) return;
      closed = true;
      root.removeEventListener("click", onRootClick);
      document.removeEventListener("keydown", onKeyDown, true);
      if (containerEl.contains(root)) {
        root.remove();
      }
    },
  };
}

export async function openProjectLumenPopover(anchorEl, projectPath, projectName = "") {
  const path = String(projectPath || "").trim();
  if (!path) return;
  const label = String(projectName || path.split(/[\\/]/).filter(Boolean).pop() || path);
  const shell = mountPanelShell({
    anchorEl,
    layer: "project",
    title: label,
    subtitle: path,
  });
  if (!shell) return;

  const lumen = getService("lumen");
  shell.el.querySelector("[data-lumen-starmap]")?.addEventListener("click", () => {
    closeLumenPopover({ restoreFocus: false });
    dispatchStarMap({ level: "project", projectPath: path, projectName: label });
  });
  shell.el.querySelector("[data-lumen-settings]")?.addEventListener("click", () => {
    closeLumenPopover({ restoreFocus: false });
    lumen?.openSettings?.();
  });

  createProjectLumenController({
    bodyEl: shell.bodyEl,
    aiBtn: shell.el.querySelector("[data-lumen-ai-fill]"),
    refreshBtn: shell.el.querySelector("[data-lumen-refresh]"),
    isAlive: shell.isAlive,
    setStatus: shell.setStatus,
    setFillMode: shell.setFillMode,
    syncModel: shell.syncModel,
    getSelectedModel: shell.getSelectedModel,
    onModelChange: shell.onModelChange,
    projectPath: path,
    lumen,
  });
}

export function syncSessionLumenIfOpen(anchorEl, sessionId, cwd = "", sessionTitle = "") {
  if (!activeController || activeController.layer !== "session") return;
  const sid = String(sessionId || "").trim();
  if (!sid) {
    closeLumenPopover({ restoreFocus: false });
    return;
  }
  if (activeController.sessionId === sid) return;
  void openSessionLumenPopover(anchorEl || activeController.anchorEl, sid, cwd, sessionTitle, {
    forceReplace: true,
  });
}

export async function openSessionLumenPopover(
  anchorEl,
  sessionId,
  cwd = "",
  sessionTitle = "",
  { forceReplace = false } = {},
) {
  const sid = String(sessionId || "").trim();
  if (!sid) return;
  const cwdStr = String(cwd || "").trim();
  const title = String(sessionTitle || sid);
  const subtitle = cwdStr ? `${cwdStr} · ${sid}` : sid;
  const shell = mountPanelShell({
    anchorEl,
    layer: "session",
    sessionId: sid,
    forceReplace,
    title,
    subtitle,
  });
  if (!shell) return;

  const lumen = getService("lumen");
  shell.el.querySelector("[data-lumen-starmap]")?.addEventListener("click", () => {
    closeLumenPopover({ restoreFocus: false });
    dispatchStarMap({ level: "session", sessionId: sid, projectPath: cwdStr, sessionTitle: title });
  });
  shell.el.querySelector("[data-lumen-settings]")?.addEventListener("click", () => {
    closeLumenPopover({ restoreFocus: false });
    lumen?.openSettings?.();
  });

  if (!lumen) {
    shell.bodyEl.innerHTML = `<div class="lumen-notice">Lumen 插件未启用，请在插件管理中开启后再查看会话级状态。</div>`;
    shell.setStatus("插件未启用", "error");
    return;
  }

  let data = null;
  let reqFilter = "all";
  let editingId = null;
  let confirmClear = false;
  let filesOpen = false;
  let fillMode = normalizeFillMode(lumen.getFillMode?.());
  const aiBtn = shell.el.querySelector("[data-lumen-ai-fill]");
  const refreshBtn = shell.el.querySelector("[data-lumen-refresh]");

  const paint = () => {
    if (!shell.isAlive() || !data) return;
    const reqs = Array.isArray(data.requirements) ? data.requirements : [];
    const trail = Array.isArray(data.trail) ? data.trail : [];
    const files = Array.isArray(data.files) ? data.files : [];
    const activeCount = reqs.filter((r) => (r.status || "active") === "active").length;

    shell.setFillMode(fillMode);

    shell.bodyEl.innerHTML = `
      <section class="lumen-card">
        <div class="lumen-card-head">
          <span class="lumen-card-title">会话目标与摘要</span>
          <span class="lumen-card-meta">仅当前会话隔离</span>
        </div>
        <div class="lumen-meta-strip">
          <span class="lumen-badge is-accent">${activeCount} 项进行中</span>
          <span class="lumen-badge">${trail.length} 条轨迹</span>
          ${data.manual_summary ? `<span class="lumen-badge is-neutral" title="手动保存的摘要不会被后台自动摘要覆盖；点击 AI 填充可重新生成">手动摘要已锁定</span>` : ""}
          ${files.length ? `<span class="lumen-badge is-mono">${files.length} 个关联文件</span>` : ""}
        </div>
        <div class="lumen-field-group">
          <label class="lumen-field-label" for="lumen-session-goal">会话目标</label>
          <input id="lumen-session-goal" class="lumen-input" type="text" data-goal-input placeholder="当前会话要完成的核心目标…" value="${esc(data.goal || "")}" />
          <label class="lumen-field-label" for="lumen-session-summary">会话压缩摘要（滚动更新）</label>
          <textarea id="lumen-session-summary" class="lumen-textarea" rows="8" data-summary-input placeholder="目标与约束、关键决策、已完成工作、改动文件、当前进度、未处理要求…">${esc(data.summary || "")}</textarea>
          <div class="lumen-field-foot">
            <span>保存后注入当前会话上下文；后台按对话增量滚动压缩</span>
            <button type="button" class="lumen-save-btn" data-save-goal>保存</button>
          </div>
        </div>
        ${
          files.length
            ? `<details class="lumen-collapse" data-files-collapse ${filesOpen ? "open" : ""}>
                <summary class="lumen-collapse-summary">
                  ${ICONS.chevron}
                  <span>关联文件</span>
                  <span class="lumen-collapse-count">${files.length}</span>
                </summary>
                <div class="lumen-collapse-body">
                  <div class="lumen-dirty-list">
                    ${files
                      .slice(0, 16)
                      .map((f) => `<span class="lumen-dirty-chip is-neutral" title="${esc(f)}">${esc(f)}</span>`)
                      .join("")}
                    ${files.length > 16 ? `<span class="lumen-dirty-chip is-more">+${files.length - 16} 更多</span>` : ""}
                  </div>
                </div>
              </details>`
            : ""
        }
      </section>

      <section class="lumen-card">
        <div class="lumen-card-head">
          <span class="lumen-card-title">用户需求 (${reqs.length})</span>
          ${renderFilterPillsHtml(reqs, reqFilter)}
        </div>
        <form class="lumen-add-form" data-add-req-form>
          <div class="lumen-add-row">
            <input class="lumen-input" type="text" data-add-req-input placeholder="添加会话级需求标题…" autocomplete="off" />
            <button type="submit" class="lumen-add-btn">${ICONS.plus}<span>添加</span></button>
          </div>
          <input class="lumen-input is-sub" type="text" data-add-req-detail placeholder="补充说明（可选）" autocomplete="off" />
        </form>
        ${renderRequirementsHtml(reqs, reqFilter, editingId)}
      </section>

      <section class="lumen-card">
        <div class="lumen-card-head">
          <span class="lumen-card-title">工作轨迹 (${trail.length})</span>
          ${
            trail.length
              ? confirmClear
                ? `<div class="lumen-confirm-group">
                    <button type="button" class="lumen-link-btn" data-cancel-clear-trail>取消</button>
                    <button type="button" class="lumen-link-btn is-danger-solid" data-clear-trail data-confirm="1">确认清空</button>
                  </div>`
                : `<button type="button" class="lumen-link-btn is-danger" data-clear-trail>清空</button>`
              : ""
          }
        </div>
        <form class="lumen-add-row" data-add-trail-form>
          <input class="lumen-input" type="text" data-add-trail-input placeholder="记录当前会话进展或决定…" autocomplete="off" />
          <button type="submit" class="lumen-add-btn">记录</button>
        </form>
        ${renderEditAttribution(data.edit_attribution)}
        ${renderTrailHtml(trail)}
      </section>
    `;

    shell.bodyEl.querySelector("[data-files-collapse]")?.addEventListener("toggle", (e) => {
      filesOpen = Boolean(e.currentTarget.open);
    });

    shell.bodyEl.querySelector("[data-save-goal]")?.addEventListener("click", async () => {
      const goal = shell.bodyEl.querySelector("[data-goal-input]")?.value ?? "";
      const summary = shell.bodyEl.querySelector("[data-summary-input]")?.value ?? "";
      try {
        shell.setStatus("正在保存目标与摘要…");
        data = await lumen.setSessionGoal({ session_id: sid, cwd: cwdStr, goal, summary });
        shell.setStatus("目标与摘要已保存", "ok");
        paint();
      } catch (err) {
        shell.setStatus(`保存失败：${err?.message || err}`, "error");
      }
    });

    shell.bodyEl.querySelector("[data-add-req-form]")?.addEventListener("submit", async (e) => {
      e.preventDefault();
      const titleInput = shell.bodyEl.querySelector("[data-add-req-input]");
      const detailInput = shell.bodyEl.querySelector("[data-add-req-detail]");
      const reqTitle = String(titleInput?.value || "").trim();
      const reqDetail = String(detailInput?.value || "").trim();
      if (!reqTitle) return;
      try {
        shell.setStatus("正在添加需求…");
        data = await lumen.upsertSessionRequirement({
          session_id: sid,
          cwd: cwdStr,
          title: reqTitle,
          detail: reqDetail,
          status: "active",
        });
        shell.setStatus("需求已添加", "ok");
        paint();
      } catch (err) {
        shell.setStatus(`添加失败：${err?.message || err}`, "error");
      }
    });

    bindSharedInteractions({
      container: shell.bodyEl,
      getReqs: () => (Array.isArray(data?.requirements) ? data.requirements : []),
      setFilter: (next) => {
        reqFilter = next;
      },
      setEditingId: (next) => {
        editingId = next;
      },
      setConfirmClear: (next) => {
        confirmClear = next;
      },
      onToggleReq: async (target) => {
        const nextStatus = NEXT_STATUS[target.status] || "active";
        try {
          shell.setStatus("正在更新状态…");
          data = await lumen.upsertSessionRequirement({
            session_id: sid,
            cwd: cwdStr,
            id: target.id,
            title: target.title,
            detail: target.detail,
            status: nextStatus,
          });
          shell.setStatus(`已切换为${STATUS_LABEL[nextStatus]}`, "ok");
          paint();
        } catch (err) {
          shell.setStatus(`更新失败：${err?.message || err}`, "error");
        }
      },
      onSaveReqEdit: async (target, title, detail) => {
        try {
          shell.setStatus("正在保存需求修改…");
          data = await lumen.upsertSessionRequirement({
            session_id: sid,
            cwd: cwdStr,
            id: target.id,
            title,
            detail,
            status: target.status || "active",
          });
          editingId = null;
          shell.setStatus("需求已更新", "ok");
          paint();
        } catch (err) {
          shell.setStatus(`更新失败：${err?.message || err}`, "error");
        }
      },
      onDeleteReq: async (id) => {
        try {
          shell.setStatus("正在删除需求…");
          data = await lumen.deleteSessionRequirement({ session_id: sid, cwd: cwdStr, id });
          if (editingId === id) editingId = null;
          shell.setStatus("需求已删除", "ok");
          paint();
        } catch (err) {
          shell.setStatus(`删除失败：${err?.message || err}`, "error");
        }
      },
      onAddTrail: async (title) => {
        try {
          shell.setStatus("正在记录会话轨迹…");
          data = await lumen.recordSessionTrail({
            session_id: sid,
            cwd: cwdStr,
            kind: "manual",
            actor: "user",
            title,
            detail: "",
            files: [],
          });
          shell.setStatus("轨迹已记录", "ok");
          paint();
        } catch (err) {
          shell.setStatus(`记录失败：${err?.message || err}`, "error");
        }
      },
      onClearTrail: async () => {
        try {
          shell.setStatus("正在清空轨迹…");
          data = await lumen.clearSessionTrail(sid, cwdStr);
          shell.setStatus("轨迹已清空", "ok");
          paint();
        } catch (err) {
          shell.setStatus(`清空失败：${err?.message || err}`, "error");
        }
      },
      repaint: paint,
    });
  };

  aiBtn?.addEventListener("click", async () => {
    if (!lumen.synthesizeSession) return;
    aiBtn.disabled = true;
    aiBtn.classList.add("is-loading");
    try {
      const modelHint = shell.getSelectedModel();
      shell.setStatus(modelHint ? `正在调用 ${modelHint} 合成会话状态…` : "正在调用默认模型合成会话状态…");
      data = await lumen.synthesizeSession(sid, cwdStr, undefined, true);
      if (!shell.isAlive()) return;
      shell.setStatus("AI 填充已完成", "ok");
      paint();
    } catch (err) {
      if (!shell.isAlive()) return;
      shell.setStatus(`AI 填充失败：${err?.message || err}`, "error");
    } finally {
      aiBtn.disabled = false;
      aiBtn.classList.remove("is-loading");
    }
  });

  const loadSession = async (statusMsg = "会话状态已同步") => {
    const [sessionData, settingsState] = await Promise.all([
      lumen.getSessionState(sid, cwdStr),
      lumen.getState ? lumen.getState(cwdStr || undefined).catch(() => null) : Promise.resolve(null),
    ]);
    if (!shell.isAlive()) return;
    data = sessionData;
    if (settingsState?.settings) {
      fillMode = normalizeFillMode(settingsState.settings.fill_mode ?? fillMode);
      shell.syncModel(settingsState.settings.synthesis_model ?? "", settingsState.settings);
    }
    shell.setStatus(statusMsg, "ok");
    paint();
  };

  refreshBtn?.addEventListener("click", async () => {
    refreshBtn.disabled = true;
    refreshBtn.classList.add("is-spinning");
    try {
      shell.setStatus("正在刷新会话状态…");
      await loadSession("会话状态已刷新");
    } catch (err) {
      if (!shell.isAlive()) return;
      shell.setStatus(`刷新失败：${err?.message || err}`, "error");
    } finally {
      refreshBtn.disabled = false;
      refreshBtn.classList.remove("is-spinning");
    }
  });

  try {
    await loadSession("会话状态已同步");
  } catch (err) {
    if (!shell.isAlive()) return;
    shell.bodyEl.innerHTML = `<div class="lumen-notice">读取会话级 Lumen 失败：${esc(err?.message || String(err))}</div>`;
    shell.setStatus("加载失败", "error");
  }
}

ensureGlobalListeners();
