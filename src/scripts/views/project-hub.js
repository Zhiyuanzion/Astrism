// Project Hub View: clicking a project folder opens this 2-pane workspace:
//   Main area  — full-canvas Galaxia Project StarMap (project at center, conversations orbiting)
//   Right pane — docked sidebar for Lumen / Worktree / 群聊 (tabs live in the main topbar)
import { assignProjectProfile, projectProfileOptions, projectContext } from "../plugins/projects.js";
import { showConfirmDialog, showAlertDialog } from "../ui-utils.js";
import { isProMode } from "../ui-prefs.js";
import { api } from "../api.js";
import { initAgentWorkspace } from "./agent-workspace.js";
import { mountGalaxiaStarmap } from "./galaxia-starmap.js";
import { mountProjectLumenInto } from "./lumen-popovers.js";
import { applyStellaStateSnapshot, getPluginGalaxiaAgents } from "./stella-shared.js";
import { escapeHtml as esc, store, subscribeStore } from "../store.js";

const WIDTH_KEY = "astrism.projectHubSideWidth";
const MIN_SIDE_WIDTH = 280;
const MIN_MAIN_WIDTH = 300;

const ICONS = {
  lumen: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="4.2"/><path d="M12 2.5v2.4M12 19.1v2.4M2.5 12h2.4M19.1 12h2.4M5.3 5.3l1.7 1.7M17 17l1.7 1.7M18.7 5.3L17 7M7 17l-1.7 1.7"/></svg>`,
  worktree: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="6" cy="5" r="2.5"/><circle cx="6" cy="19" r="2.5"/><circle cx="18" cy="5" r="2.5"/><path d="M6 8v8m0-1c0-5 12 0 12-7"/></svg>`,
  galaxia: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M16 11.5a3 3 0 1 0-3-3 3 3 0 0 0 3 3Z"/><path d="M8 12.5a3 3 0 1 0-3-3 3 3 0 0 0 3 3Z"/><path d="M2.5 19.5a5 5 0 0 1 9.4-2.2"/><path d="M12 19.5a4.5 4.5 0 0 1 9 0"/></svg>`,
  plus: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 5v14M5 12h14"/></svg>`,
  enter: `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5 12h14"/><path d="m13 6 6 6-6 6"/></svg>`,
  msg: `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 14a2 2 0 0 1-2 2H8l-4 4V6a2 2 0 0 1 2-2h13a2 2 0 0 1 2 2z"/></svg>`,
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

function getProjectGalaxiaRooms(projectPath) {
  const target = normalizeProjectDir(projectPath);
  if (!target) return [];
  return (store.stella.swarm_rooms || [])
    .filter((r) => r && !r.hive && normalizeProjectDir(r.project_dir) === target)
    .sort((a, b) => {
      const aBusy = (a.members || []).some((m) => m.status === "working") ? 1 : 0;
      const bBusy = (b.members || []).some((m) => m.status === "working") ? 1 : 0;
      if (aBusy !== bBusy) return bBusy - aBusy;
      return Number(b.updated_at_ms || 0) - Number(a.updated_at_ms || 0);
    });
}

function defaultMemberSpecs() {
  const agents = getPluginGalaxiaAgents();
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
    topbarTabsHost = null,
    profile = null,
  } = {},
) {
  if (!hostEl) return { destroy() {}, refresh() {} };

  const path = String(projectPath || "").trim();
  const label = String(projectName || path.split(/[\\/]/).filter(Boolean).pop() || "项目");
  const formUid = ++formSeq;

  let destroyed = false;
  let activeTab = "lumen";

  if (topbarTabsHost) {
    topbarTabsHost.innerHTML = `
      <button type="button" class="btn btn-sm project-hub-topbar-back" data-hub-exit title="返回对话" aria-label="返回对话">
        <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M10 3.2 5.2 8 10 12.8"/><path d="M5.6 8h7.6"/></svg>
        <span>返回对话</span>
      </button>
      <div class="project-hub-tabs" role="tablist" aria-label="项目视图">
        <button type="button" class="project-hub-tab is-active" role="tab" aria-selected="true" data-hub-tab="lumen">
          ${ICONS.lumen}<span>Lumen</span>
        </button>
        <button type="button" class="project-hub-tab" role="tab" aria-selected="false" data-pro-only data-hub-tab="worktree">
          ${ICONS.worktree}<span>Worktree</span>
        </button>
        <button type="button" class="project-hub-tab" role="tab" aria-selected="false" data-hub-tab="galaxia">
          ${ICONS.galaxia}<span>群聊</span>
          <span class="project-hub-tab-count" data-hub-galaxia-count hidden>0</span>
        </button>
      </div>
    `;
    topbarTabsHost.hidden = false;
  }

  hostEl.innerHTML = `
    <div class="project-hub-layout">
      <div class="project-hub-main">
        <div class="project-hub-starmap-host" data-hub-starmap></div>
      </div>
      <div class="project-hub-resizer" data-hub-resizer role="separator" aria-orientation="vertical" aria-label="调整项目侧栏宽度" tabindex="0"></div>
      <aside class="project-hub-side" data-hub-side aria-label="${esc(label)} 侧栏">
        <div class="project-hub-side-body">
          <div class="project-hub-tab-pane is-lumen" role="tabpanel" data-hub-pane="lumen"></div>
          <div class="project-hub-tab-pane is-worktree" role="tabpanel" data-hub-pane="worktree" hidden></div>
          <div class="project-hub-tab-pane is-galaxia" role="tabpanel" data-hub-pane="galaxia" hidden>
            <div class="project-hub-galaxia-wrap">
              <div class="project-hub-galaxia-bar" data-hub-galaxia-bar hidden>
                <div class="project-hub-galaxia-heading">
                  <strong>项目群聊</strong>
                  <span class="project-hub-galaxia-sub" data-hub-galaxia-summary>0 个群聊</span>
                </div>
                <button type="button" class="btn btn-sm project-hub-galaxia-new-btn" data-hub-galaxia-toggle>
                  ${ICONS.plus}<span>新建项目统筹群聊</span>
                </button>
              </div>
              <form class="project-hub-galaxia-form" data-hub-galaxia-form hidden>
                <div class="project-hub-galaxia-form-field">
                  <label for="ph-galaxia-title-${formUid}">群聊名称</label>
                  <input id="ph-galaxia-title-${formUid}" class="input input-sm" type="text" name="title" data-hub-galaxia-title placeholder="${esc(label)} 统筹群聊" value="${esc(label)} 统筹群聊" />
                </div>
                <div class="project-hub-galaxia-form-field">
                  <label for="ph-galaxia-goal-${formUid}">统筹目标（可选）</label>
                  <input id="ph-galaxia-goal-${formUid}" class="input input-sm" type="text" name="goal" data-hub-galaxia-goal placeholder="如：拆解阶段任务、联调与代码审查" />
                </div>
                <div class="project-hub-galaxia-form-error" data-hub-galaxia-error hidden></div>
                <div class="project-hub-galaxia-form-foot">
                  <label class="project-hub-galaxia-check">
                    <input type="checkbox" data-hub-galaxia-open-after checked />
                    <span>创建后立即进入</span>
                  </label>
                  <div class="project-hub-galaxia-form-actions">
                    <button type="button" class="btn btn-sm" data-hub-galaxia-cancel>取消</button>
                    <button type="submit" class="btn btn-sm btn-primary" data-hub-galaxia-submit>创建群聊</button>
                  </div>
                </div>
              </form>
              <div class="project-hub-galaxia-list" data-hub-galaxia-list></div>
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
  const lumenPane = hostEl.querySelector('[data-hub-pane="lumen"]');
  const worktreePane = hostEl.querySelector('[data-hub-pane="worktree"]');
  const galaxiaPane = hostEl.querySelector('[data-hub-pane="galaxia"]');
  const topbarScope = topbarTabsHost || hostEl;
  const exitBtn = topbarScope.querySelector("[data-hub-exit]");
  const galaxiaCountEl = topbarScope.querySelector("[data-hub-galaxia-count]");
  const galaxiaBarEl = hostEl.querySelector("[data-hub-galaxia-bar]");
  const galaxiaSummaryEl = hostEl.querySelector("[data-hub-galaxia-summary]");
  const galaxiaToggleBtn = hostEl.querySelector("[data-hub-galaxia-toggle]");
  const galaxiaFormEl = hostEl.querySelector("[data-hub-galaxia-form]");
  const galaxiaTitleInput = hostEl.querySelector("[data-hub-galaxia-title]");
  const galaxiaGoalInput = hostEl.querySelector("[data-hub-galaxia-goal]");
  const galaxiaOpenAfterInput = hostEl.querySelector("[data-hub-galaxia-open-after]");
  const galaxiaErrorEl = hostEl.querySelector("[data-hub-galaxia-error]");
  const galaxiaCancelBtn = hostEl.querySelector("[data-hub-galaxia-cancel]");
  const galaxiaSubmitBtn = hostEl.querySelector("[data-hub-galaxia-submit]");
  const galaxiaListEl = hostEl.querySelector("[data-hub-galaxia-list]");
  const profilePanes = new Map();
  const customRoot = document.createElement("div");
  customRoot.className = "project-profile-content";
  customRoot.hidden = true;
  if (profile) {
    starmapHost.parentElement.append(customRoot);
    const tabBar = topbarScope.querySelector(".project-hub-tabs");
    const worktree = tabBar?.querySelector('[data-hub-tab="worktree"]');
    if (profile.hide?.includes("worktree")) worktree?.remove();
    const contributions = profile.spec?.panes || [{id:"missing",label:profile.name||profile.id,mount(root){const notice=document.createElement("p");notice.textContent="请启用 "+(profile.name||profile.id)+" 项目插件";root.append(notice);}}];
    if (contributions.length) {
      tabBar?.querySelector('[data-hub-tab="lumen"]')?.remove();
      for (const pane of contributions) {
        const button = document.createElement("button");
        button.type = "button"; button.className = "project-hub-tab";
        button.setAttribute("role","tab"); button.dataset.hubTab = "profile:" + pane.id;
        button.textContent = pane.label;
        tabBar?.insertBefore(button,tabBar.firstChild);
        profilePanes.set(button.dataset.hubTab,{pane,button,controller:null});
      }
      // Preserve the plugin's order, then keep the existing project/group views.
      for (const {button} of [...profilePanes.values()].reverse()) tabBar?.insertBefore(button,tabBar.firstChild);
    }
  } else {
    for (const spec of projectProfileOptions()) {
      const button = document.createElement("button");
      button.type="button"; button.className="btn btn-sm";
      button.textContent="转换为 "+spec.name;
      button.onclick=async()=>{
        if (!await showConfirmDialog({title:"转换为 "+spec.name,message:"保留项目文件和会话。项目类型转换后不可撤回。",confirmLabel:"转换"})) return;
        try {await assignProjectProfile(path,spec.id);} catch(error){await showAlertDialog({title:"转换失败",message:String(error?.message||error)});}
      };
      topbarScope.querySelector(".project-hub-tabs")?.append(button);
    }
  }
  const tabBtns = [...topbarScope.querySelectorAll("[data-hub-tab]")];

  let galaxiaCreating = false;
  let galaxiaFormOpen = false;

  const setGalaxiaError = (msg = "") => {
    if (!galaxiaErrorEl) return;
    galaxiaErrorEl.textContent = msg;
    galaxiaErrorEl.hidden = !msg;
  };

  const setGalaxiaFormOpen = (open, focusTitle = false) => {
    galaxiaFormOpen = Boolean(open);
    if (galaxiaFormEl) galaxiaFormEl.hidden = !galaxiaFormOpen;
    if (galaxiaToggleBtn) galaxiaToggleBtn.setAttribute("aria-expanded", String(galaxiaFormOpen));
    setGalaxiaError("");
    if (galaxiaFormOpen) {
      if (galaxiaTitleInput && !galaxiaTitleInput.value.trim()) {
        galaxiaTitleInput.value = `${label} 统筹群聊`;
      }
      if (focusTitle) {
        requestAnimationFrame(() => {
          galaxiaTitleInput?.focus();
          galaxiaTitleInput?.select?.();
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

  const renderGalaxiaPane = () => {
    if (destroyed) return;
    const rooms = getProjectGalaxiaRooms(path);
    if (galaxiaCountEl) {
      galaxiaCountEl.textContent = String(rooms.length);
      galaxiaCountEl.hidden = rooms.length === 0;
    }
    if (galaxiaBarEl) galaxiaBarEl.hidden = rooms.length === 0 && !galaxiaFormOpen;
    if (galaxiaSummaryEl) {
      const busyRooms = rooms.filter((r) => (r.members || []).some((m) => m.status === "working")).length;
      galaxiaSummaryEl.textContent = busyRooms > 0
        ? `${rooms.length} 个群聊 · ${busyRooms} 个协作中`
        : `${rooms.length} 个群聊`;
    }
    if (!galaxiaListEl) return;
    if (!rooms.length) {
      galaxiaListEl.innerHTML = galaxiaFormOpen
        ? ""
        : `<div class="project-hub-galaxia-empty">
            <div class="project-hub-galaxia-empty-icon">${ICONS.galaxia}</div>
            <h4>尚未绑定项目群聊</h4>
            <button type="button" class="btn btn-sm btn-primary project-hub-galaxia-cta" data-hub-galaxia-empty-create>
              ${ICONS.plus}<span>创建群聊</span>
            </button>
          </div>`;
      return;
    }
    galaxiaListEl.innerHTML = rooms
      .map((r) => {
        const rid = String(r.id || "");
        const members = Array.isArray(r.members) ? r.members : [];
        const workingCount = members.filter((m) => m.status === "working").length;
        const msgCount = Array.isArray(r.messages) ? r.messages.length : 0;
        const shownMembers = members.slice(0, 6);
        const extraMembers = members.length - shownMembers.length;
        return `
          <article class="project-hub-galaxia-card${workingCount > 0 ? " is-working" : ""}" data-hub-room-card="${esc(rid)}">
            <div class="project-hub-galaxia-card-head">
              <h4 class="project-hub-galaxia-title" title="${esc(r.title || "未命名群聊")}">${esc(r.title || "未命名群聊")}</h4>
              <span class="project-hub-galaxia-status${workingCount > 0 ? " is-working" : ""}">
                <span class="project-hub-status-dot" aria-hidden="true"></span>
                ${workingCount > 0 ? `工作中 ${workingCount}` : "空闲"}
              </span>
            </div>
            ${r.goal ? `<p class="project-hub-galaxia-goal">${esc(r.goal)}</p>` : ""}
            <div class="project-hub-galaxia-members">
              ${shownMembers.length ? shownMembers.map(renderMemberBadge).join("") : `<span class="project-hub-galaxia-muted">暂无成员</span>`}
              ${extraMembers > 0 ? `<span class="project-hub-member-more">+${extraMembers}</span>` : ""}
            </div>
            <div class="project-hub-galaxia-card-foot">
              <div class="project-hub-galaxia-meta">
                <span>${members.length} 成员</span>
                <span class="project-hub-meta-dot" aria-hidden="true">·</span>
                <span class="project-hub-meta-msg">${ICONS.msg}${msgCount} 条消息</span>
              </div>
              <button type="button" class="btn btn-sm project-hub-galaxia-enter" data-hub-open-room="${esc(rid)}">
                <span>进入群聊</span>${ICONS.enter}
              </button>
            </div>
          </article>
        `;
      })
      .join("");
  };

  galaxiaToggleBtn?.addEventListener("click", () => {
    setGalaxiaFormOpen(!galaxiaFormOpen, !galaxiaFormOpen);
    renderGalaxiaPane();
  });

  galaxiaCancelBtn?.addEventListener("click", () => {
    setGalaxiaFormOpen(false);
    renderGalaxiaPane();
  });

  galaxiaListEl?.addEventListener("click", (e) => {
    const emptyCreateBtn = e.target.closest("[data-hub-galaxia-empty-create]");
    if (emptyCreateBtn) {
      setGalaxiaFormOpen(true, true);
      renderGalaxiaPane();
      return;
    }
    const openBtn = e.target.closest("[data-hub-open-room]");
    if (openBtn) {
      const rid = openBtn.dataset.hubOpenRoom;
      if (rid) openRoom?.(rid);
    }
  });

  galaxiaFormEl?.addEventListener("submit", async (e) => {
    e.preventDefault();
    if (destroyed || galaxiaCreating) return;
    const title = String(galaxiaTitleInput?.value || "").trim() || `${label} 统筹群聊`;
    const goal = String(galaxiaGoalInput?.value || "").trim();
    const specs = defaultMemberSpecs();
    if (!specs.length) {
      setGalaxiaError("当前未启用任何 Agent 插件，请先在「插件」页启用后再创建群聊。");
      return;
    }
    galaxiaCreating = true;
    setGalaxiaError("");
    if (galaxiaSubmitBtn) {
      galaxiaSubmitBtn.disabled = true;
      galaxiaSubmitBtn.textContent = "创建中…";
    }
    const prevIds = new Set((store.stella.swarm_rooms || []).map((r) => r?.id).filter(Boolean));
    try {
      const nextState = await api.galaxiaCreateRoom(
        title,
        specs.map((s) => s.agent_type),
        null,
        path || null,
        specs,
        goal || null,
      );
      if (nextState) applyStellaStateSnapshot(nextState);
      const created =
        (nextState?.swarm_rooms || []).find((r) => r?.id && !prevIds.has(r.id)) ||
        nextState?.swarm_rooms?.[0] ||
        null;
      const shouldOpen = Boolean(galaxiaOpenAfterInput?.checked);
      if (galaxiaTitleInput) galaxiaTitleInput.value = `${label} 统筹群聊`;
      if (galaxiaGoalInput) galaxiaGoalInput.value = "";
      setGalaxiaFormOpen(false);
      renderGalaxiaPane();
      if (shouldOpen && created?.id) {
        openRoom?.(created.id);
      }
    } catch (err) {
      setGalaxiaError(`创建失败：${String(err?.message || err)}`);
    } finally {
      galaxiaCreating = false;
      if (galaxiaSubmitBtn) {
        galaxiaSubmitBtn.disabled = false;
        galaxiaSubmitBtn.textContent = "创建群聊";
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
    if (galaxiaFormOpen && sideEl.contains(galaxiaFormEl) && activeTab === "galaxia") {
      e.preventDefault();
      e.stopPropagation();
      setGalaxiaFormOpen(false);
      renderGalaxiaPane();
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
    if (!destroyed && (topic === "stella" || topic === "all")) {
      renderGalaxiaPane();
    }
  });

  const starmapCtrl = mountGalaxiaStarmap(starmapHost, {
    level: "project",
    projectPath: path,
    projectName: label,
    exitLabel: "返回对话",
    enableEscape: true,
    hideNavBar: true,
    avatar,
    markdown,
    onExit: () => {
      if (!destroyed) onExit?.();
    },
    onOpenLumen: () => {
      setTab("lumen");
    },
    onOpenSession: openSession,
    onOpenRoom: openRoom,
  });

  const lumenCtrl = profilePanes.size ? null : mountProjectLumenInto(lumenPane, path, label);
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
    const next = profilePanes.get(nextTab);
    activeTab = next ? nextTab : nextTab === "worktree" && isProMode() && !profile?.hide?.includes("worktree") ? "worktree" : nextTab === "galaxia" ? "galaxia" : profilePanes.keys().next().value || "lumen";
    const custom = profilePanes.get(activeTab);
    for (const [key, entry] of profilePanes) {
      if (key !== activeTab && entry.controller) {entry.controller.dispose?.(); entry.controller=null;}
    }
    if (profilePanes.size) {
      customRoot.hidden=!custom; starmapHost.hidden=!!custom; sideEl.hidden=!!custom; resizerEl.hidden=!!custom;
      if (custom && !custom.controller) {
        customRoot.replaceChildren();
        const mount=document.createElement("div");customRoot.append(mount);
        const entry=custom;
        try {
          const result=entry.pane.mount(mount,projectContext(path,label,profile.id));
          if (result?.then) {
            const waiting={dispose(){mount.remove();}};entry.controller=waiting;
            result.then(controller=>{if(destroyed||entry.controller!==waiting)controller?.dispose?.();else entry.controller=controller||waiting;}).catch(error=>{mount.textContent=String(error?.message||error);});
          } else entry.controller=result||{dispose(){}};
        } catch(error) {mount.textContent=String(error?.message||error);}
      }
    }
    for (const btn of tabBtns) {
      const selected = btn.dataset.hubTab === activeTab;
      btn.classList.toggle("is-active", selected);
      btn.setAttribute("aria-selected", String(selected));
    }
    if (lumenPane) lumenPane.hidden = activeTab !== "lumen";
    if (worktreePane) worktreePane.hidden = activeTab !== "worktree";
    if (galaxiaPane) galaxiaPane.hidden = activeTab !== "galaxia";
    if (activeTab === "worktree") {
      ensureWorktree();
    } else {
      wtCtrl?.hide?.();
      if (activeTab === "galaxia") renderGalaxiaPane();
    }
  };

  function syncMode() {
    if (activeTab === "worktree" && (!isProMode() || profile?.hide?.includes("worktree"))) setTab("lumen");
  }
  window.addEventListener("astrism:ui-prefs", syncMode);
  for (const btn of tabBtns) {
    btn.addEventListener("click", () => setTab(btn.dataset.hubTab));
  }
  exitBtn?.addEventListener("click", () => onExit?.());

  renderGalaxiaPane();
  if (profilePanes.size) setTab(profilePanes.keys().next().value);

  const destroy = () => {
    if (destroyed) return;
    destroyed = true;
    window.removeEventListener("astrism:ui-prefs", syncMode);
    unsubStore?.();
    document.removeEventListener("keydown", onSideEscape, true);
    detachResizer();
    starmapCtrl?.destroy?.();
    lumenCtrl?.destroy?.();
    for (const entry of profilePanes.values()) entry.controller?.dispose?.();
    wtCtrl?.hide?.();
    if (topbarTabsHost) {
      topbarTabsHost.replaceChildren();
      topbarTabsHost.hidden = true;
    }
    if (hostEl.contains(layoutEl)) {
      layoutEl.remove();
    }
  };

  const refresh = () => {
    if (destroyed) return;
    starmapCtrl?.refresh?.();
    lumenCtrl?.refresh?.();
    profilePanes.get(activeTab)?.controller?.refresh?.();
    renderGalaxiaPane();
    if (activeTab === "worktree") {
      ensureWorktree();
    }
  };

  return { destroy, refresh };
}
