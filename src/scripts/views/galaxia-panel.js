// One Galaxia host for CLI children, group members and autonomous runs.
// Native records are projections. They never enter the persisted room list.
import { api } from "../api.js";
import { getPendingDispersion } from "./galaxia-dispersion.js";
import { escapeHtml as esc } from "../store.js";
import { hiveStatus, isAutonomousHive, memberDisplayMeta, renderHive } from "./galaxia.js";
import { mountGalaxiaStarmap } from "./galaxia-starmap.js";
import { icon } from "./library-groups.js";

const HEAD_STATUS = {
  planning: { text: "规划中", tone: "running" },
  running: { text: "进行中", tone: "running" },
  working: { text: "进行中", tone: "running" },
  awaiting_confirm: { text: "待确认", tone: "paused" },
  paused: { text: "已暂停", tone: "paused" },
  completed: { text: "已完成", tone: "done" },
  done: { text: "已完成", tone: "done" },
  failed: { text: "失败", tone: "failed" },
  error: { text: "失败", tone: "failed" },
  cancelled: { text: "已取消", tone: "muted" },
  interrupted: { text: "已中断", tone: "failed" },
  idle: { text: "空闲", tone: "muted" },
};

export function nativeRun({ key, title, cwd }, children, displayName) {
  const members = [];
  const seen = new Set();
  function add(record, parent) {
    // Claude may use one session_id for every worker. A transcript is the
    // smallest addressable unit and may have its own nested children.
    const id = record.id || record.path;
    if (!id || seen.has(id)) return;
    seen.add(id);
    const name = record.member_name || displayName(record.agent);
    const task = record.title && record.title !== name && record.title !== record.session_id ? record.title : "";
    const member = {
      key: id,
      agent_type: record.agent,
      display_name: name,
      role: task,
      model: record.model,
      status: record.member_status || "recorded",
      record,
      depth: parent ? parent.depth + 1 : 0,
      parent: parent?.key,
      parentName: parent?.display_name,
    };
    members.push(member);
    for (const child of record.children || []) add(child, member);
  }
  for (const record of children) add(record, null);
  return {
    id: "native:" + key,
    title,
    goal: title,
    project_dir: cwd,
    members,
    messages: [],
    hive: { mode: "native", steps: members.map((m) => ({ kind: "subagent", agent: m.key, status: m.status })) },
  };
}

// A group's real roster and messages stay in the group. Its members may
// independently have native task trees, available in the same source switcher.
export function groupRun(room) {
  return {
    ...room,
    id: "group:" + room.id,
    hive: {
      mode: "group",
      steps: room.members.map((m) => ({
        agent: m.agent_type,
        kind: "group",
        status: m.status === "working" ? "working" : "idle",
      })),
    },
  };
}

