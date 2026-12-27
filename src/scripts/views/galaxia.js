import { api } from "../api.js";
import { getService } from "../plugins/services.js";
import { escapeHtml as esc } from "../store.js";
import { ensureGalaxiaStarmapOverlay, mountGalaxiaStarmap } from "./galaxia-starmap.js";
import {
  STATUS, roomUi, glyphSearch, badgeAvatar, agentName, isAutonomousHive, hiveStatus,
  hiveProgress, handoffChain, stateTag, countMetrics,
} from "./galaxia-shared.js";
import {
  overviewHtml, nativeBoardHtml, autonomousBoardHtml, legacyBoardHtml, membersHtml,
} from "./galaxia-boards.js";
import { renderHiveMap } from "./galaxia-topology.js";
import { getPendingDispersion, getDispersionMode, normalizeScopeList } from "./galaxia-dispersion.js";
export { memberDisplayMeta, agentName, isAutonomousHive, hiveStatus, hiveBusy, hiveProgress, handoffChain, startAutonomousHive, openHive, swarmCalls, swarmResult } from "./galaxia-shared.js";
export { mountHiveTopology } from "./galaxia-topology.js";

export function renderHive(pane, room, { avatar, markdown, onUpdate, tab, readRecord, stamp }) {
  const native = room.hive.mode === "native";
  const projected = native || room.hive.mode === "group";
  const auto = isAutonomousHive(room);

  let ui = roomUi.get(room.id);
  if (!ui) {
    ui = {
      tab: "starmap",
      text: "",
      action: auto ? "steer" : "note",
      sending: false,
      acting: false,
      error: "",
      boardQuery: "",
      memberQuery: "",
      expanded: new Set(),
      dagView: null,
      pickedCell: null,
      pickedDevice: null,
      mapView: null,
      pickedStarNode: null,
      starView: null,
      drawerSteerText: "",
      modeBusy: false,
      dispOpen: true,
      dispKey: "",
      dispDraft: [],
      dispBusy: false,
      dispError: "",
      dispRejectReason: "",
    };
    roomUi.set(room.id, ui);
  }
  if (tab) ui.tab = tab;
  if (!tab && pane.querySelector(".hive-shell")?.dataset.room === room.id) {
    pane.__orchPaintSwarmFeed?.();
    return;
  }

  pane.innerHTML = `<div class="orch-shell hive-shell" data-room="${esc(room.id)}">
    <div class="hive-header">
      <div class="hive-tabs" role="tablist">
        <button class="tab-btn" type="button" role="tab" data-hive-tab="starmap">星图</button>
        <button class="tab-btn" type="button" role="tab" data-hive-tab="overview">概览</button>
        <button class="tab-btn" type="button" role="tab" data-hive-tab="board">消息板 <span class="hive-tab-badge" data-badge="board"></span></button>
        <button class="tab-btn" type="button" role="tab" data-hive-tab="members">成员 <span class="hive-tab-badge" data-badge="members"></span></button>
      </div>
      <div class="hive-meta"><strong class="hive-progress"></strong></div>
    </div>
    <div class="hive-lead-bar" ${projected ? "hidden" : ""}></div>
    <div class="hive-controls" ${projected ? "hidden" : ""}></div>
    <div class="hive-search-slot" hidden>
      <label class="swarm-search-box">
        ${glyphSearch(14)}
        <input type="search" class="swarm-search-input" aria-label="搜索协作内容" placeholder="搜索消息、成员或步骤…" />
      </label>
    </div>
    <section class="hive-feed"></section>
    <form class="hive-compose" ${projected ? "hidden" : ""}>
      <textarea class="harness-textarea" rows="2" aria-label="蜂巢消息" maxlength="2000" placeholder="输入插话引导主代理调整方向，或切换为仅记笔记…"></textarea>
      <div class="hive-toolbar"><select class="input" aria-label="发送模式">
        <option value="steer">插话引导（steer）</option>
        <option value="note">仅记笔记（note）</option>
      </select><span role="alert"></span><button class="btn btn-sm btn-primary" type="submit">发送引导</button></div>
    </form></div>`;

  const q = (sel) => pane.querySelector(sel);
  const feed = q(".hive-feed");
  const form = q(".hive-compose");
  const leadBar = q(".hive-lead-bar");
  const controlsBar = q(".hive-controls");
  const searchSlot = q(".hive-search-slot");
  const searchInput = q(".swarm-search-input");
  const input = form.querySelector("textarea");
  const actionSelect = form.querySelector("select");
  const send = form.querySelector("button");
  input.value = ui.text;
  actionSelect.value = ui.action;

  let current = room;
  let previous = "";
  let lastTab = "";
  let reading = "";
  let backTop = 0;
  let starmapCtrl = null;
  let starmapRoomId = "";
  ensureGalaxiaStarmapOverlay();

  function disposeStarmap() {
    if (starmapCtrl) {
      starmapCtrl.destroy?.();
      starmapCtrl = null;
      starmapRoomId = "";
    }
  }

  function syncSearchBar() {
    const showSearch = !reading && (ui.tab === "board" || ui.tab === "members");
    searchSlot.hidden = !showSearch;
    if (!showSearch) return;
    const isMembers = ui.tab === "members";
    const desiredPh = isMembers ? "搜索成员…" : "搜索消息、成员或步骤…";
    const desiredVal = isMembers ? ui.memberQuery : ui.boardQuery;
    if (searchInput.placeholder !== desiredPh) searchInput.placeholder = desiredPh;
    if (searchInput.value !== desiredVal && document.activeElement !== searchInput) {
      searchInput.value = desiredVal;
    }
  }

  function back() {
    const k = reading;
    reading = "";
    previous = "";
    paint();
    feed.scrollTop = backTop;
    [...feed.querySelectorAll("[data-open-record]")].find((el) => el.getAttribute("data-open-record") === k)?.focus({ preventScroll: true });
  }

  function paintControls() {
    if (projected || !form.isConnected) return;
    if (input.value !== ui.text) input.value = ui.text;
    if (actionSelect.value !== ui.action) actionSelect.value = ui.action;
    const isSteer = ui.action === "steer";
    actionSelect.disabled = ui.sending || ui.acting;
    send.disabled = ui.sending || ui.acting;
    send.textContent = isSteer ? "发送引导" : "记录笔记";
    input.placeholder = isSteer
      ? "插话引导主代理调整计划或补充约束（Ctrl+Enter 发送）…"
      : "仅记录到看板，不打断当前执行（Ctrl+Enter 发送）…";
    form.querySelector("[role=alert]").textContent = ui.error;

    const st = hiveStatus(current);
    const active = current.hive?.active_agent || current.hive?.lead_agent || current.members?.[0]?.agent_type;
    const chain = handoffChain(current);
    const maxTurns = current.hive?.max_turns || null;
    const turn = current.hive?.turn ?? 0;

    if (auto || active || maxTurns != null) {
      leadBar.hidden = false;
      leadBar.innerHTML = `
        ${active ? `<span class="hive-lead-badge">${badgeAvatar(avatar, active, agentName(current, active))}<span>${esc(agentName(current, active))}</span></span>` : ""}
        ${chain.length > 1 ? `<span class="hive-lead-chain" title="控制权移交链路">${esc(chain.map((k) => agentName(current, k)).join(" → "))}</span>` : ""}
        ${stateTag(st)}
        ${maxTurns != null ? `<span class="hive-turn-pill">${esc(String(turn))} / ${esc(String(maxTurns))} 轮</span>` : ""}
      `;
    } else {
      leadBar.hidden = true;
    }

    const dis = ui.acting ? "disabled" : "";
    if (st === "planning" || st === "running") {
      controlsBar.hidden = false;
      controlsBar.innerHTML = `<span class="hive-controls-label">${esc(STATUS[st])} · 可随时干预</span>
        <button type="button" class="btn btn-sm" data-hive-action="pause" ${dis}>暂停</button>
        <button type="button" class="btn btn-sm" data-hive-action="cancel" ${dis}>中止</button>`;
    } else if (st === "paused") {
      controlsBar.hidden = false;
      controlsBar.innerHTML = `<span class="hive-controls-label">已暂停 · 可继续或插话引导</span>
        <button type="button" class="btn btn-sm" data-hive-action="resume" ${dis}>继续</button>
        <button type="button" class="btn btn-sm" data-hive-action="cancel" ${dis}>中止</button>`;
    } else if (auto) {
      controlsBar.hidden = false;
      controlsBar.innerHTML = `<span class="hive-controls-label">${esc(STATUS[st] || st)}</span>`;
    } else {
      controlsBar.hidden = true;
    }
  }

  function syncDispersionDraft() {
    const pd = getPendingDispersion(current);
    if (!pd || pd.status !== "awaiting_confirm") {
      ui.dispKey = "";
      ui.dispDraft = [];
      ui.dispError = "";
      return;
    }
    const nextKey = String(pd.id || pd.created_at_ms || JSON.stringify((pd.tasks || []).map((t) => [t.agent, t.role, t.task])));
    if (ui.dispKey !== nextKey) {
      ui.dispKey = nextKey;
      ui.dispOpen = true;
      ui.dispError = "";
      ui.dispDraft = (Array.isArray(pd.tasks) ? pd.tasks : []).map((t) => ({
        ...t,
        agent: t.agent || t.agent_type || "codex",
        role: t.role || "",
        task: t.task || t.description || t.brief || "",
        files: normalizeScopeList(t),
      }));
    }
  }

  function paint() {
    if (!feed.isConnected) return;
    current = onUpdate() || current;
    syncDispersionDraft();
    const steps = current.hive.steps || [];
    const st = hiveStatus(current);
    const metrics = countMetrics(current);
    const pd = getPendingDispersion(current);
    const signature = JSON.stringify([
      ui.tab,
      ui.boardQuery,
      ui.memberQuery,
      ui.pickedCell,
      ui.pickedDevice,
      ui.pickedStarNode,
      ui.dispOpen,
      ui.dispBusy,
      ui.dispError,
      ui.dispKey,
      ui.dispDraft,
      ui.modeBusy,
      getDispersionMode(current),
      pd?.status,
      [...ui.expanded],
      st,
      current.hive.active_agent,
      current.hive.lead_agent,
      current.hive.handoff_chain,
      current.hive.turn,
      current.hive.max_turns,
      (current.messages || []).length,
      current.messages?.at(-1)?.id,
      steps.map((s) => [s.id, s.kind, s.status, s.agent, s.from_agent, s.to_agent, s.target_agent, s.role, s.task, s.title, s.error, s.reply_id, s.result, s.summary, s.reason]),
      (current.members || []).map((m) => [m.key, m.display_name, m.role, m.status, m.model, m.parent, m.depth, m.record?.updated_at, m.record?.last_message]),
    ]);
    paintControls();
    syncSearchBar();
    if (signature === previous) return;
    previous = signature;

    q('[data-badge="board"]').textContent = metrics.boardCount || "";
    q('[data-badge="members"]').textContent = metrics.memberCount || "";
    q(".hive-progress").textContent = projected || auto ? "" : hiveProgress(current);
    pane.querySelectorAll("[data-hive-tab]").forEach((b) => {
      const active = b.dataset.hiveTab === ui.tab;
      b.classList.toggle("is-active", active);
      b.setAttribute("aria-selected", active ? "true" : "false");
    });

    if (reading && current.members.some((m) => m.key === reading)) return;
    reading = "";
    syncSearchBar();

    if (ui.tab === "starmap") {
      if (!starmapCtrl || starmapRoomId !== current.id || !feed.querySelector(".galaxia-3l-root")) {
        disposeStarmap();
        starmapRoomId = current.id;
        starmapCtrl = mountGalaxiaStarmap(feed, {
          level: "session",
          room: current,
          roomId: current.id,
          projectPath: current.project_dir || "",
          sessionTitle: current.goal || current.title || "",
          compact: true,
          exitLabel: "概览",
          enableEscape: false,
          avatar,
          markdown,
          onExit: () => {
            ui.tab = "overview";
            previous = "";
            paint();
          },
          onRoomUpdate: (next) => {
            if (next?.hive || next?.id) onUpdate(next);
          },
          onReadRecord: (node, member) => {
            if (!member?.key) return;
            disposeStarmap();
            reading = member.key;
            backTop = 0;
            syncSearchBar();
            readRecord(feed, member);
            feed.querySelector("[data-back]")?.focus({ preventScroll: true });
          },
        });
      } else {
        starmapCtrl.setRoom?.(current);
      }
      lastTab = ui.tab;
      return;
    }

    disposeStarmap();

    const nearEnd = feed.scrollHeight - feed.clientHeight - feed.scrollTop < 60;
    const top = feed.scrollTop;
    const openDetails = new Set(
      [...feed.querySelectorAll("details[open]")].map((d) => d.closest("[data-step-idx]")?.dataset.stepIdx).filter(Boolean)
    );

    feed.innerHTML =
      ui.tab === "overview"
        ? overviewHtml(current, avatar, stamp)
        : ui.tab === "board"
          ? native
            ? nativeBoardHtml(current, avatar, stamp, ui.boardQuery)
            : auto
              ? autonomousBoardHtml(current, avatar, markdown, ui.boardQuery, ui.expanded)
              : legacyBoardHtml(current, avatar, markdown, ui.boardQuery, ui.expanded)
          : ui.tab === "members"
            ? membersHtml(current, avatar, stamp, ui.memberQuery)
            : renderHiveMap(current, avatar, ui);

    if (ui.tab === "flow") mountHiveMapInteractions();

    if (openDetails.size) {
      feed.querySelectorAll("[data-step-idx]").forEach((card) => {
        if (openDetails.has(card.dataset.stepIdx)) {
          const det = card.querySelector("details");
          if (det) det.open = true;
        }
      });
    }
    feed.scrollTop =
      !native && ui.tab === "board" && !ui.boardQuery && (nearEnd || lastTab !== ui.tab)
        ? feed.scrollHeight
        : lastTab === ui.tab
          ? top
          : 0;
    lastTab = ui.tab;
  }

  async function runAction(action, content = "") {
    if (projected || ui.acting) return;
    ui.acting = true;
    ui.error = "";
    paintControls();
    try {
      const next = await api.hiveMessage(room.id, content, action);
      if (next?.hive) onUpdate(next);
      else {
        previous = "";
        paint();
      }
    } catch (e) {
      ui.error = String(e?.message || e);
    } finally {
      ui.acting = false;
      if (form.isConnected) {
        previous = "";
        paint();
      } else if (pane.querySelector(".hive-shell")?.dataset.room === room.id) {
        pane.__orchPaintSwarmFeed?.();
      }
    }
  }

  let suppressMapClick = false;

  function openMapCellAction(cellId) {
    if (!cellId) return;
    if (cellId === "__root__") {
      ui.tab = "overview";
      previous = "";
      paint();
      return;
    }
    if (native) {
      const member = current.members.find((m) => m.key === cellId);
      if (!member) return;
      reading = cellId;
      backTop = feed.scrollTop;
      syncSearchBar();
      readRecord(feed, member);
      feed.querySelector("[data-back]")?.focus({ preventScroll: true });
      return;
    }
    if (current.hive?.mode === "group") {
      ui.tab = "members";
      previous = "";
      paint();
      return;
    }
    const cellBtn = feed.querySelector(`.hive-cell-mark[data-cell-id="${cellId.replace(/"/g, '\\"')}"]`);
    const replyId = cellBtn?.getAttribute("data-reply-target");
    if (replyId && !auto) {
      ui.tab = "board";
      ui.boardQuery = "";
      searchInput.value = "";
      paint();
      feed.querySelector(`[data-id="${replyId}"]`)?.scrollIntoView({ block: "center" });
      return;
    }
    const stepTarget = cellBtn?.getAttribute("data-step-target");
    if (stepTarget != null) {
      ui.tab = "board";
      ui.boardQuery = "";
      searchInput.value = "";
      paint();
      feed.querySelector(`[data-step-idx="${stepTarget}"]`)?.scrollIntoView({ block: "center" });
    }
  }

  function mountStarmapInteractions() {
    const wrap = feed.querySelector(".galaxia-starmap-wrap");
    if (!wrap) return;
    const viewport = wrap.querySelector(".galaxia-canvas-viewport");
    const stage = wrap.querySelector(".galaxia-stage");
    const readout = wrap.querySelector('[data-star-zoom="reset"]');
    if (!viewport || !stage) return;

    const mw = Math.max(480, Number(wrap.dataset.mw) || 920);
    const mh = Math.max(360, Number(wrap.dataset.mh) || 560);
    const viewSize = () => ({ vw: viewport.clientWidth || 680, vh: viewport.clientHeight || 420 });
    const clampScale = (s) => Math.max(0.45, Math.min(2.0, s));
    const computeFit = () => {
      const { vw, vh } = viewSize();
      const s = clampScale(Math.min((vw - 24) / mw, (vh - 24) / mh, 1.08));
      return { roomId: current.id, scale: s, tx: (vw - mw * s) / 2, ty: (vh - mh * s) / 2 };
    };
    const applyView = () => {
      const v = ui.starView;
      stage.style.transform = `translate(${v.tx.toFixed(1)}px, ${v.ty.toFixed(1)}px) scale(${v.scale.toFixed(3)})`;
      if (readout) readout.textContent = `${Math.round(v.scale * 100)}%`;
    };
    const zoomAround = (factor, clientX, clientY) => {
      const rect = viewport.getBoundingClientRect();
      const px = clientX != null ? clientX - rect.left : (rect.width || 680) / 2;
      const py = clientY != null ? clientY - rect.top : (rect.height || 420) / 2;
      const v = ui.starView;
      const nextScale = clampScale(v.scale * factor);
      const ratio = nextScale / v.scale;
      v.tx = px - (px - v.tx) * ratio;
      v.ty = py - (py - v.ty) * ratio;
      v.scale = nextScale;
      applyView();
    };

    if (!ui.starView || ui.starView.roomId !== current.id) {
      ui.starView = computeFit();
    }
    applyView();

    wrap.querySelectorAll("[data-star-zoom]").forEach((btn) => {
      btn.onclick = (e) => {
        e.stopPropagation();
        const act = btn.dataset.starZoom;
        if (act === "in") zoomAround(1.22);
        else if (act === "out") zoomAround(0.82);
        else if (act === "reset") {
          const { vw, vh } = viewSize();
          ui.starView = { roomId: current.id, scale: 1, tx: (vw - mw) / 2, ty: (vh - mh) / 2 };
          applyView();
        } else if (act === "fit") {
          ui.starView = computeFit();
          applyView();
        }
      };
    });

    viewport.addEventListener(
      "wheel",
      (e) => {
        if (e.target.closest(".galaxia-drawer") || e.target.closest(".galaxia-dispersion-overlay")) return;
        e.preventDefault();
        zoomAround(e.deltaY < 0 ? 1.12 : 0.89, e.clientX, e.clientY);
      },
      { passive: false }
    );

    let drag = null;
    viewport.addEventListener("pointerdown", (e) => {
      if (
        e.button !== 0 ||
        e.target.closest(".galaxia-drawer") ||
        e.target.closest(".galaxia-dispersion-overlay") ||
        e.target.closest(".galaxia-agent-node") ||
        e.target.closest(".galaxia-center-node") ||
        e.target.closest(".galaxia-lumen-sat")
      ) return;
      drag = { x: e.clientX, y: e.clientY, tx: ui.starView.tx, ty: ui.starView.ty, moved: false, id: e.pointerId };
    });
    viewport.addEventListener("pointermove", (e) => {
      if (!drag || e.pointerId !== drag.id) return;
      const dx = e.clientX - drag.x;
      const dy = e.clientY - drag.y;
      if (!drag.moved && Math.hypot(dx, dy) > 4) {
        drag.moved = true;
        viewport.classList.add("is-panning");
        try { viewport.setPointerCapture(e.pointerId); } catch {}
      }
      if (drag.moved) {
        ui.starView.tx = drag.tx + dx;
        ui.starView.ty = drag.ty + dy;
        applyView();
      }
    });
    const endDrag = (e) => {
      if (!drag || (e.pointerId != null && e.pointerId !== drag.id)) return;
      if (drag.moved) {
        suppressMapClick = true;
        setTimeout(() => { suppressMapClick = false; }, 0);
      }
      viewport.classList.remove("is-panning");
      try { viewport.releasePointerCapture(drag.id); } catch {}
      drag = null;
    };
    viewport.addEventListener("pointerup", endDrag);
    viewport.addEventListener("pointercancel", endDrag);

    // Sync editable Dispersion fields without losing caret focus
    wrap.addEventListener("input", (e) => {
      const el = e.target;
      if (el.matches("[data-starmap-steer-input]")) {
        ui.drawerSteerText = el.value;
        return;
      }
      if (el.matches("[data-disp-reject-reason]")) {
        ui.dispRejectReason = el.value;
        return;
      }
      if (el.matches("[data-disp-field]")) {
        const idx = Number(el.dataset.dispIdx);
        const field = el.dataset.dispField;
        if (ui.dispDraft[idx]) ui.dispDraft[idx][field] = el.value;
      }
    });
    wrap.addEventListener("change", (e) => {
      const el = e.target;
      if (el.matches("[data-disp-field='agent']")) {
        const idx = Number(el.dataset.dispIdx);
        if (ui.dispDraft[idx]) ui.dispDraft[idx].agent = el.value;
      }
    });
    wrap.addEventListener("keydown", (e) => {
      const el = e.target;
      if (el.matches("[data-disp-scope-input]") && e.key === "Enter") {
        e.preventDefault();
        const idx = Number(el.dataset.dispScopeInput);
        const val = el.value.trim();
        if (val && ui.dispDraft[idx]) {
          const cur = normalizeScopeList(ui.dispDraft[idx]);
          if (!cur.includes(val)) cur.push(val);
          ui.dispDraft[idx].files = cur;
          ui.dispDraft[idx].write_scope = cur;
          previous = "";
          paint();
        }
      }
    });

    wrap.onclick = async (e) => {
      if (suppressMapClick) return;
      const t = e.target;

      if (t.closest("[data-open-lumen]")) {
        getService("lumen")?.open?.();
        return;
      }
      if (t.closest("[data-disp-minimize]")) {
        ui.dispOpen = false;
        previous = "";
        paint();
        return;
      }
      if (t.closest("[data-disp-reopen]")) {
        ui.dispOpen = true;
        previous = "";
        paint();
        return;
      }
      const modeBtn = t.closest("[data-disp-mode]");
      if (modeBtn && !ui.modeBusy) {
        const mode = modeBtn.dataset.dispMode;
        ui.modeBusy = true;
        previous = "";
        paint();
        try {
          const next = await api.galaxiaSetDispersionMode(current.id, mode);
          if (next?.hive || next?.id) onUpdate(next);
          else {
            current.hive.dispersion_mode = mode;
            onUpdate(current);
          }
        } catch (err) {
          ui.error = String(err?.message || err);
        } finally {
          ui.modeBusy = false;
          previous = "";
          paint();
        }
        return;
      }
      const scopeDel = t.closest("[data-disp-scope-del]");
      if (scopeDel) {
        const [iStr, fiStr] = scopeDel.dataset.dispScopeDel.split(":");
        const idx = Number(iStr);
        const fi = Number(fiStr);
        if (ui.dispDraft[idx]) {
          const cur = normalizeScopeList(ui.dispDraft[idx]);
          cur.splice(fi, 1);
          ui.dispDraft[idx].files = cur;
          ui.dispDraft[idx].write_scope = cur;
          previous = "";
          paint();
        }
        return;
      }
      const remBtn = t.closest("[data-disp-remove]");
      if (remBtn) {
        ui.dispDraft.splice(Number(remBtn.dataset.dispRemove), 1);
        previous = "";
        paint();
        return;
      }
      if (t.closest("[data-disp-confirm]") && !ui.dispBusy) {
        ui.dispBusy = true;
        ui.dispError = "";
        previous = "";
        paint();
        try {
          const tasks = ui.dispDraft.map((d) => ({
            ...d,
            agent: d.agent,
            role: d.role,
            task: d.task,
            files: normalizeScopeList(d),
            write_scope: normalizeScopeList(d),
          }));
          const next = await api.galaxiaConfirmDispersion(current.id, tasks);
          ui.dispKey = "";
          ui.dispOpen = false;
          if (next?.hive || next?.id) onUpdate(next);
        } catch (err) {
          ui.dispError = String(err?.message || err);
        } finally {
          ui.dispBusy = false;
          previous = "";
          paint();
        }
        return;
      }
      if (t.closest("[data-disp-reject]") && !ui.dispBusy) {
        ui.dispBusy = true;
        ui.dispError = "";
        previous = "";
        paint();
        try {
          const next = await api.galaxiaRejectDispersion(current.id, String(ui.dispRejectReason || "").trim());
          ui.dispRejectReason = "";
          ui.dispKey = "";
          if (next?.hive || next?.id) onUpdate(next);
        } catch (err) {
          ui.dispError = String(err?.message || err);
        } finally {
          ui.dispBusy = false;
          previous = "";
          paint();
        }
        return;
      }
      if (t.closest("[data-starmap-drawer-close]")) {
        ui.pickedStarNode = null;
        previous = "";
        paint();
        return;
      }
      const starmapAction = t.closest("[data-starmap-action]");
      if (starmapAction) {
        runAction(starmapAction.dataset.starmapAction, "");
        return;
      }
      if (t.closest("[data-starmap-steer-send]")) {
        const text = String(ui.drawerSteerText || "").trim();
        if (!text) return;
        ui.drawerSteerText = "";
        runAction("steer", text);
        return;
      }
      const starNode = t.closest("[data-star-node]");
      if (starNode) {
        ui.pickedStarNode = starNode.dataset.starNode;
        previous = "";
        paint();
        return;
      }
      if (t.closest(".galaxia-drawer") || t.closest(".galaxia-dispersion-overlay") || t.closest(".galaxia-center-node")) return;
      if (ui.pickedStarNode) {
        ui.pickedStarNode = null;
        previous = "";
        paint();
      }
    };
  }

  function mountHiveMapInteractions() {
    const wrap = feed.querySelector(".hive-map-wrap");
    if (!wrap) return;
    const viewport = wrap.querySelector(".hive-map-viewport");
    const stage = wrap.querySelector(".hive-map-stage");
    const readout = wrap.querySelector('[data-map-zoom="reset"]');
    if (!viewport || !stage) return;

    const mw = Math.max(240, Number(wrap.dataset.mw) || 520);
    const mh = Math.max(180, Number(wrap.dataset.mh) || 340);
    const bx = Number(wrap.dataset.bx) || 0;
    const by = Number(wrap.dataset.by) || 0;
    const bw = Math.max(160, Number(wrap.dataset.bw) || mw);
    const bh = Math.max(120, Number(wrap.dataset.bh) || mh);

    const viewSize = () => ({
      vw: viewport.clientWidth || 440,
      vh: viewport.clientHeight || 340,
    });

    const clampScale = (s) => Math.max(0.45, Math.min(2.2, s));

    const computeFit = () => {
      const { vw, vh } = viewSize();
      const s = clampScale(Math.min((vw - 12) / bw, (vh - 12) / bh, 1.32));
      return {
        roomId: current.id,
        scale: s,
        tx: (vw - bw * s) / 2 - bx * s,
        ty: (vh - bh * s) / 2 - by * s,
      };
    };

    const computeReset = () => {
      const { vw, vh } = viewSize();
      const s = 1;
      return {
        roomId: current.id,
        scale: s,
        tx: (vw - bw * s) / 2 - bx * s,
        ty: (vh - bh * s) / 2 - by * s,
      };
    };

    const applyView = () => {
      const v = ui.mapView;
      stage.style.transform = `translate(${v.tx.toFixed(1)}px, ${v.ty.toFixed(1)}px) scale(${v.scale.toFixed(3)})`;
      if (readout) readout.textContent = `${Math.round(v.scale * 100)}%`;
    };

    const zoomAround = (factor, clientX, clientY) => {
      const rect = viewport.getBoundingClientRect();
      const px = clientX != null ? clientX - rect.left : (rect.width || 440) / 2;
      const py = clientY != null ? clientY - rect.top : (rect.height || 340) / 2;
      const v = ui.mapView;
      const nextScale = clampScale(v.scale * factor);
      const ratio = nextScale / v.scale;
      v.tx = px - (px - v.tx) * ratio;
      v.ty = py - (py - v.ty) * ratio;
      v.scale = nextScale;
      applyView();
    };

    if (!ui.mapView || ui.mapView.roomId !== current.id) {
      ui.mapView = computeFit();
    }
    applyView();

    const tagsBar = wrap.querySelector(".hive-map-tags");
    if (tagsBar) {
      tagsBar.onclick = (e) => {
        const devBtn = e.target.closest("[data-pick-device]");
        if (!devBtn) return;
        const idx = Number(devBtn.getAttribute("data-pick-device"));
        ui.pickedDevice = ui.pickedDevice === idx ? null : idx;
        ui.pickedCell = null;
        previous = "";
        paint();
      };
    }

    wrap.querySelectorAll("[data-map-zoom]").forEach((btn) => {
      btn.onclick = (e) => {
        e.stopPropagation();
        const act = btn.dataset.mapZoom;
        if (act === "in") zoomAround(1.25);
        else if (act === "out") zoomAround(0.8);
        else if (act === "reset") {
          ui.mapView = computeReset();
          applyView();
        } else if (act === "fit") {
          ui.mapView = computeFit();
          applyView();
        }
      };
    });

    viewport.addEventListener(
      "wheel",
      (e) => {
        if (e.target.closest(".hive-map-sheet")) return;
        e.preventDefault();
        const factor = e.deltaY < 0 ? 1.14 : 0.88;
        zoomAround(factor, e.clientX, e.clientY);
      },
      { passive: false }
    );

    let drag = null;
    viewport.addEventListener("pointerdown", (e) => {
      if (e.button !== 0 || e.target.closest(".hive-map-sheet")) return;
      drag = { x: e.clientX, y: e.clientY, tx: ui.mapView.tx, ty: ui.mapView.ty, moved: false, id: e.pointerId };
    });
    viewport.addEventListener("pointermove", (e) => {
      if (!drag || e.pointerId !== drag.id) return;
      const dx = e.clientX - drag.x;
      const dy = e.clientY - drag.y;
      if (!drag.moved && Math.hypot(dx, dy) > 4) {
        drag.moved = true;
        viewport.classList.add("is-panning");
        try {
          viewport.setPointerCapture(e.pointerId);
        } catch {
          // Ignore synthetic events without active pointer capture.
        }
      }
      if (drag.moved) {
        ui.mapView.tx = drag.tx + dx;
        ui.mapView.ty = drag.ty + dy;
        applyView();
      }
    });
    const endDrag = (e) => {
      if (!drag || (e.pointerId != null && e.pointerId !== drag.id)) return;
      if (drag.moved) {
        suppressMapClick = true;
        setTimeout(() => {
          suppressMapClick = false;
        }, 0);
      }
      viewport.classList.remove("is-panning");
      try {
        viewport.releasePointerCapture(drag.id);
      } catch {
        // Ignore if not captured.
      }
      drag = null;
    };
    viewport.addEventListener("pointerup", endDrag);
    viewport.addEventListener("pointercancel", endDrag);

    viewport.onclick = (e) => {
      if (suppressMapClick) return;
      const target = e.target;

      // Sheet controls
      if (target.closest("[data-sheet-close]")) {
        ui.pickedCell = null;
        ui.pickedDevice = null;
        previous = "";
        paint();
        return;
      }
      if (target.closest("[data-sheet-open]")) {
        openMapCellAction(ui.pickedCell);
        return;
      }
      const pickFromSheet = target.closest("[data-pick-cell]");
      if (pickFromSheet) {
        ui.pickedCell = pickFromSheet.getAttribute("data-pick-cell");
        ui.pickedDevice = null;
        previous = "";
        paint();
        return;
      }
      if (target.closest(".hive-map-sheet")) return;

      // Hex node button: first click selects + opens detail card, second click opens record / step.
      const cellBtn = target.closest("[data-cell-id]");
      if (cellBtn) {
        const cellId = cellBtn.getAttribute("data-cell-id");
        if (ui.pickedCell === cellId) {
          openMapCellAction(cellId);
        } else {
          ui.pickedCell = cellId;
          ui.pickedDevice = null;
          previous = "";
          paint();
        }
        return;
      }

      // Device/group tag pill
      const devBtn = target.closest("[data-pick-device]");
      if (devBtn) {
        const idx = Number(devBtn.getAttribute("data-pick-device"));
        ui.pickedDevice = ui.pickedDevice === idx ? null : idx;
        ui.pickedCell = null;
        previous = "";
        paint();
        return;
      }

      // Empty map canvas tap clears selection.
      if (ui.pickedCell != null || ui.pickedDevice != null) {
        ui.pickedCell = null;
        ui.pickedDevice = null;
        previous = "";
        paint();
      }
    };
  }

  function handleFeedActivation(target) {
    if (suppressMapClick) return;
    if (target.closest(".galaxia-canvas-viewport") && !target.closest("[data-open-record]")) return;
    if (target.closest(".hive-map-viewport")) return;
    if (reading && target.closest("[data-back]")) return back();

    const expandBtn = target.closest("[data-toggle-expand]");
    if (expandBtn) {
      const key = expandBtn.getAttribute("data-toggle-expand");
      if (ui.expanded.has(key)) ui.expanded.delete(key);
      else ui.expanded.add(key);
      previous = "";
      paint();
      return;
    }

    const switchTabEl = target.closest("[data-switch-tab]");
    if (switchTabEl) {
      ui.tab = switchTabEl.getAttribute("data-switch-tab");
      previous = "";
      paint();
      return;
    }

    const recordKey = target.closest("[data-open-record]")?.getAttribute("data-open-record");
    if (native && recordKey) {
      const member = current.members.find((m) => m.key === recordKey);
      if (!member) return;
      reading = recordKey;
      backTop = feed.scrollTop;
      syncSearchBar();
      readRecord(feed, member);
      feed.querySelector("[data-back]")?.focus({ preventScroll: true });
      return;
    }

    const jumpIdx = target.closest("[data-jump-step]")?.getAttribute("data-jump-step");
    if (jumpIdx != null) {
      ui.tab = "board";
      ui.boardQuery = "";
      searchInput.value = "";
      paint();
      feed.querySelector(`[data-step-idx="${jumpIdx}"]`)?.scrollIntoView({ block: "center" });
      return;
    }

    const id = target.closest("[data-reply]")?.getAttribute("data-reply");
    if (!id) return;
    ui.tab = "board";
    ui.boardQuery = "";
    searchInput.value = "";
    paint();
    feed.querySelector(`[data-id="${id}"]`)?.scrollIntoView({ block: "center" });
  }

  pane.__orchPaintSwarmFeed = paint;
  pane.querySelectorAll("[data-hive-tab]").forEach((b) => {
    b.onclick = () => {
      ui.tab = b.dataset.hiveTab;
      if (reading) {
        reading = "";
      }
      previous = "";
      paint();
    };
  });
  searchInput.oninput = () => {
    if (ui.tab === "members") ui.memberQuery = searchInput.value;
    else ui.boardQuery = searchInput.value;
    paint();
  };
  controlsBar.onclick = (e) => {
    const actionBtn = e.target.closest("[data-hive-action]");
    if (!actionBtn || actionBtn.disabled) return;
    runAction(actionBtn.dataset.hiveAction, "");
  };
  feed.onclick = (e) => handleFeedActivation(e.target);
  feed.onkeydown = (e) => {
    if (e.key === "Escape" && (ui.pickedCell != null || ui.pickedDevice != null)) {
      e.preventDefault();
      e.stopPropagation();
      ui.pickedCell = null;
      ui.pickedDevice = null;
      previous = "";
      paint();
    }
  };
  input.oninput = () => {
    ui.text = input.value;
  };
  actionSelect.onchange = () => {
    ui.action = actionSelect.value;
    paintControls();
  };
  input.onkeydown = (e) => {
    if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && !e.isComposing && !e.repeat) {
      e.preventDefault();
      form.requestSubmit();
    }
  };
  form.onsubmit = async (e) => {
    e.preventDefault();
    if (projected || ui.sending || !ui.text.trim() || send.disabled) return;
    const raw = ui.text;
    const action = ui.action || "steer";
    ui.sending = true;
    ui.error = "";
    paintControls();
    try {
      const next = await api.hiveMessage(room.id, raw.trim(), action);
      if (!next?.hive) throw new Error("未确认消息状态，请先刷新");
      if (ui.text === raw) ui.text = "";
      ui.tab = "board";
      onUpdate(next);
    } catch (err) {
      ui.error = String(err?.message || err);
    } finally {
      ui.sending = false;
      if (form.isConnected) {
        input.value = ui.text;
        actionSelect.value = ui.action;
        previous = "";
        paint();
      } else if (pane.querySelector(".hive-shell")?.dataset.room === room.id) {
        pane.__orchPaintSwarmFeed?.();
      }
    }
  };
  paint();
}
