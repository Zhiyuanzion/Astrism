// Project Hub View: clicking a project folder opens this 2-pane workspace:
//   Main area  — full-canvas Galaxia Project StarMap (project at center, conversations orbiting)
//   Right pane — docked sidebar with segmented tabs: Lumen | Worktree | 群聊
import { api } from "../api.js";
import { initAgentWorkspace } from "./agent-workspace.js";
import { mountGalaxiaStarmap } from "./galaxia-starmap.js";
import { mountProjectLumenInto } from "./lumen-popovers.js";
import { applyNexusStateSnapshot, getPluginSwarmAgents } from "./stella-shared.js";
import { escapeHtml as esc, store, subscribeStore } from "../store.js";

const WIDTH_KEY = "astrism.projectHubSideWidth";
const COLLAPSED_KEY = "astrism.projectHubSideCollapsed";
const MIN_SIDE_WIDTH = 280;
const MIN_MAIN_WIDTH = 300;

const ICONS = {
  lumen: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="4.2"/><path d="M12 2.5v2.4M12 19.1v2.4M2.5 12h2.4M19.1 12h2.4M5.3 5.3l1.7 1.7M17 17l1.7 1.7M18.7 5.3L17 7M7 17l-1.7 1.7"/></svg>`,
  worktree: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="6" cy="5" r="2.5"/><circle cx="6" cy="19" r="2.5"/><circle cx="18" cy="5" r="2.5"/><path d="M6 8v8m0-1c0-5 12 0 12-7"/></svg>`,
  swarm: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M16 11.5a3 3 0 1 0-3-3 3 3 0 0 0 3 3Z"/><path d="M8 12.5a3 3 0 1 0-3-3 3 3 0 0 0 3 3Z"/><path d="M2.5 19.5a5 5 0 0 1 9.4-2.2"/><path d="M12 19.5a4.5 4.5 0 0 1 9 0"/></svg>`,
  plus: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 5v14M5 12h14"/></svg>`,
  enter: `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5 12h14"/><path d="m13 6 6 6-6 6"/></svg>`,
  msg: `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 14a2 2 0 0 1-2 2H8l-4 4V6a2 2 0 0 1 2-2h13a2 2 0 0 1 2 2z"/></svg>`,
  collapse: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m9 6 6 6-6 6"/></svg>`,
  expand: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m15 6-6 6 6 6"/></svg>`,
};