function mountRecord(node, member, { transcript, quote }) {
  const { record: r } = member;
  const meta = memberDisplayMeta(member);
  const titleText = meta.title;
  const subParts = [meta.badge && meta.badge !== titleText ? meta.badge : "", member.model || ""].filter(Boolean);
  node.innerHTML = `<header class="galaxia-reader-head"><button type="button" class="btn btn-sm" data-back>← 返回</button>
    <div class="galaxia-reader-title"><strong>${esc(titleText)}</strong>${subParts.length ? `<small>${esc(subParts.join(" · "))}</small>` : ""}</div>
    <button type="button" class="btn btn-sm" data-reload>刷新记录</button></header>
    <section class="galaxia-transcript" aria-live="polite"></section>`;
  const body = node.querySelector(".galaxia-transcript");
  const reload = node.querySelector("[data-reload]");
  let request = 0;
  async function load(page) {
    const n = ++request;
    const existing = body.querySelector("[data-more]");
    body.querySelector("[role=alert]")?.remove();
    if (existing) existing.disabled = true;
    if (!body.childElementCount) body.textContent = "正在读取成员记录…";
    reload.disabled = true;
    try {
      const result = await api.getAgentSession(r.path, page?.next_limit, page?.snapshot_end);
      if (n !== request || !body.isConnected) return;
      if (!result?.detail?.turns?.length) throw Error("暂无可读记录");
      if (page?.snapshot_end != null && result.page?.snapshot_end !== page.snapshot_end) {
        throw Error("记录已变化，请刷新后重试");
      }
      const turns = result.detail.turns;
      const fragment = transcript(turns);
      const anchor = body.scrollHeight - body.scrollTop;
      body.replaceChildren();
      if (result.page?.next_limit) {
        const more = document.createElement("button");
        more.type = "button";
        more.className = "btn btn-sm";
        more.dataset.more = "";
        more.textContent = "加载更早的记录";
        more.onclick = () => load(result.page);
        body.append(more);
      } else if (result.page?.byte_clipped) {
        body.append("仅显示可读取的最近记录");
      }
      body.append(fragment);
      const answer = [...turns].reverse().find((t) => t.role === "assistant" && t.blocks?.some((b) => b.block_type === "text" && b.text));
      if (answer && quote) {
        const button = document.createElement("button");
        button.type = "button";
        button.className = "btn btn-sm";
        button.dataset.quoteAnswer = "";
        button.textContent = "引用最后回复到草稿";
        button.onclick = () => quote(answer.blocks.filter((b) => b.block_type === "text").map((b) => b.text).join("\n\n"));
        body.append(button);
      }
      if (page) body.scrollTop = body.scrollHeight - anchor;
    } catch (error) {
      if (n !== request || !body.isConnected) return;
      if (!body.childElementCount) body.textContent = "";
      const alert = document.createElement("div");
      alert.setAttribute("role", "alert");
      alert.textContent = String(error?.message || error);
      const retry = document.createElement("button");
      retry.className = "btn btn-sm";
      retry.textContent = "重试";
      retry.onclick = () => load(page);
      alert.append(" ", retry);
      body.prepend(alert);
      if (existing) existing.disabled = false;
    } finally {
      if (n === request) reload.disabled = false;
    }
  }
  reload.onclick = () => load();
  load();
}

