import { api } from "astrism/scripts/api.js";
import { getService } from "astrism/scripts/plugins/services.js";
import { escapeHtml as esc } from "astrism/scripts/store.js";
import { ensureGalaxiaStarmapOverlay, mountGalaxiaStarmap } from "./galaxia-starmap.js";
import {
  STATUS, roomUi, glyphSearch, badgeAvatar, agentName, isAutonomousHive, hiveStatus,
  hiveProgress, handoffChain, stateTag, countMetrics,
} from "./galaxia-shared.js";
import {
  overviewHtml, nativeBoardHtml, autonomousBoardHtml, legacyBoardHtml, membersHtml,
} from "./galaxia-boards.js";
import { getPendingDispersion, getDispersionMode, normalizeScopeList, submitDispersion, syncDispersionDraft } from "./galaxia-dispersion.js";
export { memberDisplayMeta, agentName, isAutonomousHive, hiveStatus, hiveBusy, hiveProgress, handoffChain, startAutonomousHive, openHive, galaxiaCalls, galaxiaResult } from "./galaxia-shared.js";

export function renderHive(pane, room, { avatar, markdown, onUpdate, tab, readRecord, stamp, onOverviewPlanMount }) {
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

  pane.__disposeGalaxiaHive?.();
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
      <label class="galaxia-search-box">
        ${glyphSearch(14)}
        <input type="search" class="galaxia-search-input" aria-label="搜索协作内容" placeholder="搜索消息、成员或步骤…" />
      </label>
    </div>
    <section class="hive-feed"></section>
    <form class="hive-compose" ${projected ? "hidden" : ""}>
      <textarea class="harness-textarea" rows="2" aria-label="Galaxia 协作消息" maxlength="2000" placeholder="输入插话引导主代理调整方向，或切换为仅记笔记…"></textarea>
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
  const searchInput = q(".galaxia-search-input");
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

  pane.__disposeGalaxiaHive = () => {
    disposeStarmap();
    pane.__orchPaintSwarmFeed = null;
    pane.__disposeGalaxiaHive = null;
  };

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
    } else if (st === "awaiting_confirm") {
      controlsBar.hidden = false;
      controlsBar.innerHTML = '<span class="hive-controls-label">请在星图确认或退回方案</span>' +
        '<button type="button" class="btn btn-sm" data-hive-action="cancel" ' + dis + '>中止</button>';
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

  function paint() {
    if (!feed.isConnected) return;
    current = onUpdate() || current;
    syncDispersionDraft(current, ui);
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
      steps.map((s) => [s.id, s.kind, s.status, s.agent, s.from_agent, s.to_agent, s.target_agent, s.role, s.task, s.worktree_state, s.title, s.error, s.reply_id, s.result, s.summary, s.reason]),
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
        ? `<section class="herdr-pinned-plan galaxia-overview-plan" id="galaxia-overview-plan" hidden aria-label="置顶计划"></section>${overviewHtml(current, avatar, stamp)}`
        : ui.tab === "board"
          ? native
            ? nativeBoardHtml(current, avatar, stamp, ui.boardQuery)
            : auto
              ? autonomousBoardHtml(current, avatar, markdown, ui.boardQuery, ui.expanded)
              : legacyBoardHtml(current, avatar, markdown, ui.boardQuery, ui.expanded)
          : ui.tab === "members"
            ? membersHtml(current, avatar, stamp, ui.memberQuery)
            : "";

    if (ui.tab === "overview") onOverviewPlanMount?.(feed.querySelector("#galaxia-overview-plan"));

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