function normalizeProjectDir(p) {
  const raw = String(p || "")
    .trim()
    .replace(/\//g, "\\")
    .replace(/^\\\\\?\\UNC\\/i, "\\\\")
    .replace(/^\\\\\?\\/, "");
  if (!raw || raw === "-") return "";
  return ((raw.startsWith("\\\\") ? "\\" : "") + raw.replace(/\\+/g, "\\").replace(/\\+$/, "")).toLowerCase();
}

function getProjectSwarmRooms(projectPath) {
  const target = normalizeProjectDir(projectPath);
  if (!target) return [];
  return (store.nexus.swarm_rooms || [])
    .filter((r) => r && !r.hive && normalizeProjectDir(r.project_dir) === target)
    .sort((a, b) => {
      const aBusy = (a.members || []).some((m) => m.status === "working") ? 1 : 0;
      const bBusy = (b.members || []).some((m) => m.status === "working") ? 1 : 0;
      if (aBusy !== bBusy) return bBusy - aBusy;
      return Number(b.updated_at_ms || 0) - Number(a.updated_at_ms || 0);
    });
}

function defaultMemberSpecs() {
  const agents = getPluginSwarmAgents();
  const preferred = ["claude", "codex", "antigravity"];
  const picked = preferred.filter((id) => agents.some((a) => a.id === id)).slice(0, 2);
  for (const a of agents) {
    if (picked.length >= 2) break;
    if (!picked.includes(a.id)) picked.push(a.id);
  }
  return picked.map((id) => {
    const ag = agents.find((a) => a.id === id);
    return {
      agent_type: id,
      display_name: ag?.label || id,
      role: null,
      avatar: null,
      model: null,
    };
  });
}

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

let formSeq = 0;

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
  const formUid = ++formSeq;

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
        <button type="button" class="project-hub-side-reopen" data-hub-expand ${sideCollapsed ? "" : "hidden"} title="展开项目侧栏 (Lumen / Worktree / 群聊)" aria-label="展开项目侧栏">
          ${ICONS.expand}
          <span>Lumen / Worktree / 群聊</span>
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
            <button type="button" class="project-hub-tab" role="tab" aria-selected="false" data-hub-tab="swarm">
              ${ICONS.swarm}<span>群聊</span>
              <span class="project-hub-tab-count" data-hub-swarm-count hidden>0</span>
            </button>
          </div>
          <button type="button" class="library-icon lumen-head-icon-btn project-hub-collapse-btn" data-hub-collapse title="收起侧栏" aria-label="收起侧栏">
            ${ICONS.collapse}
          </button>
        </header>
        <div class="project-hub-side-body">
          <div class="project-hub-tab-pane is-lumen" role="tabpanel" data-hub-pane="lumen"></div>
          <div class="project-hub-tab-pane is-worktree" role="tabpanel" data-hub-pane="worktree" hidden></div>
          <div class="project-hub-tab-pane is-swarm" role="tabpanel" data-hub-pane="swarm" hidden>
            <div class="project-hub-swarm-wrap">
              <div class="project-hub-swarm-bar" data-hub-swarm-bar hidden>
                <div class="project-hub-swarm-heading">
                  <strong>项目群聊</strong>
                  <span class="project-hub-swarm-sub" data-hub-swarm-summary>0 个群聊</span>
                </div>
                <button type="button" class="btn btn-sm project-hub-swarm-new-btn" data-hub-swarm-toggle>
                  ${ICONS.plus}<span>新建项目统筹群聊</span>
                </button>
              </div>
              <form class="project-hub-swarm-form" data-hub-swarm-form hidden>
                <div class="project-hub-swarm-form-field">
                  <label for="ph-swarm-title-${formUid}">群聊名称</label>
                  <input id="ph-swarm-title-${formUid}" class="input input-sm" type="text" name="title" data-hub-swarm-title placeholder="${esc(label)} 统筹群聊" value="${esc(label)} 统筹群聊" />
                </div>
                <div class="project-hub-swarm-form-field">
                  <label for="ph-swarm-goal-${formUid}">统筹目标（可选）</label>
                  <input id="ph-swarm-goal-${formUid}" class="input input-sm" type="text" name="goal" data-hub-swarm-goal placeholder="如：拆解阶段任务、联调与代码审查" />
                </div>
                <div class="project-hub-swarm-form-error" data-hub-swarm-error hidden></div>
                <div class="project-hub-swarm-form-foot">
                  <label class="project-hub-swarm-check">
                    <input type="checkbox" data-hub-swarm-open-after checked />
                    <span>创建后立即进入</span>
                  </label>
                  <div class="project-hub-swarm-form-actions">
                    <button type="button" class="btn btn-sm" data-hub-swarm-cancel>取消</button>
                    <button type="submit" class="btn btn-sm btn-primary" data-hub-swarm-submit>创建群聊</button>
                  </div>
                </div>
              </form>
              <div class="project-hub-swarm-list" data-hub-swarm-list></div>
            </div>
          </div>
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
  const swarmPane = hostEl.querySelector('[data-hub-pane="swarm"]');
  const swarmCountEl = hostEl.querySelector("[data-hub-swarm-count]");
  const swarmBarEl = hostEl.querySelector("[data-hub-swarm-bar]");
  const swarmSummaryEl = hostEl.querySelector("[data-hub-swarm-summary]");
  const swarmToggleBtn = hostEl.querySelector("[data-hub-swarm-toggle]");
  const swarmFormEl = hostEl.querySelector("[data-hub-swarm-form]");
  const swarmTitleInput = hostEl.querySelector("[data-hub-swarm-title]");
  const swarmGoalInput = hostEl.querySelector("[data-hub-swarm-goal]");
  const swarmOpenAfterInput = hostEl.querySelector("[data-hub-swarm-open-after]");
  const swarmErrorEl = hostEl.querySelector("[data-hub-swarm-error]");
  const swarmCancelBtn = hostEl.querySelector("[data-hub-swarm-cancel]");
  const swarmSubmitBtn = hostEl.querySelector("[data-hub-swarm-submit]");
  const swarmListEl = hostEl.querySelector("[data-hub-swarm-list]");
  const tabBtns = [...hostEl.querySelectorAll("[data-hub-tab]")];

  let swarmCreating = false;
  let swarmFormOpen = false;

  const setSwarmError = (msg = "") => {
    if (!swarmErrorEl) return;
    swarmErrorEl.textContent = msg;
    swarmErrorEl.hidden = !msg;
  };

  const setSwarmFormOpen = (open, focusTitle = false) => {
    swarmFormOpen = Boolean(open);
    if (swarmFormEl) swarmFormEl.hidden = !swarmFormOpen;
    if (swarmToggleBtn) swarmToggleBtn.setAttribute("aria-expanded", String(swarmFormOpen));
    setSwarmError("");
    if (swarmFormOpen) {
      if (swarmTitleInput && !swarmTitleInput.value.trim()) {
        swarmTitleInput.value = `${label} 统筹群聊`;
      }
      if (focusTitle) {
        requestAnimationFrame(() => {
          swarmTitleInput?.focus();
          swarmTitleInput?.select?.();
        });
      }
    }
  };

  const renderMemberBadge = (m) => {
    const working = m?.status === "working";
    const name = String(m?.display_name || m?.agent_type || "Agent");
    const avaHtml = m?.avatar
      ? `<img src="${esc(m.avatar)}" alt="" />`
      : typeof avatar === "function"
        ? avatar(m?.agent_type)
        : "";
    return `<span class="project-hub-member-badge${working ? " is-working" : ""}" title="${esc(m?.role ? `${name} · ${m.role}` : name)}">
      ${avaHtml ? `<span class="project-hub-member-ava">${avaHtml}</span>` : ""}
      <span class="project-hub-member-name">${esc(name)}</span>
    </span>`;
  };

  const renderSwarmPane = () => {
    if (destroyed) return;
    const rooms = getProjectSwarmRooms(path);
    if (swarmCountEl) {
      swarmCountEl.textContent = String(rooms.length);
      swarmCountEl.hidden = rooms.length === 0;
    }
    if (swarmBarEl) swarmBarEl.hidden = rooms.length === 0 && !swarmFormOpen;
    if (swarmSummaryEl) {
      const busyRooms = rooms.filter((r) => (r.members || []).some((m) => m.status === "working")).length;
      swarmSummaryEl.textContent = busyRooms > 0
        ? `${rooms.length} 个群聊 · ${busyRooms} 个协作中`
        : `${rooms.length} 个群聊`;
    }
    if (!swarmListEl) return;
    if (!rooms.length) {
      swarmListEl.innerHTML = swarmFormOpen
        ? ""
        : `<div class="project-hub-swarm-empty">
            <div class="project-hub-swarm-empty-icon">${ICONS.swarm}</div>
            <h4>尚未绑定项目群聊</h4>
            <p>项目群聊可将多个 Agent 绑定到「${esc(label)}」共享目录，用于方案统筹、并行分工与交叉审查。</p>
            <button type="button" class="btn btn-sm btn-primary project-hub-swarm-cta" data-hub-swarm-empty-create>
              ${ICONS.plus}<span>创建项目统筹群聊</span>
            </button>
          </div>`;
      return;
    }
    swarmListEl.innerHTML = rooms
      .map((r) => {
        const rid = String(r.id || "");
        const members = Array.isArray(r.members) ? r.members : [];
        const workingCount = members.filter((m) => m.status === "working").length;
        const msgCount = Array.isArray(r.messages) ? r.messages.length : 0;
        const shownMembers = members.slice(0, 6);
        const extraMembers = members.length - shownMembers.length;
        return `
          <article class="project-hub-swarm-card${workingCount > 0 ? " is-working" : ""}" data-hub-room-card="${esc(rid)}">
            <div class="project-hub-swarm-card-head">
              <h4 class="project-hub-swarm-title" title="${esc(r.title || "未命名群聊")}">${esc(r.title || "未命名群聊")}</h4>
              <span class="project-hub-swarm-status${workingCount > 0 ? " is-working" : ""}">
                <span class="project-hub-status-dot" aria-hidden="true"></span>
                ${workingCount > 0 ? `工作中 ${workingCount}` : "空闲"}
              </span>
            </div>
            ${r.goal ? `<p class="project-hub-swarm-goal">${esc(r.goal)}</p>` : ""}
            <div class="project-hub-swarm-members">
              ${shownMembers.length ? shownMembers.map(renderMemberBadge).join("") : `<span class="project-hub-swarm-muted">暂无成员</span>`}
              ${extraMembers > 0 ? `<span class="project-hub-member-more">+${extraMembers}</span>` : ""}
            </div>
            <div class="project-hub-swarm-card-foot">
              <div class="project-hub-swarm-meta">
                <span>${members.length} 成员</span>
                <span class="project-hub-meta-dot" aria-hidden="true">·</span>
                <span class="project-hub-meta-msg">${ICONS.msg}${msgCount} 条消息</span>
              </div>
              <button type="button" class="btn btn-sm project-hub-swarm-enter" data-hub-open-room="${esc(rid)}">
                <span>进入群聊</span>${ICONS.enter}
              </button>
            </div>
          </article>
        `;
      })
      .join("");
  };

  swarmToggleBtn?.addEventListener("click", () => {
    setSwarmFormOpen(!swarmFormOpen, !swarmFormOpen);
    renderSwarmPane();
  });

  swarmCancelBtn?.addEventListener("click", () => {
    setSwarmFormOpen(false);
    renderSwarmPane();
  });

  swarmListEl?.addEventListener("click", (e) => {
    const emptyCreateBtn = e.target.closest("[data-hub-swarm-empty-create]");
    if (emptyCreateBtn) {
      setSwarmFormOpen(true, true);
      renderSwarmPane();
      return;
    }
    const openBtn = e.target.closest("[data-hub-open-room]");
    if (openBtn) {
      const rid = openBtn.dataset.hubOpenRoom;
      if (rid) openRoom?.(rid);
    }
  });

  swarmFormEl?.addEventListener("submit", async (e) => {
    e.preventDefault();
    if (destroyed || swarmCreating) return;
    const title = String(swarmTitleInput?.value || "").trim() || `${label} 统筹群聊`;
    const goal = String(swarmGoalInput?.value || "").trim();
    const specs = defaultMemberSpecs();
    if (!specs.length) {
      setSwarmError("当前未启用任何 Agent 插件，请先在「插件」页启用后再创建群聊。");
      return;
    }
    swarmCreating = true;
    setSwarmError("");
    if (swarmSubmitBtn) {
      swarmSubmitBtn.disabled = true;
      swarmSubmitBtn.textContent = "创建中…";
    }
    const prevIds = new Set((store.nexus.swarm_rooms || []).map((r) => r?.id).filter(Boolean));
    try {
      const nextState = await api.swarmCreateRoom(
        title,
        specs.map((s) => s.agent_type),
        null,
        path || null,
        specs,
        goal || null,
      );
      if (nextState) applyNexusStateSnapshot(nextState);
      const created =
        (nextState?.swarm_rooms || []).find((r) => r?.id && !prevIds.has(r.id)) ||
        nextState?.swarm_rooms?.[0] ||
        null;
      const shouldOpen = Boolean(swarmOpenAfterInput?.checked);
      if (swarmTitleInput) swarmTitleInput.value = `${label} 统筹群聊`;
      if (swarmGoalInput) swarmGoalInput.value = "";
      setSwarmFormOpen(false);
      renderSwarmPane();
      if (shouldOpen && created?.id) {
        openRoom?.(created.id);
      }
    } catch (err) {
      setSwarmError(`创建失败：${String(err?.message || err)}`);
    } finally {
      swarmCreating = false;
      if (swarmSubmitBtn) {
        swarmSubmitBtn.disabled = false;
        swarmSubmitBtn.textContent = "创建群聊";
      }
    }
  });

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
    if (swarmFormOpen && sideEl.contains(swarmFormEl) && activeTab === "swarm") {
      e.preventDefault();
      e.stopPropagation();
      setSwarmFormOpen(false);
      renderSwarmPane();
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

  const unsubStore = subscribeStore((topic) => {
    if (!destroyed && (topic === "nexus" || topic === "all")) {
      renderSwarmPane();
    }
  });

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
    activeTab = nextTab === "worktree" ? "worktree" : nextTab === "swarm" ? "swarm" : "lumen";
    for (const btn of tabBtns) {
      const selected = btn.dataset.hubTab === activeTab;
      btn.classList.toggle("is-active", selected);
      btn.setAttribute("aria-selected", String(selected));
    }
    if (lumenPane) lumenPane.hidden = activeTab !== "lumen";
    if (worktreePane) worktreePane.hidden = activeTab !== "worktree";
    if (swarmPane) swarmPane.hidden = activeTab !== "swarm";
    if (activeTab === "worktree") {
      ensureWorktree();
    } else {
      wtCtrl?.hide?.();
      if (activeTab === "swarm") renderSwarmPane();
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
    } else if (activeTab === "swarm") {
      renderSwarmPane();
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

  renderSwarmPane();

  const destroy = () => {
    if (destroyed) return;
    destroyed = true;
    unsubStore?.();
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
    renderSwarmPane();
    if (activeTab === "worktree" && !sideCollapsed) {
      ensureWorktree();
    }
  };

  return { destroy, refresh };
}