export function installGalaxiaPanel(container, hooks) {
  const sidebar = container.querySelector("#galaxia-panel");
  const resizer = container.querySelector("#galaxia-resizer");
  const trigger = container.querySelector("#galaxia-open");
  const host = container.querySelector(".harness-workspace");

  // Restore saved Galaxia side pane width and wire smooth horizontal drag resizing.
  const WIDTH_KEY = "astrism.galaxiaWidth";
  const applyGalaxiaWidth = (px, persist = false) => {
    const hostW = host?.clientWidth || 960;
    const minW = 280;
    const maxW = Math.max(minW, hostW - 280);
    const clamped = Math.round(Math.max(minW, Math.min(maxW, px)));
    sidebar.style.setProperty("--galaxia-width", `${clamped}px`);
    if (persist) {
      try {
        localStorage.setItem(WIDTH_KEY, String(clamped));
      } catch {}
    }
  };
  try {
    const saved = Number(localStorage.getItem(WIDTH_KEY));
    if (Number.isFinite(saved) && saved >= 280) {
      sidebar.style.setProperty("--galaxia-width", `${Math.round(saved)}px`);
    }
  } catch {}
  if (resizer) {
    let dragging = null;
    resizer.addEventListener("pointerdown", (e) => {
      if (e.button !== 0 || sidebar.hidden) return;
      e.preventDefault();
      dragging = { id: e.pointerId, startX: e.clientX, startW: sidebar.getBoundingClientRect().width };
      resizer.classList.add("is-dragging");
      document.body.classList.add("is-resizing-col");
      try {
        resizer.setPointerCapture(e.pointerId);
      } catch {}
    });
    resizer.addEventListener("pointermove", (e) => {
      if (!dragging || e.pointerId !== dragging.id) return;
      applyGalaxiaWidth(dragging.startW + (dragging.startX - e.clientX), false);
    });
    const endDrag = (e) => {
      if (!dragging || (e.pointerId != null && e.pointerId !== dragging.id)) return;
      const finalW = sidebar.getBoundingClientRect().width;
      dragging = null;
      resizer.classList.remove("is-dragging");
      document.body.classList.remove("is-resizing-col");
      try {
        resizer.releasePointerCapture(e.pointerId);
      } catch {}
      if (finalW >= 280) applyGalaxiaWidth(finalW, true);
    };
    resizer.addEventListener("pointerup", endDrag);
    resizer.addEventListener("pointercancel", endDrag);
    resizer.addEventListener("dblclick", () => {
      sidebar.style.removeProperty("--galaxia-width");
      try {
        localStorage.removeItem(WIDTH_KEY);
      } catch {}
    });
    resizer.addEventListener("keydown", (e) => {
      if (sidebar.hidden) return;
      if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
        e.preventDefault();
        const cur = sidebar.getBoundingClientRect().width;
        applyGalaxiaWidth(cur + (e.key === "ArrowLeft" ? 24 : -24), true);
      }
    });
  }
  sidebar.innerHTML = `<header class="galaxia-panel-head">
    <span class="galaxia-head-brand">${icon("members", 16)}<strong class="galaxia-head-title">Galaxia 实时协作</strong></span>
    <span class="galaxia-head-status" hidden><i class="galaxia-head-dot"></i><span></span></span>
    <button type="button" class="library-icon" data-galaxia-refresh title="刷新协作" aria-label="刷新协作">↻</button>
    <button type="button" class="library-icon" data-galaxia-close title="关闭 Galaxia (Esc)" aria-label="关闭 Galaxia">${icon("close")}</button>
    </header>
    <div class="galaxia-mini-bar" id="galaxia-mini-bar">
      <div class="galaxia-mini-info">
        <span class="galaxia-mini-count" data-galaxia-count><i></i><span>0 位子代理</span></span>
        <span class="galaxia-disp-pill" data-galaxia-disp-pill data-state="idle">待命</span>
      </div>
    </div>
    <div class="galaxia-panel-content"></div>`;

  const pane = sidebar.querySelector(".galaxia-panel-content");
  const headTitle = sidebar.querySelector(".galaxia-head-title");
  const headStatus = sidebar.querySelector(".galaxia-head-status");
  const headStatusText = headStatus.querySelector("span");
  const miniCountEl = sidebar.querySelector("[data-galaxia-count]");
  const miniPillEl = sidebar.querySelector("[data-galaxia-disp-pill]");
  const closeBtn = sidebar.querySelector("[data-galaxia-close]");
  const refresh = sidebar.querySelector("[data-galaxia-refresh]");

  const choices = new Map();
  let owner = "";
  let current = null;
  let previousFocus;
  let viewingRecord = false;
  let starmapCtrl = null;
  let starmapContext = null;
  let starmapKey = "";

  function disposeStarmap() {
    if (starmapCtrl) {
      starmapCtrl.destroy?.();
      starmapCtrl = null;
    }
    starmapKey = "";
  }

  function closeConflictingRightPanels() {
    try {
      window.dispatchEvent(new CustomEvent("lumen:close-panel"));
    } catch {}
    const lumenPanel = container.querySelector("#lumen-panel") || document.querySelector("#lumen-panel");
    if (lumenPanel && !lumenPanel.hidden) {
      lumenPanel.hidden = true;
    }
  }

  function inferSessionStarmapContext(scope, run) {
    const rawId = run?.id || "";
    const isRealRoom = rawId && !rawId.startsWith("native:") && !rawId.startsWith("group:");
    const roomId = isRealRoom ? rawId : rawId.startsWith("group:") ? rawId.slice(6) : "";
    const ownerStr = String(scope?.owner || "");
    if (ownerStr === "chief") {
      return {
        level: "global",
        roomId: "",
        sessionId: "",
        projectPath: "",
        projectName: "",
        sessionTitle: "",
        agentType: "",
      };
    }
    const sessionId =
      run?.session_id ||
      (ownerStr && !ownerStr.startsWith("galaxia:") && !ownerStr.startsWith("chief") && ownerStr !== "new_chat"
        ? ownerStr.replace(/^(chat|session|past|native):/, "")
        : "");
    const projectPath = run?.project_dir || scope?.cwd || "";
    const sessionTitle = run?.goal || run?.title || scope?.title || "";
    const nativePrefix = rawId.startsWith("native:") ? rawId.slice(7).split(":")[0] : "";
    const agentType =
      run?.hive?.lead_agent ||
      run?.hive?.active_agent ||
      scope?.agent ||
      nativePrefix ||
      run?.members?.[0]?.agent_type ||
      "";
    return {
      level: "session",
      roomId,
      room: run || null,
      sessionId,
      projectPath,
      projectName: "",
      sessionTitle,
      agentType,
    };
  }

  function mountHiveView(run, tab) {
    viewingRecord = false;
    disposeStarmap();
    renderHive(pane, run, {
      avatar: hooks.avatar,
      markdown: hooks.markdown,
      stamp: hooks.stamp,
      tab,
      onOverviewPlanMount: hooks.onOverviewPlanMount,
      onUpdate: (next) => {
        if (next) {
          hooks.update?.(next);
          const sc = hooks.scope();
          const updated = sc.runs().find((r) => r.id === next.id) || next;
          current = updated;
          updateHeader(updated, sc.title, sc.runs());
          return updated;
        }
        const sc = hooks.scope();
        const latest = sc.runs().find((r) => r.id === run.id) || current || run;
        current = latest;
        updateHeader(latest, sc.title, sc.runs());
        return latest;
      },
      readRecord: (node, member) => {
        if (!member?.key) return;
        mountRecord(node, member, {
          transcript: hooks.transcript,
          quote: hooks.scope()?.canQuote
            ? (text) => {
                if (hooks.quote(text)) close({ restore: false });
              }
            : null,
        });
      },
    });
  }

  function mountDockedStarmap(ctx, { force = false } = {}) {
    viewingRecord = false;
    pane.__orchPaintSwarmFeed = null;
    const level = ctx.level || (ctx.roomId || ctx.sessionId ? "session" : ctx.projectPath ? "project" : "session");
    const nextKey = JSON.stringify([level, ctx.projectPath || "", ctx.roomId || "", ctx.sessionId || ""]);
    if (!force && starmapCtrl && starmapKey === nextKey && pane.querySelector(".galaxia-3l-root")) {
      if (level === "global") starmapCtrl.syncActivity();
      else starmapCtrl.setRoom?.(ctx.room || null);
      return;
    }
    disposeStarmap();
    starmapKey = nextKey;
    starmapCtrl = mountGalaxiaStarmap(pane, {
      level,
      projectPath: ctx.projectPath || "",
      projectName: ctx.projectName || "",
      sessionId: ctx.sessionId || "",
      sessionTitle: ctx.sessionTitle || "",
      roomId: ctx.roomId || "",
      room: ctx.room || null,
      agentType: ctx.agentType || "",
      compact: true,
      hideExit: true,
      enableEscape: false,
      avatar: ctx.avatar || hooks.avatar,
      markdown: ctx.markdown || hooks.markdown,
      getProjectFolders: ctx.getProjectFolders || null,
      isSessionRunning: hooks.isSessionRunning,
      onExit: () => close(),
      onRoomUpdate: (next) => {
        if (!next) return;
        ctx.onRoomUpdate?.(next);
        hooks.update?.(next);
        if (current?.id === next.id) {
          const sc = hooks.scope();
          updateHeader(next, sc.title, sc.runs());
        }
      },
      onOpenSession: ctx.onOpenSession || null,
      onOpenRoom: (rid) => {
        if (ctx.onOpenRoom) ctx.onOpenRoom(rid);
        else hooks.openStarmap?.(rid);
      },
      onReadRecord: (node, member) => {
        if (!member?.key) return;
        viewingRecord = true;
        disposeStarmap();
        mountRecord(pane, member, {
          transcript: hooks.transcript,
          quote: hooks.scope()?.canQuote
            ? (text) => {
                if (hooks.quote(text)) close({ restore: false });
              }
            : null,
        });
        const backBtn = pane.querySelector("[data-back]");
        if (backBtn) {
          backBtn.onclick = () => {
            viewingRecord = false;
            if (starmapContext) mountDockedStarmap(starmapContext, { force: true });
            else sync();
          };
        }
      },
    });
  }

  function updateMiniBar(run, allRuns = []) {
    if (!miniCountEl || !miniPillEl) return;
    const members = run?.members || [];
    const steps = run?.hive?.steps || [];
    const activeSubagents = run
      ? members.filter((m) => ["working", "running", "planning"].includes(m.status)).length +
        steps.filter((s) => ["working", "running", "planning"].includes(s.status)).length
      : 0;
    const totalCount = run ? members.length || steps.length : allRuns.reduce((n, r) => n + (r.members?.length || 0), 0);
    const pendingDisp = getPendingDispersion(run);
    const awaiting = pendingDisp && pendingDisp.status === "awaiting_confirm";
    const dispMode = run?.hive?.dispersion_mode || run?.dispersion_mode || "confirm";
    const st = run ? hiveStatus(run) : "idle";
    const isBusy = activeSubagents > 0 || st === "running" || st === "planning";

    miniCountEl.classList.toggle("is-busy", isBusy);
    miniCountEl.querySelector("span").textContent = activeSubagents > 0
      ? `${activeSubagents} 活跃 / 共 ${Math.max(totalCount, activeSubagents)} 位`
      : totalCount > 0
        ? `共 ${totalCount} 位子代理`
        : "暂无活跃子代理";

    if (awaiting) {
      miniPillEl.dataset.state = "awaiting_confirm";
      miniPillEl.textContent = "Dispersion 待确认";
    } else if (isBusy) {
      miniPillEl.dataset.state = "running";
      miniPillEl.textContent = dispMode === "auto" ? "全自动色散中" : "色散执行中";
    } else if (st === "completed" || st === "done") {
      miniPillEl.dataset.state = "done";
      miniPillEl.textContent = "已完成";
    } else if (st === "failed" || st === "error" || st === "interrupted") {
      miniPillEl.dataset.state = "failed";
      miniPillEl.textContent = "需关注";
    } else {
      miniPillEl.dataset.state = "idle";
      miniPillEl.textContent = dispMode === "auto" ? "全自动色散" : "确认后色散";
    }
  }

  function updateHeader(run, scopeTitle, allRuns = []) {
    updateMiniBar(run, allRuns);
    if (!run) {
      headTitle.textContent = "Galaxia 实时协作";
      headTitle.title = "Galaxia 实时协作";
      headStatus.hidden = true;
      return;
    }
    const title = run.goal || run.title || scopeTitle || "Galaxia 实时协作";
    headTitle.textContent = title;
    headTitle.title = title;
    if (run.hive?.mode === "native") {
      const busy = (run.members || []).some((m) => ["working", "running", "planning"].includes(m.status));
      headStatus.dataset.tone = busy ? "running" : "done";
      headStatusText.textContent = busy ? "进行中" : "已完成";
      headStatus.hidden = false;
      return;
    }
    const st = hiveStatus(run);
    const meta = HEAD_STATUS[st] || { text: st, tone: "muted" };
    headStatus.dataset.tone = meta.tone;
    headStatusText.textContent = meta.text;
    headStatus.hidden = false;
  }

  function close({ restore = true } = {}) {
    if (sidebar.hidden) return;
    disposeStarmap();
    starmapContext = null;
    viewingRecord = false;
    sidebar.hidden = true;
    trigger.setAttribute("aria-expanded", "false");
    pane.replaceChildren();
    pane.__orchPaintSwarmFeed = null;
    current = null;
    if (restore) (previousFocus?.isConnected && previousFocus.offsetHeight ? previousFocus :
      trigger.offsetHeight ? trigger : container.querySelector("#library-more"))?.focus({ preventScroll: true });
  }

  function sync({ id, tab, opening = false, skipFocus = false } = {}) {
    const scope = hooks.scope();
    const count = scope.total;
    const runs = scope.runs();
    const hasBusy = runs.some((r) => ["planning", "running", "working"].includes(r.hive?.status) || (r.hive?.steps || []).some((s) => ["pending", "planning", "working", "running"].includes(s.status)));
    trigger.querySelector("small").textContent = count || "";
    trigger.classList.toggle("has-active-galaxia", hasBusy);
    trigger.dataset.busy = hasBusy ? "1" : "";
    trigger.title = hasBusy
      ? `Galaxia · 协作进行中（${count} 位成员）`
      : count
        ? `Galaxia · ${count} 位成员`
        : "Galaxia · 查看实时协作与星图";
    if (sidebar.hidden && !opening) return;
    const ownerChanged = !opening && scope.owner !== owner;
    if (ownerChanged) {
      if (host.clientWidth < 640) return close({ restore: false });
      current = null;
    }
    owner = scope.owner;
    if (opening) closeConflictingRightPanels();
    if (opening && sidebar.hidden) previousFocus = document.activeElement;
    sidebar.hidden = false;
    trigger.setAttribute("aria-expanded", "true");
    const preferred = id || choices.get(owner);
    current = runs.find((r) => r.id === preferred) || runs[0];
    if (current) choices.set(owner, current.id);

    if (viewingRecord && !opening && !ownerChanged) return;
    if (opening || ownerChanged || !starmapContext) {
      starmapContext = inferSessionStarmapContext(scope, current);
    } else if (starmapContext.level === "session") {
      starmapContext.room = current || null;
    }
    if (starmapContext.level === "project") {
      const pLabel = starmapContext.projectName || String(starmapContext.projectPath || "").split(/[\\/]/).filter(Boolean).pop() || "项目";
      updateMiniBar(current, runs);
      headTitle.textContent = `Galaxia · ${pLabel}`;
      headTitle.title = starmapContext.projectPath || pLabel;
      headStatus.hidden = true;
    } else if (starmapContext.level === "global") {
      updateMiniBar(current, runs);
      headTitle.textContent = "Galaxia · 总览";
      headTitle.title = "Galaxia · 总览";
      headStatus.hidden = true;
    } else {
      updateHeader(current, starmapContext.sessionTitle || scope.title, runs);
    }
    if (starmapContext.level === "session" && current) {
      mountHiveView(current, tab);
    } else if (starmapContext.level === "session" && hooks.hasPlan?.()) {
      const planRoom = {
        id: `plan:${starmapContext.sessionId || scope.owner || "session"}`,
        title: starmapContext.sessionTitle || scope.title || "当前会话",
        goal: starmapContext.sessionTitle || "",
        session_id: starmapContext.sessionId || "",
        project_dir: starmapContext.projectPath || "",
        members: [],
        messages: [],
        hive: {
          mode: "native",
          status: "active",
          lead_agent: starmapContext.agentType || "",
          steps: [],
        },
      };
      mountHiveView(planRoom, tab || "overview");
    } else {
      mountDockedStarmap(starmapContext, { force: opening });
    }
    if (opening && !skipFocus) closeBtn.focus({ preventScroll: true });
  }

  function open(id, tab, { skipFocus = false } = {}) {
    starmapContext = null;
    viewingRecord = false;
    disposeStarmap();
    sync({ opening: true, id, tab, skipFocus });
  }
  function toggle() {
    if (sidebar.hidden) open();
    else close();
  }

  trigger.onclick = toggle;
  closeBtn.onclick = () => close();

  const onOpenStarmapEvent = (e) => {
    if (!sidebar.isConnected) {
      window.removeEventListener("galaxia:open-starmap", onOpenStarmapEvent);
      return;
    }
    const detail = e?.detail || {};
    closeConflictingRightPanels();
    if (sidebar.hidden) previousFocus = document.activeElement;
    const scope = hooks.scope();
    const runs = scope.runs();
    const preferred = detail.roomId || choices.get(scope.owner);
    current = runs.find((r) => r.id === preferred) || runs[0] || current;
    const inferredLevel =
      detail.level ||
      (detail.roomId || detail.sessionId ? "session" : detail.projectPath ? "project" : "session");
    owner = scope.owner;
    sidebar.hidden = false;
    trigger.setAttribute("aria-expanded", "true");
    starmapContext = {
      level: inferredLevel,
      projectPath: detail.projectPath || "",
      projectName: detail.projectName || "",
      sessionId: detail.sessionId || "",
      sessionTitle: detail.sessionTitle || "",
      roomId: detail.roomId || "",
      room: detail.room !== undefined ? detail.room : (inferredLevel === "session" && !detail.roomId && (!detail.sessionId || detail.sessionId === scope.owner) ? current || null : null),
      agentType: detail.agentType || "",
      avatar: detail.avatar || null,
      markdown: detail.markdown || null,
      getProjectFolders: detail.getProjectFolders || null,
      onRoomUpdate: detail.onRoomUpdate || null,
      onOpenSession: detail.onOpenSession || null,
      onOpenRoom: detail.onOpenRoom || null,
    };
    if (inferredLevel === "project") {
      const pLabel =
        starmapContext.projectName ||
        String(starmapContext.projectPath || "").split(/[\\/]/).filter(Boolean).pop() ||
        "项目";
      updateMiniBar(current, runs);
      headTitle.textContent = `Galaxia · ${pLabel}`;
      headTitle.title = starmapContext.projectPath || pLabel;
      headStatus.hidden = true;
    } else if (inferredLevel === "global") {
      updateMiniBar(current, runs);
      headTitle.textContent = "Galaxia · 总览";
      headTitle.title = "Galaxia · 总览";
      headStatus.hidden = true;
    } else {
      updateHeader(current, starmapContext.sessionTitle || scope.title, runs);
      const sLabel = starmapContext.sessionTitle || current?.goal || current?.title || scope.title || "对话";
      headTitle.textContent = `Galaxia · ${sLabel}`;
      headTitle.title = sLabel;
    }
    const targetRun = inferredLevel === "session" ? (starmapContext.room || current) : null;
    if (targetRun) {
      mountHiveView(targetRun, detail.tab || "starmap");
    } else {
      mountDockedStarmap(starmapContext, { force: true });
    }
    closeBtn.focus({ preventScroll: true });
  };
  window.addEventListener("galaxia:open-starmap", onOpenStarmapEvent);

  refresh.onclick = async () => {
    refresh.disabled = true;
    try {
      await hooks.refresh();
      if (starmapCtrl) {
        starmapCtrl.refresh();
      } else {
        sync();
      }
    } finally {
      refresh.disabled = false;
    }
  };

  sidebar.addEventListener("click", (e) => {
    const copy = e.target.closest("[data-copy-code]");
    if (copy) hooks.copyCode(copy);
  });
  sidebar.addEventListener(
    "toggle",
    (e) => {
      if (e.target.open && e.target.classList.contains("tl-node")) hooks.showBody(e.target);
    },
    true
  );
  container.addEventListener("click", (e) => {
    const button = e.target.closest("[data-open-galaxia-call]");
    if (button) open(button.dataset.openGalaxiaCall, "board");
  });
  document.addEventListener(
    "keydown",
    (e) => {
      if (sidebar.hidden || e.key !== "Escape" || e.isComposing || !sidebar.offsetWidth || document.querySelector("dialog[open]")) return;
      if (!sidebar.contains(e.target) && host.clientWidth >= 940) return;
      e.preventDefault();
      e.stopPropagation();
      const dispOverlay = pane.querySelector(".galaxia-dispersion-overlay");
      if (dispOverlay) {
        dispOverlay.querySelector("[data-disp-minimize]")?.click();
        return;
      }
      const closeDetails = pane.querySelector(".galaxia-drawer.is-open [data-drawer-close]");
      if (closeDetails) {
        closeDetails.click();
        return;
      }
      const back = pane.querySelector("[data-back]");
      if (back) back.click();
      else close();
    },
    true
  );

  return { sync, open, close, toggle, isOpen: () => !sidebar.hidden };
}
