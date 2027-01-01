
import { getService, getPluginModule } from "astrism/scripts/plugins/services.js";
import {
  gateway, downloads, mirageService, gatewayModels, KIND_LABELS, STEP_STATUS_MAP,
  STARTER_PROMPTS, renderMemberAvatarHtml, normalizeAgentKey, buildLiveContextSnapshot,
  getGatewayModelOptions, getGatewayModelDisplay, formatReasoningShort,
  getGatewayReasoningOptions, getAgentSelectOptions, applyStellaStateSnapshot,
  sharedUiState, refreshStellaDocs, resolveStellaAvatar,
} from "./stella-shared.js";

import { api } from "astrism/scripts/api.js";

import { mountPopoverSelect } from "astrism/scripts/popover-select.js";
import { DEFAULT_CHIEF_AVATAR, escapeHtml, formatTime, store, subscribeStore } from "astrism/scripts/store.js";
import { copyWithButtonFeedback } from "astrism/scripts/ui-utils.js";
import { messageButton, messageIcon, paintStreamingMarkdown } from "astrism/scripts/views/herdr-messages.js";
import { mountModelThinkingPopover } from "astrism/scripts/views/herdr-models.js";
import { createFeedHistory, createFeedPainter } from "./stella-feed.js";
import { renderDrawerBodyHtml, wireDrawerInteractions } from "./stella-drawer.js";
export { normalizeAgentKey, buildLiveContextSnapshot } from "./stella-shared.js";
export { openProfileModal, openNewGalaxiaModal } from "./stella-dialogs.js";
const iris = () => getPluginModule("iris", "iris-feature-context");
const starmap = () => getPluginModule("galaxia", "galaxia-starmap");
const pendingFeature = (...args) => iris()?.pendingFeature(...args);
const clearFeature = (...args) => iris()?.clearFeature(...args);
const mountFeatureChip = (...args) => iris()?.mountFeatureChip(...args);
const getPendingDispersion = (...args) => getPluginModule("galaxia", "galaxia-dispersion")?.getPendingDispersion(...args);
export const renderGalaxiaWorkspace = (...args) => getPluginModule("swarm-rooms", "stella-room")?.renderGalaxiaWorkspace(...args);

// The workspace can be rebuilt while a turn is streaming.
let chiefTurn = null;
let chiefDraft = "";
const newChiefId = () => crypto.randomUUID?.() || Array.from(crypto.getRandomValues(new Uint32Array(4))).join("-");

