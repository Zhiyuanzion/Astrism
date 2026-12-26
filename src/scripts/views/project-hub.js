// Project Hub View: clicking a project folder opens this 2-pane workspace:
//   Main area  — full-canvas Galaxia Project StarMap (project at center, conversations orbiting)
//   Right pane — docked sidebar with segmented tabs: Lumen | Worktree
import { initAgentWorkspace } from "./agent-workspace.js";
import { mountGalaxiaStarmap } from "./galaxia-starmap.js";
import { mountProjectLumenInto } from "./lumen-popovers.js";
import { escapeHtml as esc } from "../store.js";

const WIDTH_KEY = "astrism.projectHubSideWidth";
const COLLAPSED_KEY = "astrism.projectHubSideCollapsed";
const MIN_SIDE_WIDTH = 280;
const MIN_MAIN_WIDTH = 300;

const ICONS = {
  lumen: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="4.2"/><path d="M12 2.5v2.4M12 19.1v2.4M2.5 12h2.4M19.1 12h2.4M5.3 5.3l1.7 1.7M17 17l1.7 1.7M18.7 5.3L17 7M7 17l-1.7 1.7"/></svg>`,
  worktree: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="6" cy="5" r="2.5"/><circle cx="6" cy="19" r="2.5"/><circle cx="18" cy="5" r="2.5"/><path d="M6 8v8m0-1c0-5 12 0 12-7"/></svg>`,
  collapse: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m9 6 6 6-6 6"/></svg>`,
  expand: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m15 6-6 6 6 6"/></svg>`,
};

