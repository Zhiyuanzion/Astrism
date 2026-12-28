import {pendingFeature,clearFeature,mountFeatureChip} from "./iris-feature-context.js";
import {
  gateway, enabledKnownAgents, memberKeyOf, renderMemberAvatarHtml, openAvatarPickerModal,
  openMemberEditModal, buildLiveContextSnapshot, getGatewayModelDisplay,
  formatReasoningLabel, formatReasoningShort, getSwarmMemberReasoningOptions,
  getSwarmMemberModelOptions, applyNexusStateSnapshot, sharedUiState,
} from "./stella-shared.js";
import { isSendKey } from "../chat-display.js";
import { swarmCalls, swarmResult } from "./galaxia.js";
import { postKindBadgeHtml, postRefsChipsHtml, postSeqLabel } from "./galaxia-shared.js";
import { mountGalaxiaStarmap } from "./galaxia-starmap.js";
import { api } from "../api.js";
import { mountPopoverSelect } from "../popover-select.js";
import { DEFAULT_CHIEF_AVATAR, escapeHtml, formatTime, store } from "../store.js";
import { copyWithButtonFeedback, showConfirmDialog } from "../ui-utils.js";
import { messageButton, messageIcon, paintStreamingMarkdown } from "./herdr-messages.js";
import { createFeedHistory, createFeedPainter } from "./stella-feed.js";
import { buildSwarmOverviewData } from "../galaxia-overview.js";

const SWARM_MARKER_PREFIX_RE = /^\s*<!--\s*astrism:swarm-room\b[^>]*-->\s*/i;

function sanitizeSwarmDisplayText(text) {
  return String(text ?? "").replace(SWARM_MARKER_PREFIX_RE, "");
}

function isMemberWorkingLive(roomId, member) {
  if (!member) return false;
  if (member.status === "working") return true;
  const streamMap = store.nexus.swarmStreaming?.[roomId];
  if (!streamMap) return false;
  const mid = memberKeyOf(member);
  return Boolean(streamMap[mid] || streamMap[member.agent_type]);
}

function buildSwarmOverviewHtml(room, chiefName, { agentSvg = null } = {}) {
  const ov = buildSwarmOverviewData(room, chiefName);

  const threadsHtml = ov.threads.length
    ? ov.threads
        .map((t) => {
          const tid = t.id || t.agent_type;
          const badgeCls =
            t.state === "working"
              ? "is-live"
              : t.state === "error"
              ? "is-err"
              : t.state === "active"
              ? "is-done"
              : "";
          const badgeText =
            t.state === "working"
              ? "执行中"
              : t.state === "error"
              ? "异常"
              : t.state === "active"
              ? `已发言 ${t.count}`
              : "待命";
          return `
            <div class="swarm-thread-card ${sharedUiState.swarmTopoSelectedAgent === tid ? "is-selected" : ""}" data-swarm-thread-agent="${escapeHtml(tid)}">
              <div class="swarm-thread-head">
                <span class="swarm-member-id">
                  ${renderMemberAvatarHtml(t, agentSvg, "is-xs")}
                  <strong>${escapeHtml(t.display_name)}</strong>
                </span>
                <span class="nexus-pill-state ${badgeCls}">${escapeHtml(badgeText)}</span>
              </div>
              <div class="swarm-thread-meta">
                <span class="tag">${escapeHtml(t.agent_type)}</span>
                <span class="tag">${escapeHtml(t.model)}</span>
                ${t.reasoning_effort ? `<span class="tag">${escapeHtml(formatReasoningShort(t.reasoning_effort))}</span>` : ""}
              </div>
              <div class="swarm-thread-summary">${escapeHtml(t.summary)}</div>
              <div class="swarm-thread-foot">
                <span class="account-note">${escapeHtml(t.role || "群聊成员")}</span>
                <button class="swarm-pill-act" type="button" data-swarm-ping="${escapeHtml(tid)}">触发发言</button>
              </div>
            </div>
          `;
        })
        .join("")
    : `<div class="empty-state" style="padding:10px;">暂无群聊成员</div>`;

  const timelineHtml = ov.timeline.length
    ? ov.timeline
        .slice(0, 6)
        .map(
          (item) => `
          <div class="swarm-timeline-row is-${escapeHtml(item.kind)}">
            <span class="swarm-timeline-time">${escapeHtml(item.time)}</span>
            <span class="swarm-timeline-dot"></span>
            <div class="swarm-timeline-body">
              <strong>${escapeHtml(item.sender)}</strong>
              <span>${escapeHtml(item.title)}</span>
              ${item.screenshotPath ? `<div class="account-note" style="font-family:var(--font-mono);">${escapeHtml(item.screenshotPath)}</div>` : ""}
            </div>
          </div>
        `
        )
        .join("")
    : `<div class="account-note" style="padding:6px 0;">暂无协作时间线动态</div>`;

  const goalBlock = `
    <div class="swarm-goal-card">
      <div class="swarm-goal-head">
        <span class="swarm-goal-kicker">群聊目标</span>
        <span class="tag">${escapeHtml(ov.dirLabel)}</span>
      </div>
      <div class="swarm-goal-title">${escapeHtml(ov.goalTitle)}</div>
      <div class="swarm-goal-line">${escapeHtml(ov.goalLine)}</div>
      <div class="swarm-goal-edit-row">
        <input class="input input-sm" type="text" data-swarm-goal-input value="${escapeHtml(room.goal || "")}" placeholder="设定群聊总目标..." />
        <button class="btn btn-sm" type="button" data-swarm-goal-save>保存</button>
      </div>
      <div class="swarm-ov-stats">
        <span class="tag">成员 ${ov.totalMembers}</span>
        <span class="tag">已连接 ${ov.connectedCount}</span>
        <span class="tag">消息 ${ov.totalMessages}</span>
        <span class="tag">接力 ${ov.relayEdges.length}</span>
      </div>
    </div>
  `;

  const topoBlock = `
    <div class="swarm-hive-topo-host" id="swarm-hive-topo-host" style="height:440px;min-height:380px;display:flex;flex-direction:column;"></div>
  `;

  return `
    <div class="swarm-drawer-stack">
      ${goalBlock}
      ${topoBlock}
      <div class="swarm-ov-section-title">分工线程</div>
      <div class="swarm-threads-grid">${threadsHtml}</div>
      <div class="swarm-ov-section-title">协作时间线</div>
      <div class="swarm-timeline">${timelineHtml}</div>
    </div>
  `;
}