export function renderChiefWorkspace(paneEl, { renderSafeMarkdown, agentSvg, agentDisplayName, isSessionRunning, openHerdrSession, openGalaxiaRoom, openPlugins, getProjectFolders, onStateChange } = {}) {
  starmap()?.ensureGalaxiaStarmapOverlay();
  if (!starmap()) sharedUiState.stellaStarmapOpen = false;
  const chiefName = store.stella.chief_name || "Stella";
  const chiefAvatar = resolveStellaAvatar(store.stella.chief_avatar);
  const starters=gateway() ? STARTER_PROMPTS.filter(p=>!p.service || getService(p.service)) : [];
  const curBrainModel = store.stella.brain_model || "";
  const galaxiaRooms = store.stella.swarm_rooms || [];
  const hasLiveGalaxia = galaxiaRooms.some((r) => ["planning", "running", "working"].includes(r.hive?.status));
  const awaitingDispersion = galaxiaRooms.some((r) => getPendingDispersion(r)?.status === "awaiting_confirm");
  const stellaStarIcon = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="M12 2.4L14.35 9.65L21.6 12L14.35 14.35L12 21.6L9.65 14.35L2.4 12L9.65 9.65L12 2.4Z" fill="currentColor" fill-opacity="0.22" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/><circle cx="12" cy="12" r="2" fill="currentColor"/></svg>`;

  if (paneEl.__stellaStarmapCtrl) {
    paneEl.__stellaStarmapCtrl.destroy?.();
    paneEl.__stellaStarmapCtrl = null;
  }

  if (!store.stella.docs?.docs_dir) {
    void refreshStellaDocs();
  }

  paneEl.innerHTML = `
    <div class="orch-shell">
      <div class="stella-starmap-host" id="stella-starmap-host" ${sharedUiState.stellaStarmapOpen ? "" : "hidden"}></div>
      <div class="stella-layout" id="stella-chat-layout" ${sharedUiState.stellaStarmapOpen ? "hidden" : ""}>
        <section class="stella-chat-col">
          <div class="stella-feed" id="chief-feed"></div>
          <div class="stella-composer-wrap">
            <div class="harness-composer-card">
              <textarea class="harness-textarea" id="chief-input" rows="2" placeholder="向 ${escapeHtml(chiefName)} 下达目标、读取 Lumen 状态或发起 Galaxia 色散..."></textarea>
              <div class="harness-composer-foot">
                <div class="composer-foot-left" style="gap:6px;">
                  <div class="model-picker-wrap" id="chief-brain-picker-host"></div>
                  <div class="stella-mode-switch" id="chief-mode-switch" role="radiogroup" aria-label="Stella 工作模式">
                    ${[
                      ["work", "Work", "工作模式：直接开放命令执行、文件读写、Agent 通信与记忆工具（闲聊也会自然回复）"],
                      ["chat", "Chat", "纯对话模式：不加载任何工具"],
                    ]
                      .map(([val, label, tip]) => {
                        const curMode = store.stella.brain_mode === "chat" ? "chat" : "work";
                        const active = curMode === val;
                        return `<button type="button" class="stella-mode-btn ${active ? "is-active" : ""}" data-stella-mode="${val}" role="radio" aria-checked="${active}" title="${tip}">${label}</button>`;
                      })
                      .join("")}
                  </div>
                </div>
                <div class="chief-send-actions">
                <button class="btn btn-sm" type="button" id="chief-stop-btn" title="停止回复 (Esc)" hidden>停止</button>
                <button class="send-circle-btn" id="chief-send-btn" title="发送 (Enter)">
                  <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2">
                    <line x1="22" y1="2" x2="11" y2="13" />
                    <polygon points="22 2 15 22 11 13 2 9 22 2" />
                  </svg>
                </button>
                </div>
              </div>
            </div>
          </div>
        </section>

        <aside class="stella-drawer ${sharedUiState.drawerCollapsed ? "is-collapsed" : ""}" id="chief-drawer">
          <div class="stella-drawer-tabs" id="chief-drawer-tabs" style="grid-template-columns:repeat(4,1fr);">
            <button class="tab-btn ${sharedUiState.chiefDrawerTab === "cloud" ? "is-active" : ""}" data-tab="cloud">云图</button>
            <button class="tab-btn ${sharedUiState.chiefDrawerTab === "docs" ? "is-active" : ""}" data-tab="docs">档案 MD</button>
            <button class="tab-btn ${sharedUiState.chiefDrawerTab === "missions" ? "is-active" : ""}" data-tab="missions">动态<span class="stella-tab-live-dot" id="chief-activity-dot" hidden></span></button>
            <button class="tab-btn ${sharedUiState.chiefDrawerTab === "schedules" ? "is-active" : ""}" data-tab="schedules">定时</button>
          </div>
          <div class="stella-drawer-body" id="chief-drawer-body"></div>
        </aside>
      </div>
    </div>
  `;

  const feedEl = paneEl.querySelector("#chief-feed");
  const inputEl = paneEl.querySelector("#chief-input");
  const sendBtn = paneEl.querySelector("#chief-send-btn");
  const stopBtn = paneEl.querySelector("#chief-stop-btn");
  const defaultHint = inputEl.placeholder;
  inputEl.value = chiefDraft;
  mountFeatureChip("stella",inputEl);
  inputEl.addEventListener("input", () => { chiefDraft = inputEl.value; });
  function syncChiefControls() {
    const busy = !!chiefTurn;
    const stopping = !!chiefTurn?.stopping;
    stopBtn.hidden = !busy;
    stopBtn.disabled = stopping;
    stopBtn.textContent = stopping ? "打断中…" : "停止";
    sendBtn.disabled = !gateway() || stopping;
    sendBtn.title = busy ? "插话并打断当前回复 (Enter)" : "发送 (Enter)";
    sendBtn.setAttribute("aria-label", sendBtn.title);
    if (gateway()) inputEl.placeholder = busy ? "输入补充内容，Enter 插话，Esc 停止回复" : defaultHint;
  }
  syncChiefControls();
  const drawerEl = paneEl.querySelector("#chief-drawer");
  const drawerTabsEl = paneEl.querySelector("#chief-drawer-tabs");
  const drawerBodyEl = paneEl.querySelector("#chief-drawer-body");
  const brainHostEl = paneEl.querySelector("#chief-brain-picker-host");
  const modeSwitchEl = paneEl.querySelector("#chief-mode-switch");
  const starmapHostEl = paneEl.querySelector("#stella-starmap-host");
  const chatLayoutEl = paneEl.querySelector("#stella-chat-layout");

  modeSwitchEl?.addEventListener("click", async (e) => {
    const btn = e.target.closest("[data-stella-mode]");
    if (!btn) return;
    const nextMode = btn.dataset.stellaMode === "chat" ? "chat" : "work";
    store.stella.brain_mode = nextMode;
    for (const b of modeSwitchEl.querySelectorAll("[data-stella-mode]")) {
      const active = b.dataset.stellaMode === nextMode;
      b.classList.toggle("is-active", active);
      b.setAttribute("aria-checked", String(active));
    }
    try {
      applyStellaStateSnapshot(await api.stellaSetBrain(null, null, null, null, nextMode));
      onStateChange?.();
    } catch (_) {}
  });

  const chatColumn = chatLayoutEl.querySelector(".stella-chat-col");
  const title = document.getElementById("herdr-active-title");
  function centerPortrait() {
    if (!title || !chatColumn.offsetWidth) return;
    const bar = title.closest(".harness-topbar").getBoundingClientRect();
    const col = chatColumn.getBoundingClientRect();
    const center = col.left + col.width / 2 - bar.left;
    title.style.setProperty("--chief-center", center + "px");
  }
  paneEl.__chiefResize?.disconnect();
  paneEl.__chiefResize = new ResizeObserver(centerPortrait);
  paneEl.__chiefResize.observe(chatColumn);
  centerPortrait();

  function syncTopbarStarmapBtn() {
    title?.querySelector(".chief-title-button")?.classList.toggle("is-starmap", sharedUiState.stellaStarmapOpen);
    const btn = document.querySelector("#chief-starmap-open");
    if (!btn) return;
    btn.setAttribute("aria-expanded", sharedUiState.stellaStarmapOpen ? "true" : "false");
    btn.hidden = !starmap();
  }

  function closeStellaStarmap() {
    sharedUiState.stellaStarmapOpen = false;
    if (paneEl.__stellaStarmapCtrl) {
      paneEl.__stellaStarmapCtrl.destroy?.();
      paneEl.__stellaStarmapCtrl = null;
    }
    if (starmapHostEl) {
      starmapHostEl.hidden = true;
      starmapHostEl.replaceChildren();
    }
    if (chatLayoutEl) chatLayoutEl.hidden = false;
    centerPortrait();
    syncTopbarStarmapBtn();
    inputEl?.focus?.();
  }

  function openStellaStarmap() {
    if (!starmapHostEl || !starmap()) return;
    sharedUiState.stellaStarmapOpen = true;
    if (chatLayoutEl) chatLayoutEl.hidden = true;
    starmapHostEl.hidden = false;
    syncTopbarStarmapBtn();
    if (paneEl.__stellaStarmapCtrl) {
      paneEl.__stellaStarmapCtrl.destroy?.();
      paneEl.__stellaStarmapCtrl = null;
    }
    paneEl.__stellaStarmapCtrl = starmap().mountGalaxiaStarmap(starmapHostEl, {
      level: "global",
      isSessionRunning,
      exitLabel: "退出星图",
      enableEscape: true,
      avatar: agentSvg,
      markdown: renderSafeMarkdown,
      onExit: closeStellaStarmap,
      onOpenSession: (sid) => {
        closeStellaStarmap();
        openHerdrSession?.(sid);
      },
      onOpenRoom: (rid) => {
        closeStellaStarmap();
        openGalaxiaRoom?.(rid);
      },
      onRoomUpdate: (next) => {
        if (!next?.id) return;
        const rooms = store.stella.swarm_rooms || [];
        const idx = rooms.findIndex((r) => r.id === next.id);
        if (idx >= 0) rooms[idx] = { ...rooms[idx], ...next };
        else rooms.push(next);
        onStateChange?.();
      },
    });
  }

  syncTopbarStarmapBtn();
  paneEl.__toggleChiefStarmap = () => {
    if (sharedUiState.stellaStarmapOpen) closeStellaStarmap();
    else openStellaStarmap();
  };
  if (sharedUiState.stellaStarmapOpen) {
    openStellaStarmap();
  }

  function syncTopbarDrawerBtn() {
    const btn = document.querySelector("#chief-drawer-open");
    if (!btn) return;
    btn.setAttribute("aria-expanded", sharedUiState.drawerCollapsed ? "false" : "true");
  }
  syncTopbarDrawerBtn();
  paneEl.__toggleChiefDrawer = () => {
    sharedUiState.drawerCollapsed = !sharedUiState.drawerCollapsed;
    drawerEl.classList.toggle("is-collapsed", sharedUiState.drawerCollapsed);
    syncTopbarDrawerBtn();
  };

  function mountChiefModelPicker() {
    if (!brainHostEl) return;
    const options = getGatewayModelOptions();
    const selected = options.some(o => o.value === store.stella.brain_model) ? store.stella.brain_model : "";
    mountModelThinkingPopover(brainHostEl, {
      options,
      currentModel: selected,
      currentThinking: String(store.stella.brain_reasoning_effort || "").trim() || null,
      emptyLabel: "选择模型",
      thinkingForModel: (modelId) =>
        getGatewayReasoningOptions(modelId)
          .map((o) => o.value)
          .filter(Boolean),
      onChange: async (nextModel, nextEffort) => {
        applyStellaStateSnapshot(await api.stellaSetBrain(nextModel || "", nextEffort || ""));
        onStateChange?.();
      },
    });
  }
  if (gateway()) {
    mountChiefModelPicker();
  } else {
    inputEl.disabled = sendBtn.disabled = true;
    inputEl.placeholder = "请先在设置中配置模型网关";
  }

  if (gateway() && !gatewayModels().length) {
    gateway().loadModels()
      .then((list) => {
        if (Array.isArray(list) && list.length) {
          if (document.contains(brainHostEl)) {
            const isMenuOpen = Boolean(
              brainHostEl.querySelector(".model-popover:not(.is-hidden)")
            );
            if (!isMenuOpen) mountChiefModelPicker();
          }
        }
      })
      .catch(() => {});
  }

  function syncActivityLiveDot() {
    const dot = drawerTabsEl.querySelector("#chief-activity-dot");
    if (!dot) return;
    const hasLiveTool = Boolean(store.stella.thinking && (store.stella.streamingTools || []).length);
    const hasLiveMission = (store.stella.missions || []).some(
      (m) => m.status === "active" || (m.steps || []).some((s) => s.status === "pending" || s.status === "dispatched")
    );
    const hasLiveSched = (store.stella.schedules || []).some((s) => s.last_status === "运行中");
    const hasLiveRoom = (store.stella.swarm_rooms || []).some(
      (r) => ["planning", "running", "working"].includes(r.hive?.status) || (r.members || []).some((m) => m.status === "working")
    );
    dot.hidden = !(hasLiveTool || hasLiveMission || hasLiveSched || hasLiveRoom);
  }

  function paintDrawerBody() {
    for (const b of drawerTabsEl.querySelectorAll("[data-tab]")) {
      b.classList.toggle("is-active", b.dataset.tab === sharedUiState.chiefDrawerTab);
    }
    syncActivityLiveDot();
    drawerBodyEl.innerHTML = renderDrawerBodyHtml(sharedUiState.chiefDrawerTab, sharedUiState, {
      agentDisplayName,
    });
    wireDrawerInteractions(drawerBodyEl, sharedUiState, paintDrawerBody, {
      openHerdrSession,
      openGalaxiaRoom,
      agentSvg,
      agentDisplayName,
    });
  }
  paneEl.__orchPaintDrawer = () => {
    if (!drawerBodyEl.isConnected) return;
    syncActivityLiveDot();
    if (sharedUiState.chiefDrawerTab !== "missions" && sharedUiState.chiefDrawerTab !== "schedules") return;
    const editing = drawerBodyEl.contains(document.activeElement) &&
      document.activeElement.matches("input, textarea");
    if (!editing) paintDrawerBody();
  };

  function buildToolTracesHtml(traces, { live = false } = {}) {
    if (!Array.isArray(traces) || !traces.length) return "";
    const rowsHtml = traces
      .map((t) => {
        const status = t.status || "done";
        const dotCls =
          status === "running" ? "is-running" : status === "error" ? "is-err" : "is-done";
        const label = t.label || t.name || "只读工具";
        const summary = t.summary || "";
        const detail = t.detail || "";
        return `
          <div class="stella-tool-row ${dotCls}">
            <span class="stella-tool-dot ${dotCls}"></span>
            <span class="stella-tool-label">${escapeHtml(label)}</span>
            ${summary ? `<span class="stella-tool-summary">${escapeHtml(summary)}</span>` : ""}
            ${detail ? `<span class="stella-tool-detail">${escapeHtml(detail)}</span>` : ""}
          </div>
        `;
      })
      .join("");

    if (live) {
      return `
        <div class="stella-tool-live">
          <div class="stella-tool-live-head">
            <span class="stella-tool-ro-badge">工作工具</span>
            <span>正在执行（${traces.length} 项）</span>
          </div>
          <div class="stella-tool-list">${rowsHtml}</div>
        </div>
      `;
    }

    const errCount = traces.filter((t) => t.status === "error").length;
    const summaryText = errCount
      ? `已执行 ${traces.length} 项工具（${errCount} 项受限或失败）`
      : `已执行 ${traces.length} 项工具`;
    return `
      <details class="stella-tool-trace">
        <summary class="stella-tool-trace-sum">
          <span class="stella-tool-ro-badge">工作工具</span>
          <span>${escapeHtml(summaryText)}</span>
        </summary>
        <div class="stella-tool-list">${rowsHtml}</div>
      </details>
    `;
  }

  function formatModeBadge(mode) {
    if (mode === "work") return `<span class="stella-mode-badge is-work">Work</span>`;
    if (mode === "chat") return `<span class="stella-mode-badge is-chat">Chat</span>`;
    return "";
  }

  function buildThinkingTraceHtml(text, { live = false } = {}) {
    const clean = String(text || "").trim();
    if (!clean) return "";
    const preview = clean.split("\n")[0].replace(/[*#`]/g, "").slice(0, 64);
    const bodyHtml = renderSafeMarkdown ? renderSafeMarkdown(clean) : escapeHtml(clean);
    return `
      <details class="stella-thinking-trace" data-stella-thinking-node>
        <summary class="stella-thinking-sum">
          <span class="stella-thinking-label">${live ? "思考中" : "思考过程"}</span>
          <span class="stella-thinking-preview">${escapeHtml(preview)}</span>
        </summary>
        <div class="stella-thinking-body md-body">${bodyHtml}</div>
      </details>
    `;
  }

  function messageHtml(msg, idx) {
    if (msg.role === "user") {
      return `
        <div class="stella-msg-row is-user" data-msg-idx="${idx}">
          <div class="stella-msg-col is-user">
            <div class="stella-msg-meta is-user">
              <span class="stella-msg-name">你</span>
              ${msg.timestamp_ms ? `<span class="stella-bot-time">${escapeHtml(formatTime(msg.timestamp_ms))}</span>` : ""}
            </div>
            <div class="stella-msg-user">${escapeHtml(msg.content)}</div>
            <div class="msg-actions">${messageButton("msg-copy", "复制原文", "copy")}</div>
          </div>
        </div>`;
    }
    const plan = msg.plan;
    const planHtml = plan ? buildPlanCardHtml(msg, plan) : "";
    const thinkingHtml = buildThinkingTraceHtml(msg.thinking_text, { live: false });
    const tracesHtml = buildToolTracesHtml(msg.tool_traces, { live: false });
    const modelLabel = getGatewayModelDisplay(msg.model || store.stella.brain_model || curBrainModel);
    const effortLabel = msg.reasoning_effort || store.stella.brain_reasoning_effort || "";
    return `
      <div class="stella-msg-row is-bot" data-msg-idx="${idx}">
        <img class="stella-chat-avatar" src="${escapeHtml(chiefAvatar)}" alt="" draggable="false" />
        <div class="stella-msg-col is-bot">
          <div class="stella-msg-meta">
            <span class="stella-msg-name">${escapeHtml(chiefName)}</span>
            ${formatModeBadge(msg.mode)}
            <span class="stella-msg-model">${escapeHtml(modelLabel)}</span>
            ${effortLabel ? `<span class="tag">${escapeHtml(formatReasoningShort(effortLabel))}</span>` : ""}
            <span class="stella-bot-time">${escapeHtml(formatTime(msg.timestamp_ms))}</span>
          </div>
          <div class="stella-msg-bot">
            ${thinkingHtml}
            ${tracesHtml}
            <div class="md-body">${renderSafeMarkdown ? renderSafeMarkdown(msg.content || "") : escapeHtml(msg.content || "")}</div>
            ${planHtml}
          </div>
          <div class="msg-actions">${messageButton("msg-copy", "复制原文", "copy")}</div>
        </div>
      </div>
    `;
  }

  function mountPlanPickers(row) {
    for (const host of row.querySelectorAll("[data-step-agent-host]")) {
      const msgId = host.dataset.msgId;
      const stepIdx = Number(host.dataset.stepIdx);
      const isDraft = host.dataset.draft === "1";
      const msg = store.stella.messages.find((m) => m.id === msgId);
      const step = msg?.plan?.steps?.[stepIdx];
      if (!step) continue;
      mountPopoverSelect(host, {
        value: normalizeAgentKey(step.target),
        compact: true,
        disabled: !isDraft,
        options: getAgentSelectOptions(agentSvg, agentDisplayName),
        onChange: (val) => {
          const current = store.stella.messages.find((m) => m.id === msgId)?.plan?.steps?.[stepIdx];
          if (current) current.target = val;
        },
      });
    }
  }

  const syncHistory = createFeedHistory(feedEl);
  let live = null;
  const {update: paintFeed, schedule: scheduleStream} = createFeedPainter(feedEl, (history) => {
    const {messages: msgs, thinking, brainTurnId, streamingText, streamingThinking, streamingMode, streamingTools} = store.stella;
    if (live && (!thinking || live.id !== brainTurnId)) {
      live.row.remove();
      live = null;
    }
    if (history) {
      feedEl.classList.toggle("has-history", Boolean(msgs.length || thinking));
      const keys = msgs.map(msg => JSON.stringify([
        msg, store.stella.brain_model, store.stella.brain_reasoning_effort, sharedUiState.dispatchingMsgId === msg.id,
      ]));
      const changed = syncHistory(keys, i => messageHtml(msgs[i], i), live?.row);
      for (const row of changed) mountPlanPickers(row);
      if (!msgs.length && !thinking) {
        feedEl.innerHTML = `
          <div class="stella-welcome">
            ${gatewayModels().length || store.stella.brain_model ? "" : "<p>设置 → 模型网关</p>"}
            <div class="stella-starter-grid">
              ${starters.map(
                (item, idx) => `
                <button class="stella-starter-card" type="button" data-starter-idx="${idx}" title="${escapeHtml(item.prompt)}">
                  <strong>${escapeHtml(item.title)}</strong>
                  <span>${escapeHtml(item.prompt)}</span>
                </button>
              `
              ).join("")}
            </div>
          </div>
        `;
        return;
      }
      feedEl.querySelector(".stella-welcome")?.remove();
    }
    if (!thinking) return;
    if (!live) {
      const effortTag = store.stella.brain_reasoning_effort
        ? `<span class="tag">${escapeHtml(formatReasoningShort(store.stella.brain_reasoning_effort))}</span>`
        : "";
      feedEl.insertAdjacentHTML("beforeend", `
        <div class="stella-msg-row is-bot">
          <img class="stella-chat-avatar" src="${escapeHtml(chiefAvatar)}" alt="" draggable="false" />
          <div class="stella-msg-col is-bot">
            <div class="stella-msg-meta">
              <span class="stella-msg-name">${escapeHtml(chiefName)}</span>
              <span data-live-mode-host>${formatModeBadge(streamingMode)}</span>
              <span class="stella-msg-model">${escapeHtml(getGatewayModelDisplay(store.stella.brain_model || curBrainModel))}</span>
              ${effortTag}
              <span class="stella-bot-time">${store.stella.streamingTools?.length ? "执行工具中..." : "思考中..."}</span>
            </div>
            <div class="stella-msg-bot is-streaming">
              <div data-live-thinking-host></div>
              <div data-live-tools-host></div>
              <div class="md-body"></div>
            </div>
          </div>
        </div>`.trim());
      const row = feedEl.lastElementChild;
      live = {
        id: brainTurnId,
        row,
        body: row.querySelector(".md-body"),
        modeHost: row.querySelector("[data-live-mode-host]"),
        thinkingHost: row.querySelector("[data-live-thinking-host]"),
        toolsHost: row.querySelector("[data-live-tools-host]"),
      };
    }
    if (live.mode !== streamingMode) {
      live.mode = streamingMode;
      live.modeHost.innerHTML = formatModeBadge(streamingMode);
    }
    if (live.thinking !== streamingThinking) {
      live.thinking = streamingThinking;
      const cleanThink = String(streamingThinking || "").trim();
      if (!cleanThink) {
        live.thinkingHost.innerHTML = "";
      } else {
        let details = live.thinkingHost.querySelector("[data-stella-thinking-node]");
        if (!details) {
          live.thinkingHost.innerHTML = buildThinkingTraceHtml(cleanThink, { live: true });
        } else {
          // Update in-place so clicking <summary> during streaming never drops the click.
          const preview = details.querySelector(".stella-thinking-preview");
          if (preview) preview.textContent = cleanThink.split("\n")[0].replace(/[*#`]/g, "").slice(0, 64);
          const body = details.querySelector(".stella-thinking-body");
          if (body) body.innerHTML = renderSafeMarkdown ? renderSafeMarkdown(cleanThink) : escapeHtml(cleanThink);
        }
      }
    }
    const toolsChanged = live.tools !== streamingTools;
    if (toolsChanged) {
      live.tools = streamingTools;
      live.row.querySelector(".stella-bot-time").textContent = streamingTools.length ? "执行工具中..." : "思考中...";
      live.toolsHost.innerHTML = streamingTools.length ? buildToolTracesHtml(streamingTools, {live: true}).trim() : "";
    }
    if (live.text !== streamingText || (!streamingText && toolsChanged)) {
      live.text = streamingText;
      paintStreamingMarkdown(live.body, streamingText, renderSafeMarkdown || escapeHtml);
      if (!streamingText) {
        live.body.innerHTML = streamingTools.length
          ? '<p style="color:var(--ink-muted);">正在汇总工具执行结果...</p>'
          : '<p style="color:var(--ink-muted);">正在思考...</p>';
      }
    }
  });
  paneEl.__orchPaintFeed = paintFeed;
  paneEl.__orchStreamChief = scheduleStream;

  function buildPlanCardHtml(msg, plan) {
    const isDraft = plan.status === "draft";
    const isCancelled = plan.status === "cancelled";
    const isDispatched = plan.status === "dispatched";
    const statusText = isCancelled ? "已取消" : isDispatched ? "已派发执行" : "待确认方案";
    const statusCls = isCancelled ? "" : isDispatched ? "is-done" : "is-live";
    const stepsHtml = (plan.steps || [])
      .map((st, idx) => {
        const badge = STEP_STATUS_MAP[st.status] || STEP_STATUS_MAP.pending;
        const targetControl =
          st.kind === "agent"
            ? `<div data-step-agent-host data-msg-id="${escapeHtml(msg.id)}" data-step-idx="${idx}" data-draft="${isDraft ? "1" : "0"}"></div>`
            : `<input class="stella-step-input" data-step-field="target" data-step-idx="${idx}" placeholder="${st.kind === "swarm" ? "群聊总目标" : ""}" value="${escapeHtml(st.target || "")}" ${isDraft ? "" : "disabled"} />`;
        const jumpBtn =
          st.kind === "agent" && st.ref_id
            ? `<button class="btn btn-sm" type="button" data-orch-jump-session="${escapeHtml(st.ref_id)}">前往会话</button>`
            : st.kind === "swarm" && st.ref_id
            ? `<button class="btn btn-sm btn-primary" type="button" data-orch-jump-galaxia="${escapeHtml(st.ref_id)}">进入群聊</button>`
            : st.kind === "aria2" && st.status === "done"
            ? `<button class="btn btn-sm" type="button" data-orch-jump-aria2>查看下载</button>`
            : "";
        const galaxiaMembersHtml =
          st.kind === "swarm" && Array.isArray(st.swarm_members) && st.swarm_members.length
            ? `<div class="stella-plan-galaxia-members">${st.swarm_members
                .map(
                  (m, mi) => `
                <div class="stella-plan-member-pill">
                  ${renderMemberAvatarHtml(m, agentSvg, "is-xs")}
                  <div class="stella-plan-member-info">
                    ${
                      isDraft
                        ? `<div class="stella-plan-member-edit">
                            <input class="input input-sm" type="text" data-galaxia-plan-name="${idx}:${mi}" value="${escapeHtml(m.display_name || m.agent_type)}" placeholder="成员名称" />
                            <span class="tag">${escapeHtml(m.agent_type)}</span>
                            <input class="input input-sm" type="text" data-galaxia-plan-role="${idx}:${mi}" value="${escapeHtml(m.role || "")}" placeholder="职责分工" />
                          </div>`
                        : `<strong>${escapeHtml(m.display_name || m.agent_type)}</strong> <span class="tag">${escapeHtml(m.agent_type)}</span>${m.role ? `<span class="account-note">· ${escapeHtml(m.role)}</span>` : ""}`
                    }
                  </div>
                </div>
              `
                )
                .join("")}</div>`
            : "";

        return `
          <div class="stella-plan-step ${!st.enabled ? "is-disabled" : ""}">
            <div class="stella-step-top">
              <label class="stella-step-check">
                <input type="checkbox" data-step-field="enabled" data-step-idx="${idx}" ${st.enabled ? "checked" : ""} ${isDraft ? "" : "disabled"} />
                <span class="stella-step-title">${escapeHtml(st.title || `步骤 ${idx + 1}`)}</span>
              </label>
              <div class="stella-step-badges">
                <span class="tag">${escapeHtml(KIND_LABELS[st.kind] || st.kind)}</span>
                ${targetControl}
                <span class="stella-pill-state ${badge.cls}">${escapeHtml(badge.text)}</span>
                ${jumpBtn}
              </div>
            </div>
            ${
              (st.kind === "agent" || st.kind === "swarm") && (isDraft || st.cwd)
                ? isDraft
                  ? `<input class="stella-step-cwd" data-step-field="cwd" data-step-idx="${idx}" placeholder="${st.kind === "swarm" ? "共用项目目录（可选，留空用默认目录）" : "工作目录（可选，留空用默认目录）"}" value="${escapeHtml(st.cwd || "")}" />`
                  : `<div class="stella-step-cwd-readonly">目录: ${escapeHtml(st.cwd || "")}</div>`
                : ""
            }
            ${galaxiaMembersHtml}
            ${
              isDraft
                ? `<textarea class="stella-step-payload" data-step-field="payload" data-step-idx="${idx}" rows="2" placeholder="${st.kind === "swarm" ? "可选：建群后由 Stella 发出的开场分工消息（可 @成员名）" : ""}">${escapeHtml(st.payload || "")}</textarea>`
                : st.payload
                ? `<div class="stella-step-readonly">${escapeHtml(st.payload)}</div>`
                : ""
            }
            ${st.error ? `<div class="stella-step-err">${escapeHtml(st.error)}</div>` : ""}
          </div>
        `;
      })
      .join("");

    return `
      <div class="stella-plan-card ${isCancelled ? "is-cancelled" : ""}" data-plan-msg-id="${escapeHtml(msg.id)}">
        <div class="stella-plan-head">
          <div class="stella-plan-title"><span class="gold-diamond"></span><span>${escapeHtml(plan.summary || "执行调度方案")}</span></div>
          <span class="stella-pill-state ${statusCls}">${statusText}</span>
        </div>
        <div class="stella-plan-steps">${stepsHtml}</div>
        ${
          isDraft
            ? `
            <div class="stella-plan-foot">
              <div style="display:flex;gap:8px;margin-left:auto;">
                <button class="btn btn-sm" type="button" data-cancel-plan="${escapeHtml(msg.id)}" ${sharedUiState.dispatchingMsgId === msg.id ? "disabled" : ""}>取消</button>
                <button class="btn btn-sm btn-primary" type="button" data-dispatch-plan="${escapeHtml(msg.id)}" ${sharedUiState.dispatchingMsgId === msg.id ? "disabled" : ""}>${
                sharedUiState.dispatchingMsgId === msg.id ? "派发中..." : "确认派发执行"
              }</button>
              </div>
            </div>
          `
            : ""
        }
      </div>
    `;
  }

  paintFeed();
  paintDrawerBody();

  let pickerCatalog = gateway()?.models;
  let pickerMode = gateway()?.settings?.magpieEnabled;
  subscribeStore((topic) => {
    if (topic === "plugin:modelGateway" && brainHostEl?.isConnected &&
      (pickerCatalog !== gateway()?.models || pickerMode !== gateway()?.settings?.magpieEnabled)) {
      pickerCatalog = gateway()?.models;
      pickerMode = gateway()?.settings?.magpieEnabled;
      mountChiefModelPicker();
    }
    if (topic === "stella" && drawerBodyEl.isConnected) {
      paneEl.__orchPaintDrawer?.();
    }
    if (topic === "stella-docs" && sharedUiState.chiefDrawerTab === "docs" && drawerBodyEl.isConnected) {
      paintDrawerBody();
    }
    if (
      (topic === "plugin:mirage" || topic === "plugins") &&
      sharedUiState.chiefDrawerTab === "cloud" &&
      drawerBodyEl.isConnected
    ) {
      paintDrawerBody();
    }
  });

  async function interruptChief(next = "") {
    const turn = chiefTurn;
    if (!turn || turn.stopping) return;
    turn.stopping = true;
    turn.next = next;
    if (next) inputEl.value = chiefDraft = "";
    syncChiefControls();
    try {
      // An immediate Esc can arrive before the async command registers.
      for (const delay of [0, 40, 120]) {
        if (delay) await new Promise(resolve => setTimeout(resolve, delay));
        if (chiefTurn !== turn || await api.stellaInterruptBrain(turn.id)) return;
      }
      if (chiefTurn === turn) throw Error("未能打断，请重试");
    } catch (err) {
      if (chiefTurn !== turn) return;
      turn.stopping = false;
      turn.next = "";
      if (next) chiefDraft = [next, chiefDraft].filter(Boolean).join("\n");
      store.stella.messages.push({ id: newChiefId(), role: "nexus",
        content: String(err?.message || err), timestamp_ms: Date.now() });
      onStateChange?.();
    }
  }

  function askChief(text) {
    if (!gateway()) return openPlugins?.();
    if (!gateway().models.length && !String(store.stella.brain_model || "").trim()) return gateway().open();
    const clean = String(text || "").trim();
    if (!clean) return;
    if (chiefTurn) return interruptChief(clean);
    if (!String(store.stella.brain_model || "").trim() || !getGatewayModelOptions().some(o => o.value === store.stella.brain_model)) {
      inputEl.value = clean;
      brainHostEl?.querySelector("[data-mtp-trigger]")?.click();
      return;
    }
    inputEl.value = chiefDraft = "";
    return runChief(clean);
  }

  async function runChief(clean) {
    const feature=pendingFeature("stella");
    const turn = { id: newChiefId(), stopping: false, next: "" };
    chiefTurn = turn;
    store.stella.brainTurnId = turn.id;
    store.stella.thinking = true;
    store.stella.streamingText = "";
    store.stella.streamingThinking = "";
    store.stella.streamingMode = store.stella.brain_mode === "chat" ? "chat" : "work";
    store.stella.streamingTools = [];
    store.stella.messages.push({ id: turn.id, role: "user", content: clean, plan: null, timestamp_ms: Date.now() });
    if (inputEl.isConnected) {
      syncChiefControls();
      paintFeed();
    } else onStateChange?.();
    try {
      const res = await api.stellaAskBrain(clean, feature?null:buildLiveContextSnapshot(), {
        cwd:feature?.cwd,irisFeature:feature?.reference,
        turnId: turn.id,
        mode: store.stella.brain_mode === "chat" ? "chat" : "work",
        // Local-only metadata for an explicit project lookup; not prompt context.
        knownProjects: feature?[]:(getProjectFolders?.() || []).filter(f => f.path).map(f => ({path:f.path,name:f.name || ""})),
      });
      if(feature)clearFeature("stella",feature);
      applyStellaStateSnapshot(res?.state || await api.stellaLoadState());
    } catch (err) {
      if(feature&&!chiefDraft)chiefDraft=clean;
      store.stella.messages.push({
        id: "err-" + turn.id, role: "nexus",
        content: "调用失败 " + String(err?.message || err), timestamp_ms: Date.now(),
      });
    } finally {
      chiefTurn = null;
      store.stella.brainTurnId = null;
      store.stella.thinking = false;
      store.stella.streamingText = "";
      store.stella.streamingThinking = "";
      store.stella.streamingMode = "";
      store.stella.streamingTools = [];
      if (turn.next) {
        void runChief(turn.next);
      } else {
        // A normal completion should not remount the composer or the history.
        if (inputEl.isConnected && chiefName === (store.stella.chief_name || "Stella") &&
            chiefAvatar === resolveStellaAvatar(store.stella.chief_avatar) &&
            curBrainModel === store.stella.brain_model) {
          syncChiefControls();
          paintFeed();
          const editing = drawerBodyEl.contains(document.activeElement) ||
            [...drawerBodyEl.querySelectorAll("textarea, input")].some(el => el.value !== el.defaultValue);
          if (!editing) paintDrawerBody();
          onStateChange?.({feedUpdated: true});
        } else {
          const focused = paneEl.querySelector("#chief-input") === document.activeElement;
          onStateChange?.();
          if (focused) paneEl.querySelector("#chief-input")?.focus();
        }
      }
    }
  }

  drawerTabsEl.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-tab]");
    if (!btn) return;
    sharedUiState.chiefDrawerTab = btn.dataset.tab;
    if (btn.dataset.tab === "docs") void refreshStellaDocs();
    paintDrawerBody();
    if (sharedUiState.chiefDrawerTab === "cloud" && mirageService()?.isTakingOverStella?.()) {
      void mirageService()?.refresh?.().catch(() => {});
    }
  });

  stopBtn.addEventListener("click", () => interruptChief());
  sendBtn.addEventListener("click", () => askChief(inputEl.value));
  inputEl.addEventListener("keydown", (e) => {
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === "Escape" && chiefTurn) {
      e.preventDefault();
      e.stopPropagation();
      void interruptChief();
      return;
    }
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      askChief(inputEl.value);
    }
  });

  feedEl.addEventListener("click", async (e) => {
    const codeBtn = e.target.closest("[data-copy-code]");
    if (codeBtn) {
      e.__astrismCodeCopied = true;
      const code = codeBtn.closest(".md-code-block")?.querySelector("pre code")?.textContent ?? "";
      await copyWithButtonFeedback(codeBtn, code, messageIcon);
      return;
    }
    const copyBtn = e.target.closest("[data-msg-copy]");
    if (copyBtn) {
      const row = copyBtn.closest(".stella-msg-row[data-msg-idx]");
      const idx = row ? Number(row.dataset.msgIdx) : -1;
      const msg = idx >= 0 ? (store.stella.messages || [])[idx] : null;
      const text = msg?.content ?? row?.querySelector(".md-body, .stella-msg-user")?.textContent ?? "";
      await copyWithButtonFeedback(copyBtn, text, messageIcon);
      return;
    }
    const starter = e.target.closest("[data-starter-idx]");
    if (starter) {
      const item = starters[Number(starter.dataset.starterIdx)];
      if (item) askChief(item.prompt);
      return;
    }
    const dispatchBtn = e.target.closest("[data-dispatch-plan]");
    if (dispatchBtn) {
      const msgId = dispatchBtn.dataset.dispatchPlan;
      const msg = store.stella.messages.find((m) => m.id === msgId);
      const cardEl = dispatchBtn.closest("[data-plan-msg-id]");
      if (!msg?.plan || !cardEl) return;
      const editedPlan = structuredClone(msg.plan);
      editedPlan.steps = (editedPlan.steps || []).map((st, idx) => {
        const chk = cardEl.querySelector(`[data-step-field="enabled"][data-step-idx="${idx}"]`);
        const tgt = cardEl.querySelector(`[data-step-field="target"][data-step-idx="${idx}"]`);
        const pay = cardEl.querySelector(`[data-step-field="payload"][data-step-idx="${idx}"]`);
        const cwd = cardEl.querySelector(`[data-step-field="cwd"][data-step-idx="${idx}"]`);
        const cwdVal = cwd ? cwd.value.trim() : (st.cwd || "");
        const galaxiaMembers = Array.isArray(st.swarm_members)
          ? st.swarm_members.map((m, mi) => {
              const nameEl = cardEl.querySelector(`[data-galaxia-plan-name="${idx}:${mi}"]`);
              const roleEl = cardEl.querySelector(`[data-galaxia-plan-role="${idx}:${mi}"]`);
              return {
                ...m,
                display_name: nameEl ? (nameEl.value.trim() || null) : (m.display_name || null),
                role: roleEl ? (roleEl.value.trim() || null) : (m.role || null),
              };
            })
          : [];
        return {
          ...st,
          enabled: chk ? chk.checked : st.enabled,
          target: tgt ? tgt.value.trim() : st.target,
          payload: pay ? pay.value.trim() : st.payload,
          cwd: cwdVal || null,
          swarm_members: galaxiaMembers,
        };
      });
      if (!downloads() && editedPlan.steps.some(s=>s.enabled && s.kind==="aria2")) {
        dispatchBtn.textContent="请启用下载插件或取消勾选下载步骤";
        return;
      }
      sharedUiState.dispatchingMsgId = msgId;
      paintFeed();
      try {
        const nextState = await api.stellaDispatchPlan(msgId, editedPlan);
        applyStellaStateSnapshot(nextState);
        if (editedPlan.steps.some((s) => s.enabled && s.kind === "aria2")) downloads()?.refresh();
      } finally {
        sharedUiState.dispatchingMsgId = null;
        onStateChange?.();
      }
      return;
    }
    const cancelBtn = e.target.closest("[data-cancel-plan]");
    if (cancelBtn) {
      applyStellaStateSnapshot(await api.stellaCancelPlan(cancelBtn.dataset.cancelPlan));
      onStateChange?.();
      return;
    }
    const jumpSess = e.target.closest("[data-orch-jump-session]");
    if (jumpSess) {
      openHerdrSession?.(jumpSess.dataset.orchJumpSession);
      return;
    }
    const jumpGalaxia = e.target.closest("[data-orch-jump-galaxia]");
    if (jumpGalaxia) {
      openGalaxiaRoom?.(jumpGalaxia.dataset.orchJumpGalaxia);
      return;
    }
    if (e.target.closest("[data-orch-jump-aria2]")) {
      if (downloads()) downloads().open(); else openPlugins?.();
    }
  });
}