function wireResizer(resizer, sideEl, layoutEl) {
  const applyWidth = (px, persist = false) => {
    const hostW = layoutEl.clientWidth || window.innerWidth || 1000;
    const maxW = Math.max(MIN_SIDE_WIDTH, hostW - MIN_MAIN_WIDTH);
    const clamped = Math.round(Math.max(MIN_SIDE_WIDTH, Math.min(maxW, px)));
    sideEl.style.setProperty("--project-hub-side-w", `${clamped}px`);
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
    if (Number.isFinite(saved) && saved >= MIN_SIDE_WIDTH) {
      sideEl.style.setProperty("--project-hub-side-w", `${Math.round(saved)}px`);
    }
  } catch {
    /* ignore */
  }

  let dragging = null;

  const onPointerDown = (e) => {
    if (e.button !== 0 || sideEl.hidden) return;
    e.preventDefault();
    dragging = {
      id: e.pointerId,
      startX: e.clientX,
      startW: sideEl.getBoundingClientRect().width,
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
    const finalW = sideEl.getBoundingClientRect().width;
    dragging = null;
    resizer.classList.remove("is-dragging");
    document.body.classList.remove("is-resizing-col");
    try {
      resizer.releasePointerCapture(e.pointerId);
    } catch {
      /* ignore */
    }
    if (finalW >= MIN_SIDE_WIDTH) applyWidth(finalW, true);
  };

  const onDblClick = () => {
    sideEl.style.removeProperty("--project-hub-side-w");
    try {
      localStorage.removeItem(WIDTH_KEY);
    } catch {
      /* ignore */
    }
  };

  const onKeyDown = (e) => {
    if (sideEl.hidden) return;
    if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
      e.preventDefault();
      const cur = sideEl.getBoundingClientRect().width;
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

export function renderProjectHub(
  hostEl,
  {
    projectPath = "",
    projectName = "",
    openSession = null,
    openRoom = null,
    openProject = null,
    avatar = null,
    markdown = null,
    onExit = null,
  } = {},
) {
  if (!hostEl) return { destroy() {}, refresh() {} };

  const path = String(projectPath || "").trim();
  const label = String(projectName || path.split(/[\\/]/).filter(Boolean).pop() || "项目");

  let destroyed = false;
  let activeTab = "lumen";
  let sideCollapsed = false;
  try {
    sideCollapsed = localStorage.getItem(COLLAPSED_KEY) === "1";
  } catch {
    sideCollapsed = false;
  }

  hostEl.innerHTML = `
    <div class="project-hub-layout${sideCollapsed ? " is-side-collapsed" : ""}">
      <div class="project-hub-main">
        <div class="project-hub-starmap-host" data-hub-starmap></div>
        <button type="button" class="project-hub-side-reopen" data-hub-expand ${sideCollapsed ? "" : "hidden"} title="展开项目侧栏 (Lumen / Worktree)" aria-label="展开项目侧栏">
          ${ICONS.expand}
          <span>Lumen / Worktree</span>
        </button>
      </div>
      <div class="project-hub-resizer" data-hub-resizer role="separator" aria-orientation="vertical" aria-label="调整项目侧栏宽度" tabindex="0" ${sideCollapsed ? "hidden" : ""}></div>
      <aside class="project-hub-side" data-hub-side aria-label="${esc(label)} 侧栏" ${sideCollapsed ? "hidden" : ""}>
        <header class="project-hub-side-head">
          <div class="project-hub-tabs" role="tablist" aria-label="项目侧栏视图">
            <button type="button" class="project-hub-tab is-active" role="tab" aria-selected="true" data-hub-tab="lumen">
              ${ICONS.lumen}<span>Lumen</span>
            </button>
            <button type="button" class="project-hub-tab" role="tab" aria-selected="false" data-hub-tab="worktree">
              ${ICONS.worktree}<span>Worktree</span>
            </button>
          </div>
          <button type="button" class="library-icon lumen-head-icon-btn project-hub-collapse-btn" data-hub-collapse title="收起侧栏" aria-label="收起侧栏">
            ${ICONS.collapse}
          </button>
        </header>
        <div class="project-hub-side-body">
          <div class="project-hub-tab-pane is-lumen" role="tabpanel" data-hub-pane="lumen"></div>
          <div class="project-hub-tab-pane is-worktree" role="tabpanel" data-hub-pane="worktree" hidden></div>
        </div>
      </aside>
    </div>
  `;

  const layoutEl = hostEl.querySelector(".project-hub-layout");
  const starmapHost = hostEl.querySelector("[data-hub-starmap]");
  const resizerEl = hostEl.querySelector("[data-hub-resizer]");
  const sideEl = hostEl.querySelector("[data-hub-side]");
  const expandBtn = hostEl.querySelector("[data-hub-expand]");
  const collapseBtn = hostEl.querySelector("[data-hub-collapse]");
  const lumenPane = hostEl.querySelector('[data-hub-pane="lumen"]');
  const worktreePane = hostEl.querySelector('[data-hub-pane="worktree"]');
  const tabBtns = [...hostEl.querySelectorAll("[data-hub-tab]")];

  const detachResizer = wireResizer(resizerEl, sideEl, layoutEl);

  const onSideEscape = (e) => {
    if (destroyed || e.key !== "Escape" || e.isComposing) return;
    if (!sideEl || sideEl.hidden) return;
    const openMenu = sideEl.querySelector(".model-popover:not(.is-hidden)");
    if (openMenu) {
      e.preventDefault();
      e.stopPropagation();
      openMenu.classList.add("is-hidden");
      return;
    }
    const editForm = e.target?.closest?.("[data-req-edit-form]");
    if (editForm && sideEl.contains(editForm)) {
      e.preventDefault();
      e.stopPropagation();
      editForm.querySelector("[data-req-edit-cancel]")?.click();
    }
  };
  document.addEventListener("keydown", onSideEscape, true);

  const starmapCtrl = mountGalaxiaStarmap(starmapHost, {
    level: "project",
    projectPath: path,
    projectName: label,
    exitLabel: "返回对话",
    enableEscape: true,
    avatar,
    markdown,
    onExit: () => {
      if (!destroyed) onExit?.();
    },
    onOpenLumen: () => {
      setTab("lumen");
      setCollapsed(false);
    },
    onOpenSession: openSession,
    onOpenRoom: openRoom,
  });

  const lumenCtrl = mountProjectLumenInto(lumenPane, path, label);
  let wtCtrl = null;
  let wtMounted = false;

  const ensureWorktree = () => {
    if (!wtMounted) {
      wtMounted = true;
      wtCtrl = initAgentWorkspace(worktreePane, openProject);
    }
    wtCtrl?.show("trees", path);
  };

  const setTab = (nextTab) => {
    if (destroyed) return;
    activeTab = nextTab === "worktree" ? "worktree" : "lumen";
    for (const btn of tabBtns) {
      const selected = btn.dataset.hubTab === activeTab;
      btn.classList.toggle("is-active", selected);
      btn.setAttribute("aria-selected", String(selected));
    }
    const isLumen = activeTab === "lumen";
    if (lumenPane) lumenPane.hidden = !isLumen;
    if (worktreePane) worktreePane.hidden = isLumen;
    if (isLumen) {
      wtCtrl?.hide?.();
    } else {
      ensureWorktree();
    }
  };

  const setCollapsed = (nextCollapsed) => {
    if (destroyed) return;
    sideCollapsed = Boolean(nextCollapsed);
    layoutEl.classList.toggle("is-side-collapsed", sideCollapsed);
    sideEl.hidden = sideCollapsed;
    resizerEl.hidden = sideCollapsed;
    expandBtn.hidden = !sideCollapsed;
    if (sideCollapsed) {
      wtCtrl?.hide?.();
    } else if (activeTab === "worktree") {
      ensureWorktree();
    }
    try {
      localStorage.setItem(COLLAPSED_KEY, sideCollapsed ? "1" : "0");
    } catch {
      /* ignore */
    }
  };

  for (const btn of tabBtns) {
    btn.addEventListener("click", () => setTab(btn.dataset.hubTab));
  }
  collapseBtn?.addEventListener("click", () => setCollapsed(true));
  expandBtn?.addEventListener("click", () => setCollapsed(false));

  const destroy = () => {
    if (destroyed) return;
    destroyed = true;
    document.removeEventListener("keydown", onSideEscape, true);
    detachResizer();
    starmapCtrl?.destroy?.();
    lumenCtrl?.destroy?.();
    wtCtrl?.hide?.();
    if (hostEl.contains(layoutEl)) {
      layoutEl.remove();
    }
  };

  const refresh = () => {
    if (destroyed) return;
    starmapCtrl?.refresh?.();
    lumenCtrl?.refresh?.();
    if (activeTab === "worktree" && !sideCollapsed) {
      ensureWorktree();
    }
  };

  return { destroy, refresh };
}