export function renderSwarmWorkspace(
  paneEl,
  roomId,
  {
    renderSafeMarkdown,
    agentSvg,
    getProjectFolders = null,
    getAgentModelOptions = null,
    getAgentReasoningOptions = null,
    ensureAgentCatalog = null,
    isAgentCatalogLoaded = null,
    onRoomDeleted = null,
    onSwarm = null,
    onStateChange,
  } = {}
) {
  const room = (store.nexus.swarm_rooms || []).find((r) => r.id === roomId);
  if (!room) {
    paneEl.innerHTML = `<div class="empty-state">群聊不存在或已被删除，请在左侧点击「+」新建群聊。</div>`;
    return;
  }

  const chiefName = store.nexus.chief_name || "Stella";
  const chiefAvatar = store.nexus.chief_avatar || DEFAULT_CHIEF_AVATAR;
  const folders = typeof getProjectFolders === "function" ? getProjectFolders() || [] : [];
  const availableToAdd = enabledKnownAgents();

  const folderOptions = [
    ...(room.project_dir && !folders.some((f) => f.path === room.project_dir)
      ? [{ value: room.project_dir, label: room.project_dir, sub: "当前目录" }]
      : []),
    ...folders.map((f) => ({
      value: f.path || "",
      label: f.alias || f.name || f.path,
      sub: f.git_branch || f.path,
    })),
  ];
  if (!room.project_dir) {
    folderOptions.unshift({ value: "", label: "默认工作区", sub: "未指定项目目录" });
  }

  paneEl.innerHTML = `
    <div class="orch-shell">
      <div class="swarm-roster-bar">
        <div class="swarm-bar-top">
          <div class="swarm-roster-left">
            <strong style="font-size:13.5px;">${escapeHtml(room.title)}</strong>
            <div class="swarm-folder-wrap" title="各 Agent 独立上下文 · 共用同一项目文件夹">
              <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/></svg>
              <div id="swarm-folder-picker-host"></div>
            </div>
            <span class="tag">独立上下文</span>
          </div>

          <div class="orch-top-right">
            <label class="toggle-check" title="开启后当 Agent 在群内 @ 其他成员时，对方会自动主动接力回复">
              <input type="checkbox" id="swarm-relay-toggle" ${room.relay_enabled !== false ? "checked" : ""} />
              <span>主动接力</span>
            </label>
            <button class="btn btn-sm" type="button" id="swarm-toggle-drawer">${sharedUiState.swarmDrawerCollapsed ? "展开侧栏" : "收起侧栏"}</button>
          </div>
        </div>
      </div>

      <div class="nexus-layout">
        <section class="nexus-chat-col">
          <div class="nexus-feed" id="swarm-feed"></div>
          <div class="nexus-composer-wrap">
            <div class="swarm-mention-bar" id="swarm-mention-bar">
              <button class="swarm-mention-chip" type="button" data-mention="@all">@all 全员</button>
              ${(room.members || [])
                .map((m) => {
                  const working = isMemberWorkingLive(roomId, m);
                  return `<button class="swarm-mention-chip${working ? " is-working" : ""}" type="button" data-mention="@${escapeHtml(m.display_name)}" title="${working ? "正在发言中" : escapeHtml(m.role || "群聊成员")}">${working ? `<span class="swarm-mention-dot" aria-hidden="true"></span>` : ""}@${escapeHtml(m.display_name)}</button>`;
                })
                .join("")}
            </div>
            <div class="harness-composer-card">
              <textarea class="harness-textarea" id="swarm-input" rows="2" placeholder="在「${escapeHtml(room.title)}」发言，支持 @成员 或 @all"></textarea>
              <div class="harness-composer-foot">
                <span class="account-note">${room.relay_enabled !== false ? "各 Agent 上下文独立 · 仅共享项目文件夹 · 支持 @ 自动接力" : "各 Agent 上下文独立 · 已关闭自动接力"}</span>
                <button class="send-circle-btn" id="swarm-send-btn" title="发送到群聊">
                  <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2">
                    <line x1="22" y1="2" x2="11" y2="13" />
                    <polygon points="22 2 15 22 11 13 2 9 22 2" />
                  </svg>
                </button>
              </div>
            </div>
          </div>
        </section>

        <aside class="nexus-drawer ${sharedUiState.swarmDrawerCollapsed ? "is-collapsed" : ""}" id="swarm-drawer">
          <div class="nexus-drawer-tabs" id="swarm-drawer-tabs" style="grid-template-columns:repeat(3,1fr);">
            <button class="tab-btn ${sharedUiState.swarmDrawerTab === "overview" ? "is-active" : ""}" data-swarm-tab="overview">星图概览</button>
            <button class="tab-btn ${sharedUiState.swarmDrawerTab === "members" ? "is-active" : ""}" data-swarm-tab="members">成员</button>
            <button class="tab-btn ${sharedUiState.swarmDrawerTab === "settings" ? "is-active" : ""}" data-swarm-tab="settings">群聊设定</button>
          </div>
          <div class="nexus-drawer-body" id="swarm-drawer-body"></div>
        </aside>
      </div>
    </div>
  `;

  const feedEl = paneEl.querySelector("#swarm-feed");
  const inputEl = paneEl.querySelector("#swarm-input");
  mountFeatureChip("room:"+roomId,inputEl);
  const sendBtn = paneEl.querySelector("#swarm-send-btn");
  const swarmDrawerEl = paneEl.querySelector("#swarm-drawer");
  const swarmDrawerTabsEl = paneEl.querySelector("#swarm-drawer-tabs");
  const swarmDrawerBodyEl = paneEl.querySelector("#swarm-drawer-body");
  const toggleDrawerBtn = paneEl.querySelector("#swarm-toggle-drawer");

  const folderHost = paneEl.querySelector("#swarm-folder-picker-host");
  if (folderHost) {
    mountPopoverSelect(folderHost, {
      value: room.project_dir || "",
      compact: true,
      searchable: folderOptions.length > 5,
      dropDirection: "down",
      options: folderOptions,
      onChange: async (dir) => {
        applyNexusStateSnapshot(await api.swarmSetProjectDir(roomId, dir));
        onStateChange?.();
      },
    });
  }

  function paintSwarmDrawer() {
    const activeTab = ["overview", "members", "settings"].includes(sharedUiState.swarmDrawerTab)
      ? sharedUiState.swarmDrawerTab
      : "overview";
    for (const b of swarmDrawerTabsEl.querySelectorAll("[data-swarm-tab]")) {
      b.classList.toggle("is-active", b.dataset.swarmTab === activeTab);
    }

    if (paneEl.__swarmStarmapCtrl) {
      paneEl.__swarmStarmapCtrl.destroy?.();
      paneEl.__swarmStarmapCtrl = null;
    }

    if (activeTab === "overview") {
      swarmDrawerBodyEl.innerHTML = buildSwarmOverviewHtml(room, chiefName, {
        agentSvg,
      });
      const topoHost = swarmDrawerBodyEl.querySelector("#swarm-hive-topo-host");
      if (topoHost) {
        paneEl.__swarmStarmapCtrl = mountGalaxiaStarmap(topoHost, {
          level: "session",
          room,
          roomId: room.id,
          projectPath: room.project_dir || "",
          sessionTitle: room.goal || room.title || "",
          compact: true,
          exitLabel: "成员",
          enableEscape: false,
          avatar: agentSvg,
          markdown: renderSafeMarkdown,
          onExit: () => {
            sharedUiState.swarmDrawerTab = "members";
            paintSwarmDrawer();
          },
          onRoomUpdate: (next) => {
            if (!next?.id) return;
            const rooms = store.nexus.swarm_rooms || [];
            const idx = rooms.findIndex((r) => r.id === next.id);
            if (idx >= 0) rooms[idx] = { ...rooms[idx], ...next };
            else rooms.push(next);
            onStateChange?.();
          },
        });
      }
      return;
    }

    if (activeTab === "members") {
      let addSelectedAgent = availableToAdd[0]?.id || "";
      let addSelectedModel = "";
      let addSelectedAvatar = "";

      swarmDrawerBodyEl.innerHTML = `
        <div class="swarm-drawer-stack">
          ${(room.members || [])
            .map((m) => {
              const mid = memberKeyOf(m);
              const isWorking = isMemberWorkingLive(roomId, m);
              const isErr = m.status === "error";
              const statusText = isErr ? "异常" : isWorking ? "发言中" : "待命";
              const statusCls = isErr ? "is-err" : isWorking ? "is-working" : "";
              return `
            <div class="swarm-member-card ${statusCls}">
              <div class="swarm-member-card-head">
                <div class="swarm-member-card-id">
                  ${renderMemberAvatarHtml(m, agentSvg, "is-sm")}
                  <div style="min-width:0;">
                    <div style="display:flex;align-items:center;gap:5px;flex-wrap:wrap;">
                      <strong style="font-size:12.5px;">${escapeHtml(m.display_name)}</strong>
                      <span class="tag" style="font-size:10px;">${escapeHtml(m.agent_type)}</span>
                      <span class="swarm-member-state ${statusCls}">
                        <span class="swarm-state-dot ${statusCls}" aria-hidden="true"></span>
                        <span>${statusText}</span>
                      </span>
                    </div>
                    <div class="account-note" style="margin-top:2px;">${escapeHtml(m.role || "群聊成员")}</div>
                  </div>
                </div>
                <div style="display:flex;gap:4px;flex-shrink:0;">
                  <button class="btn btn-sm" type="button" data-swarm-edit="${escapeHtml(mid)}" title="编辑名称、职责与头像">编辑</button>
                  <button class="btn btn-sm" type="button" data-swarm-ping="${escapeHtml(mid)}" ${isWorking ? "disabled" : ""} title="${isWorking ? "该成员正在发言中" : "触发该成员基于当前共享目录主动发言"}">发言</button>
                  <button class="btn btn-sm btn-danger" type="button" data-swarm-remove="${escapeHtml(mid)}" title="移出群聊">移出</button>
                </div>
              </div>
              <div class="swarm-member-card-fields">
                <div class="swarm-field-row">
                  <span class="swarm-field-label">模型</span>
                  <div class="swarm-field-control" data-swarm-model-host="${escapeHtml(mid)}"></div>
                </div>
                <div class="swarm-field-row">
                  <span class="swarm-field-label">推理</span>
                  <div class="swarm-field-control" data-swarm-reasoning-host="${escapeHtml(mid)}"></div>
                </div>
              </div>
            </div>
          `;
            })
            .join("")}

          ${
            availableToAdd.length
              ? `
            <div class="swarm-add-member-card">
              <div style="display:flex;align-items:center;justify-content:space-between;">
                <div style="font-size:12px;font-weight:700;color:var(--ink);">+ 拉入新成员 <span class="account-note">（可重复添加同类型 Agent）</span></div>
                <button type="button" class="swarm-avatar-btn is-sm" id="swarm-add-avatar-btn" title="选择成员头像">
                  ${agentSvg ? agentSvg(addSelectedAgent) : "头像"}
                </button>
              </div>
              <div class="swarm-field-row">
                <span class="swarm-field-label">Agent</span>
                <div class="swarm-field-control" id="swarm-add-agent-host"></div>
              </div>
              <div class="swarm-field-row">
                <span class="swarm-field-label">名称</span>
                <input class="input input-sm swarm-field-control" id="swarm-add-name-input" type="text" placeholder="自定义名称（留空自动编号）" />
              </div>
              <div class="swarm-field-row">
                <span class="swarm-field-label">职责</span>
                <input class="input input-sm swarm-field-control" id="swarm-add-role-input" type="text" placeholder="自定义职责（如：代码审查 / 测试）" />
              </div>
              <div class="swarm-field-row">
                <span class="swarm-field-label">模型</span>
                <div class="swarm-field-control" id="swarm-add-model-host"></div>
              </div>
              <button class="btn btn-sm btn-primary" type="button" id="swarm-add-member-confirm">拉入群聊</button>
            </div>
          `
              : `<div class="account-note" style="text-align:center;padding:8px 0;">当前未启用任何 Agent 插件</div>`
          }
        </div>
      `;

      for (const mHost of swarmDrawerBodyEl.querySelectorAll("[data-swarm-model-host]")) {
        const memId = mHost.dataset.swarmModelHost;
        const member = (room.members || []).find((m) => memberKeyOf(m) === memId);
        if (!member) continue;
        const agentType = member.agent_type;
        const mountMemberPicker = (ensured = false) => {
          if (!mHost.isConnected) return;
          const modelOptions = getSwarmMemberModelOptions(agentType, getAgentModelOptions);
          const curVal = member.model || "";
          if (curVal && !modelOptions.some((o) => o.value === curVal)) {
            modelOptions.splice(1, 0, { value: curVal, label: curVal, sub: "已选" });
          }
          mountPopoverSelect(mHost, {
            value: curVal,
            placeholder: "默认模型",
            compact: true,
            searchable: true,
            dropDirection: "down",
            options: modelOptions,
            onChange: async (nextModel) => {
              applyNexusStateSnapshot(await api.swarmSetMemberModel(roomId, memId, nextModel || null));
              onStateChange?.();
            },
          });
          const loaded =
            typeof isAgentCatalogLoaded === "function"
              ? isAgentCatalogLoaded(agentType)
              : (getAgentModelOptions?.(agentType) || []).length > 0;
          if (!ensured && !loaded && typeof ensureAgentCatalog === "function") {
            ensureAgentCatalog(agentType).then(() => mountMemberPicker(true));
          }
        };
        mountMemberPicker();
      }

      for (const rHost of swarmDrawerBodyEl.querySelectorAll("[data-swarm-reasoning-host]")) {
        const memId = rHost.dataset.swarmReasoningHost;
        const member = (room.members || []).find((m) => memberKeyOf(m) === memId);
        if (!member) continue;
        const agentType = member.agent_type;
        const rOpts = getSwarmMemberReasoningOptions(
          agentType,
          typeof getAgentReasoningOptions === "function"
            ? (type) => getAgentReasoningOptions(type, member.model || null)
            : null
        );
        const curR = member.reasoning_effort || "";
        if (curR && !rOpts.some((o) => o.value === curR)) {
          rOpts.push({ value: curR, label: formatReasoningLabel(curR), sub: "当前" });
        }
        mountPopoverSelect(rHost, {
          value: curR,
          placeholder: "默认推理",
          compact: true,
          searchable: false,
          dropDirection: "down",
          options: rOpts,
          onChange: async (nextEffort) => {
            applyNexusStateSnapshot(
              await api.swarmSetMemberReasoning(roomId, memId, nextEffort || "")
            );
            onStateChange?.();
          },
        });
      }

      const addAgentHost = swarmDrawerBodyEl.querySelector("#swarm-add-agent-host");
      const addModelHost = swarmDrawerBodyEl.querySelector("#swarm-add-model-host");
      const addAvatarBtn = swarmDrawerBodyEl.querySelector("#swarm-add-avatar-btn");
      const paintAddAvatarBtn = () => {
        if (!addAvatarBtn) return;
        addAvatarBtn.innerHTML = renderMemberAvatarHtml(
          { agent_type: addSelectedAgent, avatar: addSelectedAvatar },
          agentSvg,
          "is-sm"
        );
      };
      addAvatarBtn?.addEventListener("click", () => {
        openAvatarPickerModal({
          currentAvatar: addSelectedAvatar,
          agentType: addSelectedAgent,
          agentSvg,
          onSelect: (nextAvatar) => {
            addSelectedAvatar = nextAvatar || "";
            paintAddAvatarBtn();
          },
        });
      });

      const mountAddModelPicker = (agentId, ensured = false, keepValue = false) => {
        if (!addModelHost) return;
        if (!keepValue) addSelectedModel = "";
        mountPopoverSelect(addModelHost, {
          value: addSelectedModel || "",
          placeholder: "默认模型",
          compact: true,
          searchable: true,
          dropDirection: "up",
          options: getSwarmMemberModelOptions(agentId, getAgentModelOptions),
          onChange: (val) => {
            addSelectedModel = val || "";
          },
        });
        const loaded =
          typeof isAgentCatalogLoaded === "function"
            ? isAgentCatalogLoaded(agentId)
            : (getAgentModelOptions?.(agentId) || []).length > 0;
        if (!ensured && !loaded && typeof ensureAgentCatalog === "function") {
          ensureAgentCatalog(agentId).then(() => mountAddModelPicker(agentId, true, true));
        }
      };

      if (addAgentHost && availableToAdd.length) {
        mountPopoverSelect(addAgentHost, {
          value: addSelectedAgent,
          compact: true,
          dropDirection: "up",
          options: availableToAdd.map((a) => ({
            value: a.id,
            label: a.label,
            iconHtml: agentSvg ? agentSvg(a.id) : "",
          })),
          onChange: (agentId) => {
            addSelectedAgent = agentId;
            paintAddAvatarBtn();
            mountAddModelPicker(agentId);
          },
        });
        mountAddModelPicker(addSelectedAgent);
      }

      swarmDrawerBodyEl
        .querySelector("#swarm-add-member-confirm")
        ?.addEventListener("click", async () => {
          if (!addSelectedAgent) return;
          const customName = swarmDrawerBodyEl.querySelector("#swarm-add-name-input")?.value?.trim() || null;
          const customRole = swarmDrawerBodyEl.querySelector("#swarm-add-role-input")?.value?.trim() || null;
          applyNexusStateSnapshot(
            await api.swarmAddMember(
              roomId,
              addSelectedAgent,
              customRole,
              addSelectedModel || null,
              customName,
              addSelectedAvatar || null
            )
          );
          onStateChange?.();
        });

      return;
    }

    swarmDrawerBodyEl.innerHTML = `
      <div class="swarm-drawer-stack">
        <div class="nexus-drawer-card">
          <div class="nexus-drawer-card-head">
            <strong>共用项目目录</strong>
            <span class="tag">独立上下文</span>
          </div>
          <div class="account-note" style="font-family:var(--font-mono);word-break:break-all;">${escapeHtml(room.project_dir || "默认工作区")}</div>
          <div id="swarm-settings-folder-host" style="margin-top:4px;"></div>
          <button class="btn btn-sm" type="button" id="swarm-browse-folder-btn" style="margin-top:6px;">浏览系统文件夹...</button>
        </div>

        <div class="nexus-drawer-card">
          <div class="nexus-drawer-card-head">
            <strong>群聊协作规则</strong>
          </div>
          <label class="toggle-check">
            <input type="checkbox" id="swarm-settings-relay" ${room.relay_enabled !== false ? "checked" : ""} />
            <span>开启主动 @ 接力回复</span>
          </label>
          <div class="account-note" style="margin-top:6px;line-height:1.5;">
            每位成员维护独立 Agent 会话与模型/推理配置，仅共享同一个项目目录。使用 <code>@all</code> 或 <code>@成员</code> 可精准触发响应。
          </div>
        </div>

        <div class="nexus-drawer-card swarm-drawer-actions">
          <div class="swarm-danger-actions">
            <button class="btn btn-sm" type="button" id="swarm-settings-clear" ${(room.messages || []).length ? "" : "disabled"}>清空消息</button>
            <button class="btn btn-sm btn-danger" type="button" id="swarm-settings-delete">删除当前群聊</button>
          </div>
          <div class="swarm-action-error" id="swarm-settings-error" hidden></div>
        </div>
      </div>
    `;

    const settingsErrorEl = swarmDrawerBodyEl.querySelector("#swarm-settings-error");
    const showSettingsError = (err) => {
      if (!settingsErrorEl) return;
      const msg = String(err?.message || err || "").trim();
      settingsErrorEl.textContent = msg;
      settingsErrorEl.hidden = !msg;
    };

    const settingsFolderHost = swarmDrawerBodyEl.querySelector("#swarm-settings-folder-host");
    if (settingsFolderHost) {
      mountPopoverSelect(settingsFolderHost, {
        value: room.project_dir || "",
        compact: true,
        searchable: folderOptions.length > 5,
        dropDirection: "down",
        options: folderOptions,
        onChange: async (dir) => {
          showSettingsError("");
          try {
            applyNexusStateSnapshot(await api.swarmSetProjectDir(roomId, dir));
            onStateChange?.();
          } catch (err) {
            showSettingsError(err);
          }
        },
      });
    }

    swarmDrawerBodyEl
      .querySelector("#swarm-browse-folder-btn")
      ?.addEventListener("click", async () => {
        showSettingsError("");
        const picked = await api.pickFolder(room.project_dir || null).catch(() => null);
        if (picked) {
          try {
            applyNexusStateSnapshot(await api.swarmSetProjectDir(roomId, picked));
            onStateChange?.();
          } catch (err) {
            showSettingsError(err);
          }
        }
      });

    swarmDrawerBodyEl
      .querySelector("#swarm-settings-relay")
      ?.addEventListener("change", async (e) => {
        showSettingsError("");
        try {
          applyNexusStateSnapshot(await api.swarmToggleRelay(roomId, e.target.checked));
          onStateChange?.();
        } catch (err) {
          e.target.checked = !e.target.checked;
          showSettingsError(err);
        }
      });

    swarmDrawerBodyEl
      .querySelector("#swarm-settings-clear")
      ?.addEventListener("click", async (e) => {
        const btn = e.currentTarget;
        showSettingsError("");
        const confirmed = await showConfirmDialog({
          title: "清空群聊消息",
          message: `确定清空「${room.title}」的全部看板消息并停止当前活跃响应吗？成员配置将保留。`,
          confirmLabel: "清空消息",
          cancelLabel: "取消",
          danger: true,
        });
        if (!confirmed) return;
        btn.disabled = true;
        try {
          const nextState = await api.swarmClearRoom(roomId);
          if (store.nexus.swarmStreaming?.[roomId]) {
            delete store.nexus.swarmStreaming[roomId];
          }
          applyNexusStateSnapshot(nextState);
          const refreshed = (store.nexus.swarm_rooms || []).find((r) => r.id === roomId);
          if (refreshed) {
            room.messages = refreshed.messages || [];
            room.members = refreshed.members || room.members;
          }
          paintSwarmFeed();
          paintSwarmDrawer();
          onStateChange?.();
        } catch (err) {
          btn.disabled = false;
          showSettingsError(err);
        }
      });

    swarmDrawerBodyEl
      .querySelector("#swarm-settings-delete")
      ?.addEventListener("click", async (e) => {
        const btn = e.currentTarget;
        showSettingsError("");
        const confirmed = await showConfirmDialog({
          title: "删除群聊",
          message: `确定删除群聊「${room.title}」吗？相关消息板记录将被移除，活跃响应将被终止。`,
          confirmLabel: "删除群聊",
          cancelLabel: "取消",
          danger: true,
        });
        if (!confirmed) return;
        btn.disabled = true;
        try {
          const nextState = await api.swarmDeleteRoom(roomId);
          paneEl.__swarmStarmapCtrl?.destroy?.();
          paneEl.__swarmStarmapCtrl = null;
          paneEl.__orchPaintSwarmFeed = null;
          if (store.nexus.swarmStreaming?.[roomId]) {
            delete store.nexus.swarmStreaming[roomId];
          }
          applyNexusStateSnapshot(nextState);
          onRoomDeleted?.(roomId);
          onStateChange?.();
        } catch (err) {
          btn.disabled = false;
          showSettingsError(err);
        }
      });
  }

  paintSwarmDrawer();

  swarmDrawerTabsEl.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-swarm-tab]");
    if (!btn) return;
    sharedUiState.swarmDrawerTab = btn.dataset.swarmTab;
    paintSwarmDrawer();
  });

  toggleDrawerBtn.addEventListener("click", () => {
    sharedUiState.swarmDrawerCollapsed = !sharedUiState.swarmDrawerCollapsed;
    swarmDrawerEl.classList.toggle("is-collapsed", sharedUiState.swarmDrawerCollapsed);
    toggleDrawerBtn.textContent = sharedUiState.swarmDrawerCollapsed ? "展开侧栏" : "收起侧栏";
  });

  // Delegate updates have their own lifecycle. Only the newest excerpt and
  // ordering change while an agent reports progress.
  const delegates = new Map();
  let delegateCard;
  function paintDelegates() {
    const entries = store.nexus.delegateFeed || [];
    if (!entries.length) {
      delegateCard?.remove();
      delegateCard = null;
      delegates.clear();
      return;
    }
    if (!delegateCard) {
      delegateCard = document.createElement("div");
      delegateCard.className = "orch-delegate-card";
      delegateCard.innerHTML = '<div class="orch-delegate-title">委派动态</div>';
      feedEl.prepend(delegateCard);
    }
    const keys = new Set(entries.map(d => d.key));
    for (const [key, row] of delegates) {
      if (keys.has(key)) continue;
      row.node.remove();
      delegates.delete(key);
    }
    entries.forEach((d, index) => {
      const running = d.phase !== "end";
      const task = String(d.task || "").slice(0, 80);
      let row = delegates.get(d.key);
      if (!row || row.running !== running || row.task !== task) {
        const node = document.createElement(running ? "div" : "details");
        node.className = "orch-delegate-row" + (running ? " is-run" : "");
        const head = `<span class="orch-delegate-dot${running ? " is-run" : ""}"></span><span class="orch-delegate-agent">委派 → ${escapeHtml(d.agent)}</span><span class="orch-delegate-task">${escapeHtml(task)}</span><span class="tag">${running ? "运行中" : "完成"}</span>`;
        node.innerHTML = running ? head : `<summary>${head}</summary>`;
        if (!running && row?.node.open) node.open = true;
        row?.node.remove();
        row = {node, running, task};
        delegates.set(d.key, row);
      }
      const tail = String(d.text || "").slice(-220);
      if (tail !== row.text) {
        row.text = tail;
        if (!tail) row.tail?.remove();
        else {
          if (!row.tail) {
            row.tail = document.createElement("div");
            row.tail.className = "orch-delegate-tail";
          }
          if (!row.tail.parentNode) row.node.append(row.tail);
          const text = row.tail.firstChild;
          if (text && tail.startsWith(text.data)) text.appendData(tail.slice(text.length));
          else row.tail.textContent = tail;
        }
      }
      const at = delegateCard.children[index + 1];
      if (at !== row.node) delegateCard.insertBefore(row.node, at || null);
    });
  }

  function messageHtml(m, copyIdx, content) {
    if (m.call) return swarmResult(m.call, renderSafeMarkdown);
    if (m.sender_type === "user") {
      const seqText = postSeqLabel(m);
      const refsHtml = postRefsChipsHtml(m.refs);
      return `<div class="nexus-msg-row is-user" data-swarm-copy-idx="${copyIdx}"><div class="nexus-msg-col is-user"><div class="nexus-msg-user">${escapeHtml(content)}${seqText || refsHtml ? `<div class="swarm-msg-meta-row is-on-user">${refsHtml}${seqText ? `<span class="swarm-seq-label">${escapeHtml(seqText)}</span>` : ""}</div>` : ""}</div><div class="msg-actions">${messageButton("msg-copy", "复制原文", "copy")}</div></div></div>`;
    }
    if (m.sender_type === "system") {
      const kind = String(m.kind || "message").trim().toLowerCase();
      const kindBadge = postKindBadgeHtml(kind);
      const refsHtml = postRefsChipsHtml(m.refs);
      const seqText = postSeqLabel(m);
      return `<div class="swarm-sys-note" data-post-kind="${escapeHtml(kind)}">${kindBadge}${escapeHtml(content)}${refsHtml}${seqText ? `<span class="swarm-seq-label">${escapeHtml(seqText)}</span>` : ""}</div>`;
    }
    const memberObj = m.member_id
      ? (room.members || []).find((x) => memberKeyOf(x) === m.member_id)
      : m.agent_type
      ? (room.members || []).find((x) => x.agent_type === m.agent_type && x.display_name === m.sender_name) ||
        (room.members || []).find((x) => x.agent_type === m.agent_type)
      : null;
    const avatarHtml =
      m.sender_type === "chief"
        ? `<img class="agent-avatar-img" src="${escapeHtml(chiefAvatar)}" alt="" />`
        : memberObj
        ? renderMemberAvatarHtml(memberObj, agentSvg, "is-xs")
        : agentSvg
        ? agentSvg(m.agent_type || m.sender_name)
        : "";
    const modelTag =
      m.sender_type === "chief"
        ? getGatewayModelDisplay(store.nexus.brain_model)
        : memberObj?.model || "";
    const roleText = memberObj?.role && memberObj.role.trim().toLowerCase() !== String(m.sender_name || "").trim().toLowerCase()
      ? memberObj.role.trim()
      : "";
    const seqText = postSeqLabel(m);
    return `
      <div class="nexus-msg-row is-bot" data-swarm-copy-idx="${copyIdx}">
        <div class="nexus-msg-col is-bot">
          <div class="nexus-msg-bot swarm-board-msg" data-post-kind="${escapeHtml(String(m.kind || "message").trim().toLowerCase())}">
            <div class="nexus-bot-head swarm-bot-head">
              <span class="nexus-bot-badge swarm-bot-badge">
                ${avatarHtml}
                <span>${escapeHtml(m.sender_name)}</span>
                ${roleText ? `<span class="account-note swarm-role-label">${escapeHtml(roleText)}</span>` : ""}
                ${modelTag ? `<span class="tag">${escapeHtml(modelTag)}</span>` : ""}
                ${memberObj?.reasoning_effort ? `<span class="tag">${escapeHtml(formatReasoningShort(memberObj.reasoning_effort))}</span>` : ""}
                ${m.proactive ? `<span class="tag is-proactive">主动发言</span>` : ""}
                ${postKindBadgeHtml(m.kind)}
                ${postRefsChipsHtml(m.refs)}
              </span>
              <span class="nexus-bot-time">${seqText ? `<span class="swarm-seq-label">${escapeHtml(seqText)}</span>` : ""}${escapeHtml(formatTime(m.timestamp_ms))}</span>
            </div>
            <div class="md-body">${renderSafeMarkdown ? renderSafeMarkdown(content) : escapeHtml(content)}</div>
          </div>
          <div class="msg-actions">${messageButton("msg-copy", "复制原文", "copy")}</div>
        </div>
      </div>
    `;
  }

  function streamHtml(streamKey) {
    const memberObj =
      streamKey === "chief"
        ? null
        : (room.members || []).find((x) => memberKeyOf(x) === streamKey) ||
          (room.members || []).find((x) => x.agent_type === streamKey);
    const sAvatar =
      streamKey === "chief"
        ? `<img class="agent-avatar-img" src="${escapeHtml(chiefAvatar)}" alt="" />`
        : memberObj
        ? renderMemberAvatarHtml(memberObj, agentSvg, "is-xs")
        : agentSvg
        ? agentSvg(streamKey)
        : "";
    const sName =
      streamKey === "chief"
        ? chiefName
        : memberObj?.display_name || streamKey;
    const sModel =
      streamKey === "chief"
        ? getGatewayModelDisplay(store.nexus.brain_model)
        : memberObj?.model || "";
    return `
    <div class="nexus-msg-row is-bot">
      <div class="nexus-msg-bot is-streaming swarm-board-msg">
        <div class="nexus-bot-head swarm-bot-head">
          <span class="nexus-bot-badge swarm-bot-badge">
            ${sAvatar}
            <span>${escapeHtml(sName)}</span>
            ${sModel ? `<span class="tag">${escapeHtml(sModel)}</span>` : ""}
            <span class="swarm-streaming-pill"><span class="swarm-state-dot is-working" aria-hidden="true"></span>正在输入...</span>
          </span>
        </div>
        <div class="md-body"></div>
      </div>
    </div>
  `;
  }

  const streams = new Map();
  const syncHistory = createFeedHistory(feedEl);
  let callsSignature;
  let messageCount = 0;
  let empty;
  let delegatesChanged = false;
  const {update, schedule} = createFeedPainter(feedEl, (history) => {
    if (history) {
      const calls = swarmCalls(store.nexus.swarm_rooms, "swarm:" + roomId);
      callsSignature = JSON.stringify(calls);
      const msgs = [...(room.messages || []), ...calls.map(call => ({call, timestamp_ms:call.created_at_ms}))];
      if (calls.length) msgs.sort((a,b) => a.timestamp_ms - b.timestamp_ms);
      messageCount = msgs.length;
      const payloads = msgs.map(m => m.call ? null : sanitizeSwarmDisplayText(m.content));
      feedEl.__swarmCopyPayloads = payloads;
      const opened = new Map([...feedEl.querySelectorAll("[data-swarm-call]")].map(el =>
        [el.dataset.swarmCall, [...el.querySelectorAll("details")].map(d => d.open)]));
      const keys = msgs.map(m => JSON.stringify(m));
      const changed = syncHistory(keys, i => messageHtml(msgs[i], i, payloads[i]),
        streams.values().next().value?.row ?? null);
      for (const el of changed) {
        const flags = opened.get(el.dataset.swarmCall);
        if (flags) el.querySelectorAll("details").forEach((d,i) => d.open = !!flags[i]);
      }
    }
    if (history || delegatesChanged) paintDelegates();
    delegatesChanged = false;
    const active = store.nexus.swarmStreaming?.[roomId] || {};
    for (const [key, stream] of streams) {
      if (active[key]) continue;
      stream.row.remove();
      streams.delete(key);
    }
    for (const [key, text] of Object.entries(active)) {
      if (!text) continue;
      let stream = streams.get(key);
      if (!stream) {
        feedEl.insertAdjacentHTML("beforeend", streamHtml(key).trim());
        const row = feedEl.lastElementChild;
        stream = {row, body: row.querySelector(".md-body")};
        streams.set(key, stream);
      }
      if (text === stream.text) continue;
      stream.text = text;
      paintStreamingMarkdown(stream.body, sanitizeSwarmDisplayText(text), renderSafeMarkdown || escapeHtml);
    }
    if (messageCount || streams.size) {
      empty?.remove();
      empty = null;
    } else if (!empty) {
      feedEl.insertAdjacentHTML("beforeend", `
        <div class="empty-state" style="margin:auto;max-width:480px;">
          群聊消息板已就绪！各成员保持独立对话上下文，共用项目目录 <code>${escapeHtml(room.project_dir || "默认工作区")}</code>。可在上方为每个 Agent 切换模型，或用 <strong>@all</strong> / <strong>@成员</strong> 发起协作。
        </div>`.trim());
      empty = feedEl.lastElementChild;
    }
  });

  function paintSwarmFeed(onlyCalls = false) {
    if (onlyCalls === true && callsSignature === JSON.stringify(swarmCalls(store.nexus.swarm_rooms, "swarm:" + roomId))) return;
    update();
  }
  paintSwarmFeed.schedule = ({delegates = false} = {}) => {
    delegatesChanged ||= delegates;
    schedule();
  };
  paintSwarmFeed();
  paneEl.__orchPaintSwarmFeed = paintSwarmFeed;

  inputEl.addEventListener("input",()=>inputEl.setCustomValidity(""));
  async function postToSwarm(text) {
    if (sendBtn.disabled) return;
    const clean = String(text || "").trim();
    if (!clean) return;
    if (!gateway() && !clean.includes("@")) {
      inputEl.setCustomValidity("模型网关已停用，请先 @ 群成员发起对话。");
      inputEl.reportValidity();
      return;
    }
    sendBtn.disabled=true;
    try {
      const feature=pendingFeature("room:"+roomId);
      const nextState=await api.swarmPostMessage(roomId,clean,feature?null:buildLiveContextSnapshot(),feature?.reference);
      if(feature)clearFeature("room:"+roomId,feature);
      if (inputEl.value.trim()===clean) inputEl.value="";
      applyNexusStateSnapshot(nextState);
      onStateChange?.();
    } catch(e) {
      inputEl.setCustomValidity(String(e?.message||e));
      inputEl.reportValidity();
    } finally {
      sendBtn.disabled=false;
    }
  }

  paneEl.querySelector(".orch-shell").addEventListener("click", async (e) => {
    const codeBtn = e.target.closest("[data-copy-code]");
    if (codeBtn) {
      e.__astrismCodeCopied = true;
      const code = codeBtn.closest(".md-code-block")?.querySelector("pre code")?.textContent ?? "";
      await copyWithButtonFeedback(codeBtn, code, messageIcon);
      return;
    }
    const copyBtn = e.target.closest("[data-msg-copy]");
    if (copyBtn) {
      const row = copyBtn.closest(".nexus-msg-row[data-swarm-copy-idx]");
      const idx = row ? Number(row.dataset.swarmCopyIdx) : -1;
      const text = (idx >= 0 ? feedEl.__swarmCopyPayloads?.[idx] : null) ?? row?.querySelector(".md-body, .nexus-msg-user")?.textContent ?? "";
      await copyWithButtonFeedback(copyBtn, text, messageIcon);
      return;
    }
    const saveGoalBtn = e.target.closest("[data-swarm-goal-save]");
    if (saveGoalBtn) {
      const card = saveGoalBtn.closest(".swarm-goal-card");
      const val = card?.querySelector("[data-swarm-goal-input]")?.value?.trim() || "";
      applyNexusStateSnapshot(await api.swarmSetGoal(roomId, val));
      onStateChange?.();
      return;
    }
    const editBtn = e.target.closest("[data-swarm-edit]");
    if (editBtn) {
      const targetId = editBtn.dataset.swarmEdit;
      const member = (room.members || []).find((m) => memberKeyOf(m) === targetId);
      if (member) {
        openMemberEditModal({
          roomId,
          member,
          agentSvg,
          onSaved: () => onStateChange?.(),
        });
      }
      return;
    }
    const pingBtn = e.target.closest("[data-swarm-ping]");
    if (pingBtn) {
      if (pingBtn.disabled) return;
      pingBtn.disabled = true;
      try {
        applyNexusStateSnapshot(
          await api.swarmProactivePing(roomId, pingBtn.dataset.swarmPing, buildLiveContextSnapshot())
        );
        onStateChange?.();
      } catch (err) {
        pingBtn.disabled = false;
        inputEl.setCustomValidity(String(err?.message || err));
        inputEl.reportValidity();
      }
      return;
    }
    const rmBtn = e.target.closest("[data-swarm-remove]");
    if (rmBtn) {
      if (rmBtn.disabled) return;
      rmBtn.disabled = true;
      try {
        applyNexusStateSnapshot(await api.swarmRemoveMember(roomId, rmBtn.dataset.swarmRemove));
        onStateChange?.();
      } catch (err) {
        rmBtn.disabled = false;
        inputEl.setCustomValidity(String(err?.message || err));
        inputEl.reportValidity();
      }
    }
  });

  paneEl.querySelector("#swarm-relay-toggle").addEventListener("change", async (e) => {
    applyNexusStateSnapshot(await api.swarmToggleRelay(roomId, e.target.checked));
    onStateChange?.();
  });

  paneEl.querySelector("#swarm-mention-bar").addEventListener("click", (e) => {
    const chip = e.target.closest("[data-mention]");
    if (!chip) return;
    const tag = `${chip.dataset.mention} `;
    const cur = inputEl.value;
    inputEl.value = cur && !cur.endsWith(" ") ? `${cur} ${tag}` : `${cur}${tag}`;
    inputEl.focus();
  });

  sendBtn.addEventListener("click", () => postToSwarm(inputEl.value));
  inputEl.addEventListener("keydown", (e) => {
    if (e.isComposing || e.keyCode === 229) return;
    if (e.repeat) return;
    if (isSendKey(e)) {
      e.preventDefault();
      postToSwarm(inputEl.value);
    }
  });
}
