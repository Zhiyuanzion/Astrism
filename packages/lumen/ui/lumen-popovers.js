// Dual-layer Lumen right-side docked sidebar panel (#lumen-panel) inside .harness-workspace
// (Project-level & Session-level), matching #galaxia-panel's exact visual style.
import { getService } from "astrism/scripts/plugins/services.js";
import { escapeHtml as esc } from "astrism/scripts/store.js";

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

const ICONS = {
  lumen: `<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="4.2"/><path d="M12 2.5v2.4M12 19.1v2.4M2.5 12h2.4M19.1 12h2.4M5.3 5.3l1.7 1.7M17 17l1.7 1.7M18.7 5.3L17 7M7 17l-1.7 1.7"/></svg>`,
  close: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>`,
  refresh: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M20.5 12a8.5 8.5 0 1 1-2.5-6"/><polyline points="20.5 3.5 20.5 8.5 15.5 8.5"/></svg>`,
  edit: `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 20h9"/><path d="M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4Z"/></svg>`,
  trash: `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="3 6 5 6 21 6"/><path d="M19 6l-1 14H6L5 6"/><path d="M10 11v6"/><path d="M14 11v6"/><path d="M9 6V4h6v2"/></svg>`,
  plus: `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true"><line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/></svg>`,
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

function formatRelative(atMs) {
  const ts = Number(atMs) || 0;
  if (!ts) return "";
  const diffSec = Math.max(0, Math.floor((Date.now() - ts) / 1000));
  if (diffSec < 60) return "刚刚";
  if (diffSec < 3600) return `${Math.floor(diffSec / 60)}m 前`;
  if (diffSec < 86400) return `${Math.floor(diffSec / 3600)}h 前`;
  return `${Math.floor(diffSec / 86400)}d 前`;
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
  const refreshLabel = layer === "project" ? "刷新项目摘要" : "刷新会话摘要";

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
      <button type="button" class="library-icon lumen-head-icon-btn" data-lumen-refresh title="${refreshLabel}" aria-label="${refreshLabel}">${ICONS.refresh}</button>
      <button type="button" class="library-icon lumen-head-icon-btn" data-lumen-close title="关闭 Lumen (Esc)" aria-label="关闭 Lumen">${ICONS.close}</button>
    </header>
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
  const closeBtn = panel.querySelector("[data-lumen-close]");

  if (anchorEl?.setAttribute) anchorEl.setAttribute("aria-expanded", "true");
  requestAnimationFrame(() => {
    if (closeBtn?.isConnected) closeBtn.focus({ preventScroll: true });
  });

  let closed = false;

  const setStatus = (msg, tone = "") => {
    const node = panel.querySelector("[data-lumen-status]");
    if (!node) return;
    node.textContent = msg;
    node.className = `lumen-foot-status${tone ? ` is-${tone}` : ""}`;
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

  document.addEventListener("keydown", onKeyDown, true);

  const cleanup = ({ restoreFocus = true } = {}) => {
    if (closed) return;
    closed = true;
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
      : allReqs.filter((r) => (r.status || "active") === activeFilter);

  if (!filtered.length) {
    return `<div class="lumen-empty">当前筛选「${esc(STATUS_LABEL[activeFilter] || activeFilter)}」下暂无需求</div>`;
  }

  return `<div class="lumen-req-list">${filtered
    .map((req) => {
      const status = Object.hasOwn(STATUS_LABEL, req.status || "active") ? (req.status || "active") : "other";
      if (editingId === req.id) {
        return `<form class="lumen-req-item is-editing is-${status}" data-req-edit-form="${esc(req.id)}">
          <div class="lumen-req-edit-fields">
            <input class="lumen-input" type="text" data-req-edit-title value="${esc(req.title || "")}" placeholder="需求标题" required autocomplete="off" />
            <textarea class="lumen-textarea is-compact" data-req-edit-detail placeholder="说明与进展（可选）">${esc(req.detail || "")}</textarea>
          </div>
          <div class="lumen-req-edit-actions">
            <span class="lumen-req-edit-hint">Enter 保存 · Esc 取消</span>
            <button type="button" class="lumen-btn-ghost" data-req-edit-cancel>取消</button>
            <button type="submit" class="lumen-save-btn">保存</button>
          </div>
        </form>`;
      }
      return `<div class="lumen-req-item is-${status}" data-req-id="${esc(req.id)}">
        <button type="button" class="lumen-req-toggle is-${status}" data-req-toggle="${esc(req.id)}" title="点击切换状态：进行中 → 已完成 → 已暂停">${esc(STATUS_LABEL[status] || req.status)}</button>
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

function bindSharedInteractions({
  container,
  getReqs,
  setFilter,
  setEditingId,
  onToggleReq,
  onSaveReqEdit,
  onDeleteReq,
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

}

function mountMemo(shell, cwd, sid = "") {
  const service = getService("lumen");
  const { bodyEl, isAlive, setStatus } = shell;
  if (!service) {
    bodyEl.innerHTML = '<div class="lumen-notice">Lumen 未启用</div>';
    return { refresh: async () => {} };
  }
  const session = Boolean(sid);
  const scope = session ? { cwd, session_id: sid } : { cwd };
  const read = () => session ? service.getSessionState(sid, cwd) : service.getState(cwd);
  const saveSummary = (summary) => session ? service.setSessionSummary({ ...scope, summary }) : service.setSummary({ ...scope, summary });
  const upsert = fields => service[session ? "upsertSessionRequirement" : "upsertRequirement"]({ ...scope, ...fields });
  const remove = id => service[session ? "deleteSessionRequirement" : "deleteRequirement"]({ ...scope, id });
  let filter = "all", editing = null, snapshot, summaryDraft = null;
  let request = 0;
  async function update(operation, label) {
    const id = ++request;
    try {
      const next = await operation();
      if (!isAlive() || id !== request) return;
      snapshot = next;
      paint();
      setStatus(label, "ok");
    } catch (err) {
      if (!isAlive() || id !== request) return;
      setStatus(String(err?.message || err), "error");
      if (!snapshot) bodyEl.innerHTML = '<div class="lumen-notice">读取失败，请刷新重试</div>';
    }
  }
  function paint() {
    const summary = (session ? snapshot.summary : snapshot.project_status?.summary) || "";
    const reqs = (session ? snapshot.requirements : snapshot.user_requirements) || [];
    const scopeLabel = session ? "会话" : "项目";
    bodyEl.innerHTML = `
      <section class="lumen-card"><div class="lumen-card-head"><span class="lumen-card-title">${scopeLabel}摘要</span></div>
        <form class="lumen-field-group" data-summary-form>
          <textarea class="lumen-textarea" aria-label="${scopeLabel}摘要" data-summary-input>${esc(summaryDraft ?? summary)}</textarea>
          <div class="lumen-field-foot"><button class="lumen-save-btn" type="submit">保存摘要</button></div>
        </form>
      </section>
      <section class="lumen-card"><div class="lumen-card-head"><span class="lumen-card-title">需求 (${reqs.length})</span>${renderFilterPillsHtml(reqs, filter)}</div>
        <form class="lumen-add-form" data-add-req-form><div class="lumen-add-row">
          <input class="lumen-input" data-add-req-input aria-label="需求标题" placeholder="添加需求…" required autocomplete="off">
          <button type="submit" class="lumen-add-btn">${ICONS.plus}添加</button></div>
          <input class="lumen-input is-sub" data-add-req-detail aria-label="说明与进展" placeholder="说明与进展（可选）">
        </form>${renderRequirementsHtml(reqs, filter, editing)}
      </section>${renderEditAttribution(snapshot.edit_attribution)}`;
    bodyEl.querySelector("[data-summary-input]").oninput = e => { summaryDraft = e.target.value; };
    bodyEl.querySelector("[data-summary-form]").onsubmit = e => {
      e.preventDefault();
      const value = bodyEl.querySelector("[data-summary-input]").value;
      void update(async () => {
        const next = await saveSummary(value);
        if (summaryDraft === value) summaryDraft = null;
        return next;
      }, "摘要已保存");
    };
    bodyEl.querySelector("[data-add-req-form]").onsubmit = e => {
      e.preventDefault();
      const title = bodyEl.querySelector("[data-add-req-input]").value.trim();
      if (title) void update(() => upsert({ title, detail: bodyEl.querySelector("[data-add-req-detail]").value, status: "active" }), "需求已添加");
    };
    bindSharedInteractions({
      container: bodyEl, getReqs: () => reqs, setFilter: f => { filter = f; },
      setEditingId: id => { editing = id; }, repaint: paint,
      onToggleReq: r => update(() => upsert({id: r.id, title: r.title, detail: r.detail, status: Object.hasOwn(NEXT_STATUS, r.status || "active") ? NEXT_STATUS[r.status || "active"] : "active"}), "状态已更新"),
      onSaveReqEdit: (r,title,detail) => update(async () => {
        const next = await upsert({ id:r.id, title, detail, status:r.status });
        editing = null; return next;
      }, "需求已保存"),
      onDeleteReq: id => update(() => remove(id), "需求已删除"),
    });
  }
  const refresh = () => update(read, "已刷新");
  shell.el.querySelector("[data-lumen-refresh]")?.addEventListener("click", refresh);
  void refresh();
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
  containerEl.innerHTML = `
    <div class="lumen-embedded" data-lumen-embedded>
      <div class="lumen-panel-toolbar lumen-embedded-toolbar">
        <button type="button" class="library-icon lumen-head-icon-btn" data-lumen-refresh title="刷新项目摘要" aria-label="刷新项目摘要">${ICONS.refresh}</button>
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
  const ctrl = mountMemo({ el: root, bodyEl: root.querySelector(".lumen-panel-body"),
    isAlive: () => root.isConnected,
    setStatus: (message,tone) => {
      const node = root.querySelector("[data-lumen-status]");
      node.textContent = message; node.className = "lumen-foot-status is-" + tone;
    },
  }, path);
  return { refresh: ctrl.refresh, destroy: () => root.remove() };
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

  mountMemo(shell, path);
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
  mountMemo(shell, cwdStr, sid);
}

ensureGlobalListeners();
