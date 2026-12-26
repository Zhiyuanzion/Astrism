// Dual-layer Lumen anchored floating popovers (Project-level & Session-level).
import { getService } from "../plugins/services.js";
import { escapeHtml as esc } from "../store.js";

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

const ICONS = {
  refresh: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M20.5 12a8.5 8.5 0 1 1-2.5-6"/><polyline points="20.5 3.5 20.5 8.5 15.5 8.5"/></svg>`,
  settings: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33h.01a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82v.01a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/></svg>`,
  close: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><line x1="6" y1="6" x2="18" y2="18"/><line x1="18" y1="6" x2="6" y2="18"/></svg>`,
  starmap: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="8.5" stroke-dasharray="3.5 2.5" opacity="0.65"/><path d="M12 6.8l1.2 3.9 3.9 1.3-3.9 1.3-1.2 3.9-1.2-3.9-3.9-1.3 3.9-1.3Z"/></svg>`,
};

let activeController = null;
let openSeq = 0;

function formatRelative(atMs) {
  const ts = Number(atMs) || 0;
  if (!ts) return "";
  const diffSec = Math.max(0, Math.floor((Date.now() - ts) / 1000));
  if (diffSec < 60) return "刚刚";
  if (diffSec < 3600) return `${Math.floor(diffSec / 60)}m 前`;
  if (diffSec < 86400) return `${Math.floor(diffSec / 3600)}h 前`;
  return `${Math.floor(diffSec / 86400)}d 前`;
}

function positionPopover(popover, anchorEl, preferSide = "bottom") {
  if (!popover || !anchorEl) return;
  const rect = anchorEl.getBoundingClientRect();
  const popRect = popover.getBoundingClientRect();
  const vw = window.innerWidth;
  const vh = window.innerHeight;
  const margin = 12;
  const gap = 8;

  let left;
  let top;

  if (preferSide === "right") {
    left = rect.right + gap;
    if (left + popRect.width > vw - margin) {
      left = Math.max(margin, rect.left - popRect.width - gap);
    }
    top = rect.top - 4;
  } else {
    left = rect.right - popRect.width;
    if (left < margin) left = rect.left;
    top = rect.bottom + gap;
    if (top + popRect.height > vh - margin && rect.top - popRect.height - gap >= margin) {
      top = rect.top - popRect.height - gap;
    }
  }

  left = Math.max(margin, Math.min(left, vw - popRect.width - margin));
  top = Math.max(margin, Math.min(top, vh - popRect.height - margin));
  popover.style.left = `${Math.round(left)}px`;
  popover.style.top = `${Math.round(top)}px`;
}

export function closeLumenPopover() {
  if (!activeController) return;
  const ctrl = activeController;
  activeController = null;
  ctrl.cleanup();
}

function mountPopoverShell({ anchorEl, layer, title, subtitle, preferSide }) {
  if (activeController && activeController.anchorEl === anchorEl && activeController.layer === layer) {
    closeLumenPopover();
    return null;
  }
  closeLumenPopover();

  const seq = ++openSeq;
  const el = document.createElement("div");
  el.className = "lumen-popover";
  el.setAttribute("role", "dialog");
  el.setAttribute("aria-label", `${layer === "project" ? "项目级" : "会话级"} Lumen：${title}`);
  el.dataset.lumenLayer = layer;
  el.innerHTML = `
    <div class="lumen-popover-head">
      <div class="lumen-popover-title-wrap">
        <div class="lumen-popover-title-row">
          <span class="lumen-layer-pill is-${layer}">${layer === "project" ? "项目级" : "会话级"}</span>
          <span class="lumen-popover-title">${esc(title)}</span>
        </div>
        ${subtitle ? `<div class="lumen-popover-sub" title="${esc(subtitle)}">${esc(subtitle)}</div>` : ""}
      </div>
      <div class="lumen-popover-actions">
        ${layer === "project" ? `<button type="button" class="lumen-icon-btn" data-lumen-refresh title="刷新 Git 状态" aria-label="刷新 Git 状态">${ICONS.refresh}</button>` : ""}
        <button type="button" class="lumen-icon-btn" data-lumen-starmap title="${layer === "project" ? "打开项目星图" : "打开会话星图"}" aria-label="${layer === "project" ? "打开项目星图" : "打开会话星图"}">${ICONS.starmap}</button>
        <button type="button" class="lumen-icon-btn" data-lumen-settings title="Lumen 设置" aria-label="Lumen 设置">${ICONS.settings}</button>
        <button type="button" class="lumen-icon-btn" data-lumen-close title="关闭 (Esc)" aria-label="关闭">${ICONS.close}</button>
      </div>
    </div>
    <div class="lumen-popover-body"><div class="lumen-empty">正在加载 Lumen 状态…</div></div>
    <div class="lumen-popover-foot">
      <span class="lumen-popover-status" data-lumen-status>就绪</span>
      <span class="lumen-popover-status">Esc 关闭</span>
    </div>
  `;

  document.body.appendChild(el);
  if (anchorEl?.setAttribute) anchorEl.setAttribute("aria-expanded", "true");
  positionPopover(el, anchorEl, preferSide);

  let closed = false;
  const onPointerDown = (e) => {
    if (el.contains(e.target)) return;
    if (anchorEl && (anchorEl === e.target || anchorEl.contains(e.target))) return;
    closeLumenPopover();
  };
  const onKeyDown = (e) => {
    if (e.key === "Escape" && !e.isComposing) {
      e.preventDefault();
      e.stopPropagation();
      closeLumenPopover();
    }
  };
  const onResize = () => {
    if (!anchorEl?.isConnected) {
      closeLumenPopover();
      return;
    }
    positionPopover(el, anchorEl, preferSide);
  };

  document.addEventListener("pointerdown", onPointerDown, true);
  document.addEventListener("keydown", onKeyDown, true);
  window.addEventListener("resize", onResize);

  const cleanup = () => {
    if (closed) return;
    closed = true;
    document.removeEventListener("pointerdown", onPointerDown, true);
    document.removeEventListener("keydown", onKeyDown, true);
    window.removeEventListener("resize", onResize);
    if (anchorEl?.setAttribute && anchorEl.isConnected) {
      anchorEl.setAttribute("aria-expanded", "false");
    }
    el.remove();
  };

  activeController = { anchorEl, layer, el, cleanup };

  el.querySelector("[data-lumen-close]")?.addEventListener("click", closeLumenPopover);

  const setStatus = (msg) => {
    const node = el.querySelector("[data-lumen-status]");
    if (node) node.textContent = msg;
  };

  const reposition = () => positionPopover(el, anchorEl, preferSide);

  return {
    el,
    seq,
    isAlive: () => !closed && openSeq === seq,
    bodyEl: el.querySelector(".lumen-popover-body"),
    setStatus,
    reposition,
  };
}

function renderRequirementsHtml(items) {
  if (!items.length) {
    return `<div class="lumen-empty">暂无需求记录，在上方输入即可添加</div>`;
  }
  return `<div class="lumen-list">${items
    .map((req) => {
      const status = ["active", "done", "paused"].includes(req.status) ? req.status : "active";
      return `<div class="lumen-req-item is-${status}" data-req-id="${esc(req.id)}">
        <button type="button" class="lumen-req-toggle is-${status}" data-req-toggle="${esc(req.id)}" title="点击切换状态：进行中 → 已完成 → 已暂停">${esc(STATUS_LABEL[status])}</button>
        <div class="lumen-req-content">
          <div class="lumen-req-title">${esc(req.title)}</div>
          ${req.detail ? `<div class="lumen-req-detail">${esc(req.detail)}</div>` : ""}
        </div>
        <button type="button" class="lumen-del-btn" data-req-del="${esc(req.id)}" title="删除需求" aria-label="删除需求">×</button>
      </div>`;
    })
    .join("")}</div>`;
}

function renderTrailHtml(items) {
  if (!items.length) {
    return `<div class="lumen-empty">暂无工作轨迹</div>`;
  }
  return `<div class="lumen-list">${items
    .slice(0, 12)
    .map((ev) => {
      const files = Array.isArray(ev.files) ? ev.files.slice(0, 3) : [];
      return `<div class="lumen-trail-item">
        <div class="lumen-trail-top">
          <span class="lumen-trail-kind">${esc(ev.kind || "manual")}</span>
          <span>${esc(ev.actor || "system")}</span>
          <span class="lumen-trail-time">${esc(formatRelative(ev.at_ms))}</span>
        </div>
        <div class="lumen-trail-title">${esc(ev.title || "")}</div>
        ${files.length ? `<div class="lumen-trail-files">${files.map((f) => `<span class="lumen-file-chip" title="${esc(f)}">${esc(f)}</span>`).join("")}</div>` : ""}
      </div>`;
    })
    .join("")}</div>`;
}

function dispatchStarMap(detail) {
  window.dispatchEvent(new CustomEvent("galaxia:open-starmap", { detail }));
}

export async function openProjectLumenPopover(anchorEl, projectPath, projectName = "") {
  const path = String(projectPath || "").trim();
  if (!path) return;
  const label = String(projectName || path.split(/[\\/]/).filter(Boolean).pop() || path);
  const shell = mountPopoverShell({
    anchorEl,
    layer: "project",
    title: label,
    subtitle: path,
    preferSide: "right",
  });
  if (!shell) return;

  const lumen = getService("lumen");
  shell.el.querySelector("[data-lumen-starmap]")?.addEventListener("click", () => {
    closeLumenPopover();
    dispatchStarMap({ level: "project", projectPath: path, projectName: label });
  });
  shell.el.querySelector("[data-lumen-settings]")?.addEventListener("click", () => {
    closeLumenPopover();
    lumen?.openSettings?.();
  });

  if (!lumen) {
    shell.bodyEl.innerHTML = `<div class="lumen-notice">Lumen 插件未启用，请在插件管理中开启后再查看项目级状态。</div>`;
    shell.setStatus("插件未启用");
    shell.reposition();
    return;
  }

  let data = null;
  const refreshBtn = shell.el.querySelector("[data-lumen-refresh]");

  const paint = () => {
    if (!shell.isAlive() || !data) return;
    const ps = data.project_status || {};
    const branch = ps.branch || "";
    const dirtyFiles = Array.isArray(ps.dirty_files) ? ps.dirty_files : [];
    const reqs = Array.isArray(data.user_requirements) ? data.user_requirements : [];
    const trail = Array.isArray(data.work_trail) ? data.work_trail : [];

    shell.bodyEl.innerHTML = `
      <div class="lumen-meta-strip">
        <span class="lumen-badge is-mono">${branch ? `⎇ ${esc(branch)}` : "未检测到 Git 分支"}</span>
        <span class="lumen-badge ${dirtyFiles.length ? "is-warn" : "is-ok"}">${dirtyFiles.length ? `${dirtyFiles.length} 个改动` : "工作区干净"}</span>
        <span class="lumen-badge is-accent">${reqs.filter((r) => r.status === "active").length} 项进行中</span>
      </div>

      <section class="lumen-section">
        <div class="lumen-section-head">
          <span class="lumen-section-label">项目摘要</span>
          ${ps.manual_summary ? `<button type="button" class="lumen-link-btn" data-reset-summary title="恢复根据 Git 与需求自动生成">恢复自动</button>` : `<span class="lumen-popover-status">自动生成</span>`}
        </div>
        <textarea class="lumen-textarea" data-summary-input placeholder="输入项目当前状态摘要…">${esc(ps.summary || "")}</textarea>
        <div class="lumen-field-foot">
          <span>${ps.manual_summary ? "手动摘要" : "自动摘要"}</span>
          <button type="button" class="lumen-save-btn" data-save-summary>保存摘要</button>
        </div>
      </section>

      <section class="lumen-section">
        <div class="lumen-section-head">
          <span class="lumen-section-label">项目需求 (${reqs.length})</span>
        </div>
        <form class="lumen-add-row" data-add-req-form>
          <input class="lumen-input" type="text" data-add-req-input placeholder="添加项目级需求…" autocomplete="off" />
          <button type="submit" class="lumen-add-btn">添加</button>
        </form>
        ${renderRequirementsHtml(reqs)}
      </section>

      <section class="lumen-section">
        <div class="lumen-section-head">
          <span class="lumen-section-label">近期工作轨迹 (${trail.length})</span>
          ${trail.length ? `<button type="button" class="lumen-link-btn is-danger" data-clear-trail>清空</button>` : ""}
        </div>
        ${renderTrailHtml(trail)}
      </section>
    `;

    shell.bodyEl.querySelector("[data-save-summary]")?.addEventListener("click", async () => {
      const val = shell.bodyEl.querySelector("[data-summary-input]")?.value ?? "";
      try {
        shell.setStatus("正在保存摘要…");
        data = await lumen.setSummary({ cwd: path, summary: val, manual: Boolean(val.trim()) });
        shell.setStatus("摘要已保存");
        paint();
      } catch (err) {
        shell.setStatus(`保存失败：${err?.message || err}`);
      }
    });

    shell.bodyEl.querySelector("[data-reset-summary]")?.addEventListener("click", async () => {
      try {
        shell.setStatus("正在恢复自动摘要…");
        data = await lumen.setSummary({ cwd: path, summary: "", manual: false });
        shell.setStatus("已恢复自动摘要");
        paint();
      } catch (err) {
        shell.setStatus(`操作失败：${err?.message || err}`);
      }
    });

    shell.bodyEl.querySelector("[data-add-req-form]")?.addEventListener("submit", async (e) => {
      e.preventDefault();
      const input = shell.bodyEl.querySelector("[data-add-req-input]");
      const title = String(input?.value || "").trim();
      if (!title) return;
      try {
        shell.setStatus("正在添加需求…");
        data = await lumen.upsertRequirement({ cwd: path, title, status: "active" });
        shell.setStatus("需求已添加");
        paint();
      } catch (err) {
        shell.setStatus(`添加失败：${err?.message || err}`);
      }
    });

    shell.bodyEl.querySelectorAll("[data-req-toggle]").forEach((btn) => {
      btn.addEventListener("click", async () => {
        const id = btn.dataset.reqToggle;
        const target = (data?.user_requirements || []).find((r) => r.id === id);
        if (!target) return;
        const nextStatus = NEXT_STATUS[target.status] || "active";
        try {
          shell.setStatus("正在更新状态…");
          data = await lumen.upsertRequirement({
            cwd: path,
            id: target.id,
            title: target.title,
            detail: target.detail,
            status: nextStatus,
          });
          shell.setStatus(`已切换为${STATUS_LABEL[nextStatus]}`);
          paint();
        } catch (err) {
          shell.setStatus(`更新失败：${err?.message || err}`);
        }
      });
    });

    shell.bodyEl.querySelectorAll("[data-req-del]").forEach((btn) => {
      btn.addEventListener("click", async () => {
        const id = btn.dataset.reqDel;
        try {
          shell.setStatus("正在删除需求…");
          data = await lumen.deleteRequirement({ cwd: path, id });
          shell.setStatus("需求已删除");
          paint();
        } catch (err) {
          shell.setStatus(`删除失败：${err?.message || err}`);
        }
      });
    });

    shell.bodyEl.querySelector("[data-clear-trail]")?.addEventListener("click", async () => {
      try {
        shell.setStatus("正在清空轨迹…");
        data = await lumen.clearTrail(path);
        shell.setStatus("轨迹已清空");
        paint();
      } catch (err) {
        shell.setStatus(`清空失败：${err?.message || err}`);
      }
    });

    shell.reposition();
  };

  refreshBtn?.addEventListener("click", async () => {
    refreshBtn.disabled = true;
    refreshBtn.classList.add("is-spinning");
    try {
      shell.setStatus("正在刷新 Git 状态…");
      data = await lumen.refreshProject(path);
      shell.setStatus("Git 状态已刷新");
      paint();
    } catch (err) {
      shell.setStatus(`刷新失败：${err?.message || err}`);
    } finally {
      refreshBtn.disabled = false;
      refreshBtn.classList.remove("is-spinning");
    }
  });

  try {
    data = await lumen.getState(path);
    if (!shell.isAlive()) return;
    shell.setStatus("项目状态已同步");
    paint();
  } catch (err) {
    if (!shell.isAlive()) return;
    shell.bodyEl.innerHTML = `<div class="lumen-notice">读取项目级 Lumen 失败：${esc(err?.message || String(err))}</div>`;
    shell.setStatus("加载失败");
    shell.reposition();
  }
}

export async function openSessionLumenPopover(anchorEl, sessionId, cwd = "", sessionTitle = "") {
  const sid = String(sessionId || "").trim();
  if (!sid) return;
  const title = String(sessionTitle || sid);
  const subtitle = cwd ? `${cwd} · ${sid}` : sid;
  const shell = mountPopoverShell({
    anchorEl,
    layer: "session",
    title,
    subtitle,
    preferSide: "bottom",
  });
  if (!shell) return;

  const lumen = getService("lumen");
  shell.el.querySelector("[data-lumen-starmap]")?.addEventListener("click", () => {
    closeLumenPopover();
    dispatchStarMap({ level: "session", sessionId: sid, projectPath: String(cwd || ""), sessionTitle: title });
  });
  shell.el.querySelector("[data-lumen-settings]")?.addEventListener("click", () => {
    closeLumenPopover();
    lumen?.openSettings?.();
  });

  if (!lumen) {
    shell.bodyEl.innerHTML = `<div class="lumen-notice">Lumen 插件未启用，请在插件管理中开启后再查看会话级状态。</div>`;
    shell.setStatus("插件未启用");
    shell.reposition();
    return;
  }

  let data = null;

  const paint = () => {
    if (!shell.isAlive() || !data) return;
    const reqs = Array.isArray(data.requirements) ? data.requirements : [];
    const trail = Array.isArray(data.trail) ? data.trail : [];
    const files = Array.isArray(data.files) ? data.files : [];

    shell.bodyEl.innerHTML = `
      <div class="lumen-meta-strip">
        <span class="lumen-badge is-accent">${reqs.filter((r) => r.status === "active").length} 项进行中</span>
        <span class="lumen-badge">${trail.length} 条轨迹</span>
        ${files.length ? `<span class="lumen-badge is-mono">${files.length} 个关联文件</span>` : ""}
      </div>

      <section class="lumen-section">
        <div class="lumen-section-head">
          <span class="lumen-section-label">会话目标与摘要</span>
        </div>
        <input class="lumen-input" type="text" data-goal-input placeholder="当前会话要完成的核心目标…" value="${esc(data.goal || "")}" />
        <textarea class="lumen-textarea" data-summary-input placeholder="当前进展、关键决定或待确认事项…">${esc(data.summary || "")}</textarea>
        <div class="lumen-field-foot">
          <span>仅保存在当前会话</span>
          <button type="button" class="lumen-save-btn" data-save-goal>保存目标/摘要</button>
        </div>
      </section>

      <section class="lumen-section">
        <div class="lumen-section-head">
          <span class="lumen-section-label">会话需求 (${reqs.length})</span>
        </div>
        <form class="lumen-add-row" data-add-req-form>
          <input class="lumen-input" type="text" data-add-req-input placeholder="添加会话级需求…" autocomplete="off" />
          <button type="submit" class="lumen-add-btn">添加</button>
        </form>
        ${renderRequirementsHtml(reqs)}
      </section>

      <section class="lumen-section">
        <div class="lumen-section-head">
          <span class="lumen-section-label">会话工作轨迹 (${trail.length})</span>
          ${trail.length ? `<button type="button" class="lumen-link-btn is-danger" data-clear-trail>清空</button>` : ""}
        </div>
        ${renderTrailHtml(trail)}
      </section>
    `;

    shell.bodyEl.querySelector("[data-save-goal]")?.addEventListener("click", async () => {
      const goal = shell.bodyEl.querySelector("[data-goal-input]")?.value ?? "";
      const summary = shell.bodyEl.querySelector("[data-summary-input]")?.value ?? "";
      try {
        shell.setStatus("正在保存目标与摘要…");
        data = await lumen.setSessionGoal({ session_id: sid, cwd: String(cwd || ""), goal, summary });
        shell.setStatus("已保存");
        paint();
      } catch (err) {
        shell.setStatus(`保存失败：${err?.message || err}`);
      }
    });

    shell.bodyEl.querySelector("[data-add-req-form]")?.addEventListener("submit", async (e) => {
      e.preventDefault();
      const input = shell.bodyEl.querySelector("[data-add-req-input]");
      const reqTitle = String(input?.value || "").trim();
      if (!reqTitle) return;
      try {
        shell.setStatus("正在添加需求…");
        data = await lumen.upsertSessionRequirement({
          session_id: sid,
          cwd: String(cwd || ""),
          title: reqTitle,
          status: "active",
        });
        shell.setStatus("需求已添加");
        paint();
      } catch (err) {
        shell.setStatus(`添加失败：${err?.message || err}`);
      }
    });

    shell.bodyEl.querySelectorAll("[data-req-toggle]").forEach((btn) => {
      btn.addEventListener("click", async () => {
        const id = btn.dataset.reqToggle;
        const target = (data?.requirements || []).find((r) => r.id === id);
        if (!target) return;
        const nextStatus = NEXT_STATUS[target.status] || "active";
        try {
          shell.setStatus("正在更新状态…");
          data = await lumen.upsertSessionRequirement({
            session_id: sid,
            cwd: String(cwd || ""),
            id: target.id,
            title: target.title,
            detail: target.detail,
            status: nextStatus,
          });
          shell.setStatus(`已切换为${STATUS_LABEL[nextStatus]}`);
          paint();
        } catch (err) {
          shell.setStatus(`更新失败：${err?.message || err}`);
        }
      });
    });

    shell.bodyEl.querySelectorAll("[data-req-del]").forEach((btn) => {
      btn.addEventListener("click", async () => {
        const id = btn.dataset.reqDel;
        try {
          shell.setStatus("正在删除需求…");
          data = await lumen.deleteSessionRequirement({ session_id: sid, cwd: String(cwd || ""), id });
          shell.setStatus("需求已删除");
          paint();
        } catch (err) {
          shell.setStatus(`删除失败：${err?.message || err}`);
        }
      });
    });

    shell.bodyEl.querySelector("[data-clear-trail]")?.addEventListener("click", async () => {
      try {
        shell.setStatus("正在清空轨迹…");
        data = await lumen.clearSessionTrail(sid, String(cwd || ""));
        shell.setStatus("轨迹已清空");
        paint();
      } catch (err) {
        shell.setStatus(`清空失败：${err?.message || err}`);
      }
    });

    shell.reposition();
  };

  try {
    data = await lumen.getSessionState(sid, String(cwd || ""));
    if (!shell.isAlive()) return;
    shell.setStatus("会话状态已同步");
    paint();
  } catch (err) {
    if (!shell.isAlive()) return;
    shell.bodyEl.innerHTML = `<div class="lumen-notice">读取会话级 Lumen 失败：${esc(err?.message || String(err))}</div>`;
    shell.setStatus("加载失败");
    shell.reposition();
  }
}
