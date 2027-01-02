import { getPluginModule, watchPluginModule, openPlugin, pluginAction } from "../plugins/services.js";
import { installProjectLayout } from "./project-layout.js";
import { isProMode } from "../ui-prefs.js";
import { openLspSetup } from "./project-lsp.js";
import { taskNames } from "./project-tasks.js";
import { installProjectTerminal } from "./project-terminal.js";
import { installDevBrowser } from "./dev-browser.js";
import { installSideChat } from "./side-chat.js";
import { installSideBrowser } from "./side-browser.js";
import { installChatTurnRail } from "./chat-turn-rail.js";
import { createAureoleController } from "./aureole-state.js";
import { createHypernovaController, renderAureoleUserInput, renderAureoleGoal, renderAgentPlan } from "./hypernova.js";
import { createStreamRenderer } from "./herdr-stream.js";
import { installComposerSuggestions } from "./herdr-suggestions.js";
import { renderContextRing } from "./herdr-context-ring.js";
import { openGitReview, closeGitReview } from "./git-review.js";
import { initAgentWorkspace } from "./agent-workspace.js";
import { getService } from "../plugins/services.js";
import {
  agentKeys, resolveAgentDef, agentMatchesMagpieProvider,
  agentSupportsSteer,
} from "../../plugins/agents/shared.js";
import {
  chatDisplay, isSendKey, paintAccess as renderAccess, getAgentCapabilities,
  agentPermissionFor, agentServiceKey,
} from "../chat-display.js";
import { api } from "../api.js";
import { absoluteFilePath, localFilePath, openFileContextMenu } from "./file-preview.js";
import { openCodePreview, closeProjectFiles, handleTrailIntent, resetTrailIntents, openProjectFiles, mergeTurnChange, updateTurnChanges } from "./project-files.js";
import {
  createAttachments, mountMessageFiles, mountEditFiles, parseUserAttachments, showAttachmentPreview, stageFiles,
  NEW_FILES,
} from "./attachments.js";
import { installHerdrControls } from "./herdr-controls.js";
import { createLibrary, folderId } from "./chat-library.js";
import { installLibrary } from "./library-actions.js";
import { sessionSources } from "./library-search.js";
import { icon, libraryGroups, renderChat } from "./library-groups.js";
import {
  withTrailFiles, changeRelativePath, extractTurnChanges, getChangeRecordForCard,
  installChangeReviewHandlers, prepareChangeButtons,
} from "./herdr-changes.js";
import { renderProjectHub } from "./project-hub.js";

import { escapeHtml, notifyStore, chiefAvatarUrl, store, subscribeStore } from "../store.js";
import { copyTextToClipboard, createContextMenuController, showAlertDialog, showConfirmDialog } from "../ui-utils.js";
import { matchAgentGijinka } from "./gijinka-card.js";
import { mountApprovals } from "./approvals.js";
import { mountPopoverSelect } from "../popover-select.js";
import { agentDisplayName, agentSvg, isShellSession } from "./herdr-agents.js";
import {
  renderSafeMarkdown, timelineFragment, showTimelineBody, assistantContent, hydrateIris,
  turnText, isSkillCommandText, renderTurnHtml, TODO_ICON_DONE, TODO_ICON_ACTIVE,
  TODO_ICON_PENDING, TODO_ICON_FAILED, normalizeTodoRows, extractPlanSteps, finishParts,
  messageIcon, renderChatEntryHtml, retainIrisBoost,
} from "./herdr-messages.js";
import {
  AGENT_CATALOG_CACHE, THINKING_LABELS, shortModelName, formatSessionStamp, catalogKey,
  catalogFor, isAgentCatalogLoaded, catalogModelOptions, agentDefaultModel,
  loadAgentCatalog, ensureAgentCatalog, catalogThinkingFor, modelChoice,
  mountModelThinkingPopover,
} from "./herdr-models.js";
export { agentDisplayName, agentSvg, isShellSession } from "./herdr-agents.js";
export { renderSafeMarkdown, renderUserMessageHtml } from "./herdr-messages.js";

const stageFeature = (...args) => getPluginModule("iris", "iris-feature-context")?.stageFeature(...args);
const refOf = (...args) => getPluginModule("iris", "iris-feature-context")?.refOf(...args);
const mountFeatureChip = (...args) => getPluginModule("iris", "iris-feature-context")?.mountFeatureChip(...args);
const openArchModal = pluginAction("iris", "iris-arch", "openArchModal");
import { flyStellaAvatar } from "./stella-avatar.js";
const nativeRun = (...args) => getPluginModule("galaxia", "galaxia-panel")?.nativeRun(...args);
const groupRun = (...args) => getPluginModule("galaxia", "galaxia-panel")?.groupRun(...args);
const closeLumenPopover = (...args) => getPluginModule("lumen", "lumen-popovers")?.closeLumenPopover(...args);
const openSessionLumenPopover = pluginAction("lumen", "lumen-popovers", "openSessionLumenPopover");
const syncSessionLumenIfOpen = (...args) => getPluginModule("lumen", "lumen-popovers")?.syncSessionLumenIfOpen(...args);
const hiveBusy = (...args) => getPluginModule("galaxia", "galaxia")?.hiveBusy(...args);
const hiveProgress = (...args) => getPluginModule("galaxia", "galaxia")?.hiveProgress(...args);
const renderHive = (...args) => getPluginModule("galaxia", "galaxia")?.renderHive(...args);
const startAutonomousHive = pluginAction("galaxia", "galaxia", "startAutonomousHive");
const galaxiaCalls = (...args) => getPluginModule("galaxia", "galaxia")?.galaxiaCalls(...args) ?? [];
const galaxiaResult = (...args) => getPluginModule("galaxia", "galaxia")?.galaxiaResult(...args);
const openNewGalaxiaModal = pluginAction("stella", "stella", "openNewGalaxiaModal");
const openProfileModal = pluginAction("stella", "stella", "openProfileModal");
const renderChiefWorkspace = (...args) => getPluginModule("stella", "stella")?.renderChiefWorkspace(...args);
const renderGalaxiaWorkspace = (...args) => getPluginModule("stella", "stella")?.renderGalaxiaWorkspace(...args);
const applyStellaStateSnapshot = (...args) => getPluginModule("stella", "stella-shared")?.applyStellaStateSnapshot(...args);







































const TEMP_CHAT_FOLDER_ID = "__temp__";

const NEW_CHAT_ICON = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><path d="M12 20h9"/><path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4Z"/></svg>`;

const NAV_ITEMS = [
  { id: "new_chat", label: "新建对话", icon: NEW_CHAT_ICON },
  { id: "new_swarm", label: "新建群聊", icon: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><path d="M17 21v-2a4 4 0 0 0-4-4H5a4 4 0 0 0-4 4v2"/><circle cx="9" cy="7" r="4"/><path d="M23 21v-2a4 4 0 0 0-3-3.87"/><path d="M16 3.13a4 4 0 0 1 0 7.75"/></svg>` },
];

function appendLog(sessionId, entry) {
  let list = store.herdr.logsBySession.get(sessionId);
  if (!list) {
    list = [];
    store.herdr.logsBySession.set(sessionId, list);
  }
  if (entry.seq !== null && entry.seq !== undefined) {
    if (list.some((item) => item.seq === entry.seq && item.kind === entry.kind)) {
      return;
    }
  }
  // Herdr watch deltas arrive as kind "assistant" without a seq; coalesce
  // consecutive seq-less assistant entries into one.
  const last = list.length > 0 ? list[list.length - 1] : null;
  if (
    entry.kind === "assistant" &&
    (entry.seq === null || entry.seq === undefined) &&
    last &&
    last.kind === "assistant" &&
    !last._pending && !entry._pending && !last.raw?.agent_meta && !entry.raw?.agent_meta &&
    (last.seq === null || last.seq === undefined)
  ) {
    last.content += entry.content;
    last.timestamp_ms = entry.timestamp_ms;
    return;
  }
  list.push(entry);
  if (list.length > 400) {
    list.splice(0, list.length - 400);
  }
}

const RECENT_DIRS_KEY = "astrism.recent-dirs";
const COLLAPSED_FOLDERS_KEY = "astrism.collapsed-folders";

function loadCollapsedFolders() {
  try {
    const keys = JSON.parse(localStorage.getItem(COLLAPSED_FOLDERS_KEY) || "[]");
    if (Array.isArray(keys)) return new Set(keys.filter((key) => typeof key === "string"));
  } catch {
    // The sidebar also works without persistent storage.
  }
  return new Set();
}

let recentDirs = [];
const removedKey = "herdr.removedFolders";
const removedFolders = new Set();
try {
  for (const id of JSON.parse(localStorage.getItem(removedKey) || "[]")) removedFolders.add(id);
} catch { /* Ignore malformed old preferences. */ }
function persistFolders() {
  localStorage.setItem(removedKey, JSON.stringify([...removedFolders]));
  localStorage.setItem(RECENT_DIRS_KEY, JSON.stringify(recentDirs));
}

function loadRecentDirs() {
  try {
    const raw = JSON.parse(localStorage.getItem(RECENT_DIRS_KEY) || "[]");
    return Array.isArray(raw) ? raw.filter((p) => typeof p === "string" && folderId(p)) : [];
  } catch {
    return [];
  }
}

function rememberDir(path) {
  const p = String(path || "").trim();
  const id = folderId(p);
  if (!id) return;
  removedFolders.delete(id);
  recentDirs = [p, ...recentDirs.filter((d) => folderId(d) !== id)];
  try {
    persistFolders();
  } catch {
    // localStorage unavailable; keep in-memory only
  }
}

function getUniqueLiveAgents(sessions) {
  const map = new Map();
  for (const s of sessions) {
    if (!s.is_live) continue;
    const key = String(s.agent || "agent").toLowerCase();
    let entry = map.get(key);
    if (!entry) {
      entry = {
        agent: s.agent,
        connections: [],
        hasPrompting: false,
      };
      map.set(key, entry);
    }
    entry.connections.push(s);
    if (["prompting", "working"].includes(String(s.status).toLowerCase())) {
      entry.hasPrompting = true;
    }
  }
  return Array.from(map.values());
}

export function initHerdrView(container, hooks = {}) {
  container.innerHTML = `
    <div class="offline-banner is-hidden" id="herdr-offline-banner">
      <span id="herdr-offline-msg"></span>
      <div style="display:flex;gap:6px;">
        <button class="btn btn-sm" id="herdr-offline-cfg-btn">配置连接</button>
        <button class="btn btn-sm" id="herdr-retry-btn">重试</button>
      </div>
    </div>

    <div class="herdr-layout">
      <aside class="harness-sidebar">
        <div class="hub-chief-entry" id="hub-chief-card" title="点击进入总调度对话">
          <button type="button" class="hub-chief-avatar-wrap" id="hub-chief-avatar-wrap" aria-label="打开 Stella 对话">
            <img id="hub-chief-avatar"  alt="" />
            <span class="hub-chief-pulse"></span>
          </button>
          <div class="hub-chief-meta">
            <div class="hub-chief-name-row">
              <strong id="hub-chief-name">Stella</strong>
              <span class="hub-chief-badge" id="hub-chief-status">就绪</span>
            </div>
            <div class="hub-chief-sub" id="hub-chief-sub">主 Bot · 记忆与 Galaxia</div>
          </div>
          <button class="icon-mini-btn hub-chief-edit-btn" id="hub-chief-edit-btn" type="button" title="修改名称与头像">✎</button>
        </div>

        <div class="galaxia-sidebar-sec is-empty" id="hub-galaxia-section" hidden>
          <div class="galaxia-sidebar-list" id="hub-galaxia-list"></div>
        </div>

        <div class="live-conns-strip is-hidden" id="live-conns-strip"></div>

        <nav class="harness-nav-list" id="harness-nav-list">
          ${NAV_ITEMS.map(
            (n) => `
            <button class="harness-nav-item" data-subview="${n.id}">
              ${n.icon}
              <span>${escapeHtml(n.label)}</span>
              ${n.sub ? `<span class="harness-nav-sub">${escapeHtml(n.sub)}</span>` : ""}
            </button>`
          ).join("")}
        </nav>

        <div class="folder-section-head">
          <span>文件夹</span>
          <div class="folder-head-actions">
            <button type="button" class="folder-bulk-toggle" id="btn-toggle-folders">全部收起</button>
            <button type="button" class="folder-new-chat" id="btn-folder-new-chat" title="新建对话">${NEW_CHAT_ICON}新建对话</button>
            <button type="button" class="icon-mini-btn" id="btn-sidebar-add-folder" title="添加文件夹" aria-label="添加文件夹">
              <svg width="16" height="16" viewBox="0 0 24 24" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"><path d="M3 6a2 2 0 0 1 2-2h5l2 3h7a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2zM9 13.5h6M12 10.5v6"/></svg>
            </button>
          </div>
        </div>

        <div class="session-list" id="herdr-session-list"></div>
      </aside>

      <div class="project-workbench">
      <div class="harness-workspace">
      <div class="harness-main">
        <div class="harness-topbar">
          <div class="harness-breadcrumb">
            <strong id="herdr-active-title">未选择会话</strong>
            <button type="button" class="tag" id="herdr-active-agent" style="display:none;"></button>
            <span id="chat-routing-slot" hidden></span>
            <span class="tag" id="herdr-ws-tag">STREAM: idle</span>
          </div>
          <div class="project-hub-topbar-slot" id="project-hub-topbar-slot" hidden></div>
          <button class="btn btn-sm" id="herdr-refresh-btn" hidden aria-hidden="true">刷新</button>
          <button type="button" class="btn btn-sm lumen-topbar-capsule" id="lumen-session-btn" data-session-lumen hidden title="会话级 Lumen 状态" aria-haspopup="dialog" aria-expanded="false">
            <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="8"/><path d="m14.8 9.2-1.8 4.4-4.4 1.8 1.8-4.4Z"/></svg>
            <span>Lumen</span>
          </button>
          <button type="button" class="btn btn-sm" data-pro-only id="dev-browser-open" hidden aria-controls="dev-browser-panel" aria-expanded="false">开发浏览器</button>
          <button type="button" class="btn btn-sm" id="herdr-sidechat-open" hidden aria-controls="herdr-sidechat" aria-expanded="false" title="打开独立旁聊">
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 4h16v12H9l-5 4z"/><path d="M8 8h8M8 11h5"/></svg><span>旁聊</span>
          </button>
          <button type="button" class="btn btn-sm" id="galaxia-open" aria-controls="galaxia-panel" aria-expanded="false">
            ${icon("members",15)} <span>Galaxia</span><small></small>
          </button>
          <button type="button" class="btn btn-sm" id="chief-drawer-open" hidden aria-expanded="false" title="展开/收起 Stella 面板">
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3" y="3" width="18" height="18" rx="2"/><line x1="15" y1="3" x2="15" y2="21"/></svg>
            <span>面板</span>
          </button>
          <button type="button" class="library-icon" data-pro-only id="project-terminal-open" hidden aria-controls="project-terminal-panel" aria-expanded="false" title="展开或收起项目终端" aria-label="展开或收起项目终端">
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="4 17 10 11 4 5"/><line x1="12" y1="19" x2="20" y2="19"/></svg>
          </button>
        </div>
        <section class="herdr-pinned-plan" id="herdr-hn-top" hidden aria-label="Aureole 目标"></section>
        <div class="herdr-log-box" id="herdr-chat-pane"></div>
        <div class="subpanel-scroll is-hidden" id="herdr-subpanel-pane"></div>

        <div class="harness-composer-wrap" id="herdr-composer-wrap">
                    <section class="herdr-pinned-plan" id="herdr-pinned-plan" hidden aria-label="Agent 计划"><div data-hypernova-plan hidden></div></section>
          <section class="herdr-pinned-plan" id="herdr-user-input" hidden aria-label="提问"></section>
          <div class="legacy-run-note" id="herdr-acp-install-note" hidden>
            <span data-acp-note-text></span>
            <button type="button" class="btn btn-sm" data-acp-dismiss>暂不提示</button>
            <button type="button" class="btn btn-sm" data-acp-manage>插件页</button>
            <button type="button" class="btn btn-sm btn-primary" data-acp-install>一键安装 ACP</button>
          </div>
          <div class="harness-composer-card">
            <div id="herdr-queue" hidden></div>
            <div class="herdr-prediction-ghost" id="herdr-prediction-ghost" hidden role="button" tabindex="-1" title="按 Tab 或点击采纳为草稿（不会自动发送）"></div>
            <textarea class="harness-textarea" id="herdr-prompt-input" rows="2" placeholder="发送消息..." disabled></textarea>
            <div class="harness-composer-foot" id="chat-composer-foot" data-fit="0">
              <div class="composer-foot-left">
                <div class="model-picker-wrap" id="chat-model-picker"></div>
                <div class="composer-agent-slot" id="chat-agent-composer-slot" hidden></div>
                <button type="button" class="btn btn-sm" id="herdr-collab-mode-btn" title="切换协作模式 Default / Plan (Shift+Tab)" hidden>Default</button>
                <select id="chat-permissions" hidden></select>
              </div>
              <div class="composer-foot-right">
                <div class="composer-context-wrap" id="chat-context-ring"></div>
                <div class="composer-telemetry-wrap" id="chat-telemetry-capsule"></div>
                <button type="button" class="btn btn-sm" id="herdr-steer" title="向当前轮次插话 (Alt+Enter)" hidden>插话</button>
                <button class="send-circle-btn" id="herdr-send-btn" title="发送消息" disabled>
                  <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2">
                    <line x1="22" y1="2" x2="11" y2="13" />
                    <polygon points="22 2 15 22 11 13 2 9 22 2" />
                  </svg>
                </button>
              </div>
            </div>
            <div class="model-popover is-hidden" id="herdr-slash-menu" role="listbox" aria-label="斜杠命令菜单"></div>
            <div class="model-popover is-hidden" id="herdr-mention-menu" role="listbox" aria-label="提及菜单"></div>
          </div>
        </div>
      </div>
      <div class="side-browser-resizer" id="side-browser-resizer" role="separator" aria-orientation="vertical" aria-label="调整右侧栏宽度" tabindex="0"></div>
      <aside id="side-browser" class="side-browser" hidden aria-label="右侧栏">
        <header class="side-browser-bar">
          <div class="side-browser-tabs" role="tablist" aria-label="侧栏标签页"></div>
          <button type="button" class="side-browser-add" id="side-browser-add" aria-haspopup="menu" title="打开面板或工具" aria-label="打开面板或工具">+</button>
          <div class="side-browser-actions">
            <button type="button" class="side-browser-icon-btn" id="side-browser-collapse" title="收起右侧栏" aria-label="收起右侧栏">
              <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3" y="4" width="18" height="16" rx="2"/><line x1="15" y1="4" x2="15" y2="20"/></svg>
            </button>
          </div>
        </header>
        <div class="side-browser-stage" id="side-browser-stage">
          <aside id="galaxia-panel" hidden aria-label="Galaxia 实时协作"></aside>
          <aside data-pro-only id="dev-browser-panel" hidden aria-label="开发浏览器">
            <header><strong>开发浏览器</strong><button class="icon-mini-btn" data-browser-close aria-label="关闭浏览器">×</button></header>
            <form><button type="button" class="icon-mini-btn" data-browser-nav="back" title="后退" aria-label="后退">‹</button>
            <button type="button" class="icon-mini-btn" data-browser-nav="forward" title="前进" aria-label="前进">›</button>
            <button type="button" class="icon-mini-btn" data-browser-nav="reload" title="刷新" aria-label="刷新">↻</button>
            <input data-browser-url aria-label="浏览器地址" placeholder="http://localhost:3000"><button class="btn btn-sm" type="submit">打开</button></form>
            <div data-browser-status role="status"></div><div data-browser-page></div>
          </aside>
          <aside id="herdr-sidechat" hidden aria-label="旁聊">
            <header class="sidechat-header">
              <strong>旁聊</strong>
              <button type="button" class="btn btn-sm" data-sidechat-new title="基于当前主会话重新开始旁聊">新旁聊</button>
              <button type="button" class="icon-mini-btn" data-sidechat-close aria-label="关闭旁聊">×</button>
            </header>
            <div class="sidechat-meta" data-sidechat-meta></div>
            <div class="sidechat-feed" data-sidechat-feed aria-live="polite"></div>
            <div class="sidechat-composer">
              <div role="status" class="sidechat-status" data-sidechat-status></div>
              <textarea class="harness-textarea" data-sidechat-input aria-label="旁聊消息" placeholder="问个问题…" rows="3"></textarea>
              <button type="button" class="btn btn-sm" data-sidechat-stop hidden>停止旁聊</button>
              <button type="button" class="btn btn-sm btn-primary" data-sidechat-send>发送</button>
            </div>
          </aside>
        </div>
      </aside>
      </div>
      <div data-pro-only id="project-terminal-grip" role="separator" aria-orientation="horizontal" aria-label="调整终端高度" tabindex="0"></div>
      <aside data-pro-only id="project-terminal-panel" hidden aria-label="项目终端">
        <header>
          <div class="terminal-head-left">
            <div data-terminal-tabs role="tablist" aria-label="终端标签"></div>
            <button type="button" data-terminal-shell title="打开本地 Shell">
              <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" aria-hidden="true"><path d="M12 5v14M5 12h14"/></svg>
              <span>Shell</span>
            </button>
            <span class="project-tools-sep" aria-hidden="true"></span>
            <div class="terminal-dev-group" role="group" aria-label="运行、调试与语言服务">
              ${Object.entries(taskNames).map(([kind,label])=>{
                const glyphs={
                  run:'<svg width="11" height="11" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M7 5.2v13.6a1 1 0 0 0 1.52.85l10.8-6.8a1 1 0 0 0 0-1.7L8.52 4.35A1 1 0 0 0 7 5.2Z"/></svg>',
                  build:'<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 3 4 7.5 12 12l8-4.5L12 3Z"/><path d="M4 12.5 12 17l8-4.5"/><path d="M4 16.5 12 21l8-4.5"/></svg>',
                  test:'<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9 3h6M10 3v5.4L5.6 17.6A2 2 0 0 0 7.4 20.5h9.2a2 2 0 0 0 1.8-2.9L14 8.4V3"/></svg>',
                  debug:'<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="8" y="7" width="8" height="11" rx="4"/><path d="M9 7V5a3 3 0 0 1 6 0v2M4 10h4M16 10h4M4 15h4M16 15h4M6 6l2.2 1.8M18 6l-2.2 1.8"/></svg>',
                };
                return `<button type="button" data-task="${kind}">${glyphs[kind]||""}<span>${label}</span></button>`;
              }).join("")}
              <button type="button" class="is-icon-only" data-task-settings title="配置运行与调试命令" aria-label="配置项目任务">${icon("options",12)}</button>
              <button type="button" data-lsp-setup title="配置项目语言服务器 (LSP)">
                <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 4H6a2 2 0 0 0-2 2v4a2 2 0 0 1-2 2 2 2 0 0 1 2 2v4a2 2 0 0 0 2 2h2"/><path d="M16 4h2a2 2 0 0 1 2 2v4a2 2 0 0 0 2 2 2 2 0 0 0-2 2v4a2 2 0 0 1-2 2h-2"/></svg>
                <span>LSP</span>
              </button>
            </div>
          </div>
          <span data-terminal-status role="status"></span>
          <div class="terminal-head-actions">
            <button type="button" data-terminal-problems>
              <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="9"/><line x1="12" y1="8" x2="12" y2="12.5"/><circle cx="12" cy="16" r=".8" fill="currentColor"/></svg>
              <span data-problems-label>问题 0</span>
            </button>
            <button type="button" data-terminal-handoff title="将日志和定位信息交给 Agent 分析">
              <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 3l1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8Z"/></svg>
              <span>交给 Agent</span>
            </button>
            <span class="project-tools-sep" aria-hidden="true"></span>
            <button type="button" data-terminal-interrupt disabled title="向当前程序发送 Ctrl+C">
              <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="6" y="6" width="12" height="12" rx="2"/></svg>
              <span>中断</span>
            </button>
            <button type="button" data-terminal-cancel hidden title="结束任务及子进程">
              <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="9"/><path d="m15 9-6 6m0-6 6 6"/></svg>
              <span>取消</span>
            </button>
            <button type="button" data-terminal-restart hidden title="重新运行当前任务">
              <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M20.5 12a8.5 8.5 0 1 1-2.5-6"/><polyline points="20.5 3.5 20.5 8.5 15.5 8.5"/></svg>
              <span>重启</span>
            </button>
            <span class="project-tools-sep" aria-hidden="true"></span>
            <button type="button" class="is-icon-only" data-terminal-hide title="最小化，保留运行状态" aria-label="最小化终端">
              <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" aria-hidden="true"><line x1="6" y1="12" x2="18" y2="12"/></svg>
            </button>
            <button type="button" class="is-icon-only" data-terminal-close title="关闭并结束当前终端" aria-label="关闭并结束当前终端">
              <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6 6 18"/></svg>
            </button>
          </div>
        </header>
        <div class="terminal-meta">
          <span data-terminal-cwd></span>
          <button type="button" data-terminal-location hidden></button>
        </div>
        <div data-terminal-issues hidden></div>
        <div data-terminal-screen></div>
      </aside>
      </div>
    </div>
  `;

  let pendingApprovals = new Set();
  const setApprovalSession = mountApprovals(container,ids => {
    pendingApprovals = ids;
    scheduleSidebar();
  });
  const offlineBanner = container.querySelector("#herdr-offline-banner");
  const offlineMsg = container.querySelector("#herdr-offline-msg");
  const navListEl = container.querySelector("#harness-nav-list");
  const chiefCardEl = container.querySelector("#hub-chief-card");
  const chiefAvatarEl = container.querySelector("#hub-chief-avatar");
  const chiefNameEl = container.querySelector("#hub-chief-name");
  const chiefStatusEl = container.querySelector("#hub-chief-status");
  const chiefSubEl = container.querySelector("#hub-chief-sub");
  const chiefEditBtn = container.querySelector("#hub-chief-edit-btn");
  const galaxiaListEl = container.querySelector("#hub-galaxia-list");
  const newGalaxiaBtn = container.querySelector("#btn-sidebar-new-galaxia");
  const liveConnsStripEl = container.querySelector("#live-conns-strip");
  const sessionListEl = container.querySelector("#herdr-session-list");
  const activeTitleEl = container.querySelector("#herdr-active-title");
  const activeAgentEl = container.querySelector("#herdr-active-agent");
  const wsTagEl = container.querySelector("#herdr-ws-tag");
  const chiefStarmapOpenBtn = container.querySelector("#chief-starmap-open");
  chiefStarmapOpenBtn?.addEventListener("click", () => {
    subpanelPaneEl.__toggleChiefStarmap?.();
  });
  const chiefDrawerOpenBtn = container.querySelector("#chief-drawer-open");
  chiefDrawerOpenBtn?.addEventListener("click", () => {
    subpanelPaneEl.__toggleChiefDrawer?.();
  });

  const switchTerminalBtn = container.querySelector("#herdr-switch-terminal-btn");
  const chatPaneEl = container.querySelector("#herdr-chat-pane");
  installChangeReviewHandlers(chatPaneEl);
  installChatTurnRail(container);
  window.addEventListener("chat-display-saved", () => {
    for (const group of chatPaneEl.querySelectorAll(".tl-tool-group")) {
      group.open = chatDisplay.commands === "expanded";
    }
  });
  const subpanelPaneEl = container.querySelector("#herdr-subpanel-pane");
  const composerWrapEl = container.querySelector("#herdr-composer-wrap");
  const userInputEl = container.querySelector("#herdr-user-input");
  const hnTopEl = container.querySelector("#herdr-hn-top");
  const lastPlanStepsBySid = new Map();
  let chatHypernovaPicker = null, draftHypernovaPicker = null;
  const hypernova = createHypernovaController({
    onUpdate: sid => {
      if (sid == null) { draftHypernovaPicker?.refresh(); return; }
      if (activeSubView !== "chat" || store.herdr.selectedSessionId !== sid) return;
      chatHypernovaPicker?.refresh();
      paintPinnedPlan(undefined, sid);
    },
    onError: (sid, message) => controls.setNotice(sid, message),
    onContinue: sid => {
      if (controls.active(sid) || activeStreams.has(sid)) return;
      return sendChatMessage(sid, "继续执行已审核计划");
    },
  });
  const aureole = createAureoleController({
    onUpdate: sid => {
      if (activeSubView === "chat" && store.herdr.selectedSessionId === sid) paintPinnedPlan(undefined, sid);
    },
    onError: (sid, message) => controls.setNotice(sid, message),
  });
  let pinnedPlanCollapsed = false;
  let pinnedPlanSig = "";
  let pinnedPlanSid = "";
  let pinnedPlanHeadKind = "";
  let pinnedPlanDom = null;
  let pendingUserInputs = [];
  const refreshUserInputBanner = () => { if (activeSubView === "chat") paintPinnedPlan(undefined); };
  api.aureoleUserInputPending().then((list) => {
    pendingUserInputs = Array.isArray(list) ? list : [];
    refreshUserInputBanner();
  }).catch(() => {});
  api.listen("aureole-user-input", ({ payload }) => {
    pendingUserInputs = Array.isArray(payload) ? payload : [];
    refreshUserInputBanner();
  });
  const ensurePinnedPlanDom = (hostEl) => {
    if (!hostEl) return null;
    if (pinnedPlanDom && pinnedPlanDom.host === hostEl && hostEl.querySelector("[data-pinned-list]")) {
      return pinnedPlanDom;
    }
    hostEl.innerHTML = `
      <div class="herdr-pinned-plan-head" role="button" tabindex="0" aria-expanded="${pinnedPlanCollapsed ? "false" : "true"}">
        <span class="tp-status" data-pinned-head-icon></span>
        <span class="herdr-pinned-plan-label">Plan</span>
        <span class="herdr-pinned-plan-count" data-pinned-count></span>
        <span class="herdr-pinned-plan-current" data-pinned-current></span>
        <button type="button" class="herdr-pinned-plan-toggle" data-pinned-toggle>${pinnedPlanCollapsed ? "展开" : "收起"}</button>
      </div>
      <div class="herdr-pinned-plan-body"><section class="turn-plan" aria-label="任务步骤"><ul data-pinned-list></ul></section></div>
    `;
    pinnedPlanHeadKind = "";
    if (hostEl.dataset.todoBound !== "1") {
      hostEl.dataset.todoBound = "1";
      const toggleTodo = () => {
        pinnedPlanCollapsed = !pinnedPlanCollapsed;
        hostEl.classList.toggle("is-collapsed", pinnedPlanCollapsed);
        const dom = ensurePinnedPlanDom(hostEl);
        dom?.head?.setAttribute("aria-expanded", pinnedPlanCollapsed ? "false" : "true");
        if (dom?.toggle) dom.toggle.textContent = pinnedPlanCollapsed ? "展开" : "收起";
      };
      hostEl.addEventListener("click", (e) => {
        if (e.target.closest(".herdr-pinned-plan-head:not(.hn-plan-head)")) toggleTodo();
      });
      hostEl.addEventListener("keydown", (e) => {
        if ((e.key === "Enter" || e.key === " ") && e.target.closest(".herdr-pinned-plan-head:not(.hn-plan-head)")) {
          e.preventDefault();
          toggleTodo();
        }
      });
    }
    pinnedPlanDom = {
      host: hostEl,
      head: hostEl.querySelector(".herdr-pinned-plan-head"),
      headIcon: hostEl.querySelector("[data-pinned-head-icon]"),
      count: hostEl.querySelector("[data-pinned-count]"),
      current: hostEl.querySelector("[data-pinned-current]"),
      toggle: hostEl.querySelector("[data-pinned-toggle]"),
      list: hostEl.querySelector("[data-pinned-list]"),
    };
    return pinnedPlanDom;
  };

  function latestPlanFromEntry(entry) {
    if (!entry) return null;
    const parts = entry.parts || entry.raw?.agent_meta?.parts;
    const tools = entry.tools || entry.raw?.agent_meta?.tools || [];
    if (Array.isArray(parts)) {
      for (let i = parts.length - 1; i >= 0; i--) {
        const p = parts[i];
        if (p?.kind === "plan" && Array.isArray(p.steps) && p.steps.length) return p.steps;
        if (p?.kind === "tool") {
          const t = tools[p.index];
          if (t && !t.is_error) {
            const steps = extractPlanSteps(t.toolName ?? t.name, t.args ?? t.input);
            if (steps) return steps;
          }
        }
      }
    }
    for (let i = tools.length - 1; i >= 0; i--) {
      const t = tools[i];
      if (t && !t.is_error) {
        const steps = extractPlanSteps(t.toolName ?? t.name, t.args ?? t.input);
        if (steps) return steps;
      }
    }
    return null;
  }

  function latestPlanFromRows(rows) {
    let newerPrompt = false;
    for (let i = (rows?.length || 0) - 1; i >= 0; i--) {
      const r = rows[i];
      if (r?.entry?.kind === "prompt" || (r?.turn?.role === "user" &&
          r.turn.blocks?.some(b => b.block_type !== "tool_result"))) {
        newerPrompt = true;
        continue;
      }
      let steps = latestPlanFromEntry(r?.entry);
      if (!steps && r?.turn?.role === "assistant" && Array.isArray(r.turn.blocks)) {
        for (let j = r.turn.blocks.length - 1; j >= 0; j--) {
          const b = r.turn.blocks[j];
          if (b?.block_type === "tool_use" && !b.is_error) {
            steps = extractPlanSteps(b.tool_name, b.input_preview);
            if (steps) break;
          }
        }
      }
      // Stop at the latest snapshot so a completed plan cannot revive an older partial one.
      if (steps) return newerPrompt && normalizeTodoRows(steps).every(row => row.done) ? null : steps;
    }
    return null;
  }

  const collabModeBtn = container.querySelector("#herdr-collab-mode-btn");
  collabModeBtn?.addEventListener("click", () => {
    const targetSid = store.herdr.selectedSessionId;
    if (!targetSid || !String(targetSid).startsWith("chat-")) return;
    const sess = sessionFor(targetSid);
    if (catalogKey(sess?.agent) !== "native") return;
    const inPlan = aureole.state(targetSid)?.collaboration_mode === "plan";
    aureole.setMode(targetSid, inPlan ? "default" : "plan");
  });
  function syncCollabModeButton(sid = store.herdr.selectedSessionId) {
    if (!collabModeBtn) return;
    const sess = sid && sessionFor(sid);
    const isNativeChat = activeSubView === "chat" && Boolean(sid && String(sid).startsWith("chat-") && catalogKey(sess?.agent) === "native");
    if (!isNativeChat) {
      collabModeBtn.hidden = true;
      return;
    }
    const inPlan = aureole.state(sid)?.collaboration_mode === "plan";
    collabModeBtn.hidden = false;
    collabModeBtn.textContent = inPlan ? "Plan · 只读" : "Default";
    collabModeBtn.classList.toggle("btn-primary", inPlan);
    collabModeBtn.disabled = Boolean(aureole.busy(sid) || hypernova.busy(sid) || controls.active(sid) || activeStreams.has(sid));
  }
  function hasActivePlan(sid = store.herdr.selectedSessionId) {
    if (!sid || activeSubView !== "chat") return false;
    const hn = hypernova.state(sid);
    const hnHasWork = Boolean(
      (hn?.enabled && ["awaiting_approval", "approved", "executing", "waiting", "failed"].includes(hn.phase)) || (hn?.enabled && (hn?.plan?.length || hypernova.error(sid) || hn?.last_error))
    );
    const hasProposedPlan = Boolean(aureole.state(sid)?.proposed_plan?.markdown?.trim());
    if (hnHasWork || hasProposedPlan) return true;
    const rows = normalizeTodoRows(lastPlanStepsBySid.get(sid) || null);
    return rows.length > 0;
  }

  function hypernovaPlanOptions(sid) {
    const hn = sid && hypernova.state(sid);
    return {
        busy: hypernova.busy(sid) || controls.active(sid) || activeStreams.has(sid),
        turnActive: controls.active(sid) || activeStreams.has(sid),
        cancelling: hypernova.cancelling(sid),
        error: hypernova.error(sid), onApprove: revision => hypernova.approve(sid, revision),
        onCancel: () => hypernova.cancel(sid), onWake: () => hypernova.wake(sid),
        onContinue: () => !controls.active(sid) && !activeStreams.has(sid) && sendChatMessage(sid, "继续执行已审核计划"),
        onExitPlan: () => aureole.setMode(sid, "default"),
        onExecutePlan: async revision => {
          if (controls.active(sid) || activeStreams.has(sid) || store.herdr.selectedSessionId !== sid) return;
          const proposal = aureole.state(sid)?.proposed_plan;
          if (!proposal || proposal.revision !== revision) return;
          await sendChatMessage(sid, `请执行以下已确认的实施计划：\n\n${proposal.markdown}`, null,
            { planAcceptance: { source_session_id: sid, revision } });
        },
        onExecutePlanFresh: async revision => {
          if (controls.active(sid) || activeStreams.has(sid) || store.herdr.selectedSessionId !== sid) return;
          const sess = sessionFor(sid);
          const proposal = aureole.state(sid)?.proposed_plan;
          if (!sess?.cwd || !proposal || proposal.revision !== revision) return;
          try {
            const { model, thinking } = composerSelection(sess);
            const approvalMode = permissionFor(sess.agent);
            const fresh = await api.herdrAgentCreate("native", sess.cwd, null, model, thinking);
            if (!fresh?.id) throw new Error("创建新会话失败");
            registerChat(fresh);
            if (store.herdr.selectedSessionId !== sid || aureole.state(sid)?.proposed_plan?.revision !== revision) return;
            await selectSession(fresh.id);
            if (store.herdr.selectedSessionId !== fresh.id) return;
            await sendChatMessage(fresh.id, `请执行以下已确认的实施计划：\n\n${proposal.markdown}`, null,
              { selection: { model, thinking }, approvalMode, planAcceptance: { source_session_id: sid, revision } });
          } catch (err) {
            controls.setNotice(sid, String(err?.message || err));
          }
        },
        onRevisePlan: () => { promptInput?.focus(); },
        onSettings: () => hypernova.picker(sid, true).settings(),
        onReport: () => !controls.active(sid) && !activeStreams.has(sid) && sendChatMessage(sid, "生成 Hypernova Iris 报告"),

    };
  }

  function paintOverviewPlan(slotEl, sid = store.herdr.selectedSessionId, stepsOverride = undefined) {
    if (!slotEl) return;
    const hn = sid && hypernova.state(sid);
    const sameChat = activeSubView === "chat" && sid === store.herdr.selectedSessionId;
    const hnHasWork = Boolean(
      (hn?.enabled && ["awaiting_approval", "approved", "executing", "waiting", "failed"].includes(hn.phase)) || (hn?.enabled && (hn?.plan?.length || hypernova.error(sid) || hn?.last_error))
    );
    const hasProposedPlan = Boolean(aureole.state(sid)?.proposed_plan?.markdown?.trim());
    const ordinary = sid && aureole.state(sid);
    const ordinaryHasPanel = Boolean(sameChat && ordinary?.collaboration_mode === "plan" && hasProposedPlan);
    const hnHasPanel = Boolean(sameChat && !ordinaryHasPanel && hn?.enabled && (hnHasWork || hn.phase !== "idle"));
    if (hnHasPanel || ordinaryHasPanel) {
      pinnedPlanSig = "";
      pinnedPlanDom = null;
      const rows = normalizeTodoRows(stepsOverride !== undefined ? stepsOverride : lastPlanStepsBySid.get(sid));
      const liveSteps = rows.map(row => ({ task: row.title, status: row.failed ? "failed" : row.done ? "done" : row.active ? "running" : "pending" }));
      const options = hypernovaPlanOptions(sid);
      renderAgentPlan(slotEl, hnHasPanel ? hn : ordinary, {...options, error: hnHasPanel ? options.error : "", busy: options.busy || aureole.busy(sid), liveSteps});
      return;
    }

    const rawSteps = stepsOverride !== undefined ? stepsOverride : lastPlanStepsBySid.get(sid);
    const rows = normalizeTodoRows(rawSteps);
    if (!rows.length || !sameChat) {
      pinnedPlanSig = "";
      pinnedPlanSid = sid || "";
      slotEl.hidden = true;
      slotEl.dataset.signature = "";
      return;
    }
    slotEl.dataset.signature = "";
    const sig = JSON.stringify(rows);
    pinnedPlanSid = sid || "";
    if (sig === pinnedPlanSig && !slotEl.hidden && pinnedPlanDom?.host === slotEl) return;
    pinnedPlanSig = sig;
    const dom = ensurePinnedPlanDom(slotEl);
    if (!dom) return;
    const doneCount = rows.filter(r => r.done).length;
    const activeRow = rows.find(r => r.active);
    const failedRow = rows.find(r => r.failed);
    const allDone = doneCount === rows.length;
    const headKind = activeRow ? "doing" : failedRow ? "failed" : allDone ? "done" : "pending";
    if (headKind !== pinnedPlanHeadKind) {
      pinnedPlanHeadKind = headKind;
      dom.headIcon.innerHTML = headKind === "doing"
        ? TODO_ICON_ACTIVE
        : headKind === "failed"
          ? TODO_ICON_FAILED
          : headKind === "done"
            ? TODO_ICON_DONE
            : TODO_ICON_PENDING;
    }
    const currentText = activeRow
      ? activeRow.title
      : failedRow
        ? failedRow.title
        : allDone
          ? "全部步骤已完成"
          : rows.find(r => !r.done)?.title || "";
    const countText = `${doneCount}/${rows.length}`;
    if (dom.count.textContent !== countText) dom.count.textContent = countText;
    if (dom.current.textContent !== currentText) {
      dom.current.textContent = currentText;
      dom.current.title = currentText;
    }
    while (dom.list.children.length > rows.length) {
      dom.list.lastElementChild.remove();
    }
    rows.forEach((r, idx) => {
      const cls = r.failed ? "failed" : r.done ? "done" : r.active ? "doing" : "pending";
      const label = r.failed ? "失败" : r.done ? "已完成" : r.active ? "进行中" : "待处理";
      let li = dom.list.children[idx];
      if (!li) {
        li = document.createElement("li");
        li.innerHTML = '<span class="tp-status"></span><span class="tp-title"></span>';
        dom.list.appendChild(li);
      }
      if (li.className !== cls) {
        li.className = cls;
        const statusEl = li.firstElementChild;
        statusEl.setAttribute("aria-label", label);
        statusEl.innerHTML = r.failed
          ? TODO_ICON_FAILED
          : r.done
            ? TODO_ICON_DONE
            : r.active
              ? TODO_ICON_ACTIVE
              : TODO_ICON_PENDING;
      }
      const titleEl = li.lastElementChild;
      if (titleEl.textContent !== r.title) {
        titleEl.textContent = r.title;
        li.title = r.title;
      }
    });
    slotEl.classList.toggle("is-collapsed", pinnedPlanCollapsed);
    dom.head.setAttribute("aria-expanded", pinnedPlanCollapsed ? "false" : "true");
    dom.toggle.textContent = pinnedPlanCollapsed ? "展开" : "收起";
    slotEl.hidden = false;
  }

  function paintPinnedPlan(steps, sid = store.herdr.selectedSessionId) {
    syncCollabModeButton(sid);
    if (sid) {
      if (steps && Array.isArray(steps) && steps.length) lastPlanStepsBySid.set(sid, steps);
      else if (steps === null) lastPlanStepsBySid.delete(sid);
    }
    const hn = sid && hypernova.state(sid);
    const sameChat = activeSubView === "chat" && sid === store.herdr.selectedSessionId;
    const ordinary = sid && aureole.state(sid);
    if (hnTopEl) {
      if (sameChat && ordinary?.goal?.trim()) {
        renderAureoleGoal(hnTopEl, ordinary, {
          busy: aureole.busy(sid) || hypernova.busy(sid) || activeStreams.has(sid),
          onClearGoal: () => aureole.setGoal(sid, ""),
          onPlan: async () => {
            const next = await aureole.setMode(sid, "plan");
            if (next?.collaboration_mode === "plan" && next?.goal?.trim() && store.herdr.selectedSessionId === sid && !controls.active(sid) && !activeStreams.has(sid)) {
              await sendChatMessage(sid, next.goal.trim());
            }
          },
        });
      } else {
        hnTopEl.hidden = true;
        hnTopEl.dataset.signature = "";
      }
    }
    const activePrompt = sameChat ? pendingUserInputs.find(p => p.session_id === sid) || null : null;
    if (userInputEl) {
      if (activePrompt) {
        renderAureoleUserInput(userInputEl, activePrompt, {
          onSubmit: (callId, answers) => api.aureoleUserInputResolve(callId, answers, false).catch(e => { controls.setNotice(sid, String(e?.message || e)); return false; }),
          onCancel: (callId) => api.aureoleUserInputResolve(callId, null, true).catch(e => controls.setNotice(sid, String(e?.message || e))),
        });
      } else {
        renderAureoleUserInput(userInputEl, null);
      }
    }
    const chatPlanEl = container.querySelector("#herdr-pinned-plan");
    if (chatPlanEl) {
      const hnPlanHost = chatPlanEl.querySelector("[data-hypernova-plan]");
      chatPlanEl.hidden = true;
      if (hnPlanHost) {
        hnPlanHost.hidden = true;
        hnPlanHost.dataset.signature = "";
      }
    }
    const overviewPlanEl = container.querySelector("#galaxia-overview-plan");
    if (overviewPlanEl) paintOverviewPlan(overviewPlanEl, sid, steps);
  }
  const promptInput = container.querySelector("#herdr-prompt-input");
  const predictionGhostEl = container.querySelector("#herdr-prediction-ghost");
  const predictionsBySession = new Map();
  const predictionReqSeq = new Map();

  function renderComposerPrediction(sid = composerSid) {
    if (!predictionGhostEl) return;
    const predSvc = getService("spark");
    const session = sid ? sessionFor(sid) : null;
    const text = sid ? predictionsBySession.get(sid) : "";
    const canShow =
      Boolean(text) &&
      Boolean(predSvc) &&
      Boolean(session && predSvc.isAgentEnabled(session.agent)) &&
      sid === composerSid &&
      !promptInput.value &&
      !promptInput.disabled &&
      !controls.active(sid);
    if (!canShow) {
      predictionGhostEl.hidden = true;
      predictionGhostEl.textContent = "";
      return;
    }
    predictionGhostEl.hidden = false;
    predictionGhostEl.innerHTML = `<span class="herdr-prediction-text">${escapeHtml(text)}</span><span class="herdr-prediction-hint"><kbd>Tab</kbd> 采纳 · <kbd>Esc</kbd> 忽略</span>`;
  }

  function clearComposerPrediction(sid = composerSid, cancelBackend = false) {
    if (!sid) return;
    predictionsBySession.delete(sid);
    predictionReqSeq.set(sid, (predictionReqSeq.get(sid) || 0) + 1);
    if (sid === composerSid) renderComposerPrediction(sid);
    if (cancelBackend) {
      void getService("spark")?.cancel?.(sid);
    }
  }

  function acceptComposerPrediction() {
    const sid = composerSid;
    const text = sid ? predictionsBySession.get(sid) : "";
    if (!sid || !text || promptInput.value) return false;
    predictionsBySession.delete(sid);
    renderComposerPrediction(sid);
    setDraft(sid, text);
    promptInput.focus();
    try {
      promptInput.setSelectionRange(text.length, text.length);
    } catch {}
    return true;
  }

  async function requestComposerPrediction(sid, session, meta) {
    const predSvc = getService("spark");
    if (!predSvc || !session || !predSvc.isAgentEnabled(session.agent)) return;
    if (queues.has(sid) || controls.active(sid) || drafts.get(sid) || (sid === composerSid && promptInput.value)) {
      void predSvc.cancel?.(sid);
      return;
    }
    const seq = (predictionReqSeq.get(sid) || 0) + 1;
    predictionReqSeq.set(sid, seq);
    const detail = (sid.startsWith("past:") ? detailsBySessionId : chatHistoryDetailBySessionId).get(sid);
    // Visible history is only for Efficient (including honest fallback).
    // Native Boost obtains the actual conversation from the worker.
    const recent = visibleMessages(sid, detail)
      .filter((m) => (m.role === "user" || m.role === "assistant") && m.text)
      .slice(-16)
      .map((m) => ({ role: m.role, content: String(m.text) }));
    const resolvedAgentSid =
      session.agent_session_id || (sid.startsWith("past:") ? sid.slice(5) : null);
    try {
      const res = await predSvc.sample({
        session_id: sid,
        agent: session.agent,
        agent_session_id: resolvedAgentSid,
        cwd: session.cwd || "",
        model: meta?.model || session.model || null,
        thinking: meta?.thinking || session.thinking || null,
        approval_mode: permissionFor(session.agent),
        recent_messages: recent,
      });
      if (predictionReqSeq.get(sid) !== seq || getService("spark") !== predSvc || !predSvc.isAgentEnabled(session.agent)) return;
      if (res?.error) {
        console.warn("[spark]", session.agent, res.error);
      }
      const text = typeof res?.prediction === "string" ? res.prediction.trim() : "";
      if (text && !controls.active(sid) && (!promptInput.value || sid !== composerSid)) {
        predictionsBySession.set(sid, text);
      } else {
        predictionsBySession.delete(sid);
      }
      if (sid === composerSid) renderComposerPrediction(sid);
    } catch (err) {
      console.warn("[spark]", session.agent, err);
      if (predictionReqSeq.get(sid) === seq) {
        predictionsBySession.delete(sid);
        if (sid === composerSid) renderComposerPrediction(sid);
      }
    }
  }

  predictionGhostEl?.addEventListener("click", () => {
    acceptComposerPrediction();
  });
  subscribeStore((topic) => {
    if (topic === "plugins" || topic === "plugin:spark") {
      if (!getService("spark")) predictionsBySession.clear();
      renderComposerPrediction(composerSid);
    }
  });
  const sendBtn = container.querySelector("#herdr-send-btn");
  function selectedLocalProject() {
    if (activeSubView.startsWith("project:")) return projectFolders.find(f => f.id === activeSubView.slice(8))?.path;
    if (activeSubView === "new_chat") return projectFolders.find(f => f.id === selectedNewChatFolderId)?.path;
    return projectForChanges(store.herdr.selectedSessionId);
  }
  const refreshBtn = container.querySelector("#herdr-refresh-btn");
  const retryBtn = container.querySelector("#herdr-retry-btn");
  const addFolderBtn = container.querySelector("#btn-sidebar-add-folder");
  const offlineCfgBtn = container.querySelector("#herdr-offline-cfg-btn");
  const composerCardEl = composerWrapEl.querySelector(".harness-composer-card");

  const detailsBySessionId = new Map();
  const transcriptInfoBySessionId = new Map();
  const transcriptRefreshing = new Map();
  const chatHistoryDetailBySessionId = new Map();
  const chatHistoryLoaded = new Set();
  let historySessions = [];
  let galaxia;
  const memberGroups = new Map();
  const memberIds = new Map();
  const memberCounts = new Map();

  function indexMembers(rows) {
    memberGroups.clear();
    memberIds.clear();
    memberCounts.clear();
    function remember(children, owner) {
      let count = children.length;
      for (const child of children) {
        if (child.session_id) memberIds.set(conversationKey(child, "past:" + child.id), owner);
        if (child.children) count += remember(child.children, owner);
      }
      return count;
    }
    for (const row of rows) {
      if (row.children?.length) memberGroups.set(conversationKey(row, "past:" + row.id), row.children);
    }
    for (const [owner, children] of memberGroups) memberCounts.set(owner, remember(children, owner));
    // Claude sidechains can reuse the root session ID.
    for (const row of rows) memberIds.delete(conversationKey(row, "past:" + row.id));
    if (memberIds.has(resumeKey)) resumeKey = memberIds.get(resumeKey);
    galaxia?.sync();
  }

  let historyLoadedAt = 0;
  const customAgentIconByType = new Map();
  const collapsedFolders = loadCollapsedFolders();
  let agentsCatalog = [];
  let activeSubView = "chat";
  let projectHubCtrl = null;
  function disposeProjectHub() {
    if (projectHubCtrl) {
      projectHubCtrl.destroy();
      projectHubCtrl = null;
    }
  }
  let projectFolders = [];
  let syncFolderPicker = null;
  let syncModelPicker = null;
  let selectedNewChatFolderId = null;
  let selectedNewChatAgent = null;
  const AGENT_FOLDER_STORAGE_KEY = "astrism.agentWorkspaceMap";
  function loadAgentFolderMap() {
    try {
      const raw = JSON.parse(localStorage.getItem(AGENT_FOLDER_STORAGE_KEY) || "{}");
      return raw && typeof raw === "object" ? raw : {};
    } catch {
      return {};
    }
  }
  function saveAgentFolderChoice(agentType, id) {
    const key = catalogKey(agentType);
    if (!key || !id) return;
    const map = loadAgentFolderMap();
    map[key] = id;
    try {
      localStorage.setItem(AGENT_FOLDER_STORAGE_KEY, JSON.stringify(map));
    } catch {}
  }
  function resolveFolderForAgent(agentType) {
    const key = catalogKey(agentType);
    if (!key) return null;
    const saved = loadAgentFolderMap()[key];
    if (saved === TEMP_CHAT_FOLDER_ID) return TEMP_CHAT_FOLDER_ID;
    if (saved && projectFolders.some((f) => f.id === saved)) return saved;
    const byDefault = projectFolders.find(
      (f) => f.default_agent_type && catalogKey(f.default_agent_type) === key,
    );
    if (byDefault) return byDefault.id;
    const recentRows = [
      ...(store.herdr.agentSessions || []),
      ...(historySessions || []),
    ]
      .filter((s) => s && catalogKey(s.agent) === key && s.cwd)
      .sort((a, b) => Number(b.updated_at || b.created_at || 0) - Number(a.updated_at || a.created_at || 0));
    for (const s of recentRows) {
      const fid = folderId(s.cwd);
      if (fid && projectFolders.some((f) => f.id === fid)) return fid;
    }
    return null;
  }
  const selectedDeckModelByAgent = new Map();
  const selectedDeckThinkingByAgent = new Map();
  const selectedDeckContextByAgent = new Map();
  let loadingDetailId = null;
  let chatPickerSig = "";
  // Local choices are independent of the snapshots returned by background polls.
  const composerChoices = new Map();

  // Keep unsent text in this view only. The same textarea serves live terminals,
  // managed chats and history, so a hidden/background selection is not its owner.
  const drafts = new Map();
  const attachments = createAttachments(container);
  const sendingTerminals = new Map();
  const activeStreams = new Map();
  const expandedGroups = new Set();
  const queueBox = container.querySelector("#herdr-queue");
  const steerBtn = container.querySelector("#herdr-steer");
  const sendIcon = sendBtn.innerHTML;
  const queues = new Map();
  const paused = new Set();
  const steering = new Set();
  const titleCache = new Map();
  const lib = createLibrary(localStorage,() => library.notify("无法保存侧栏设置，本次更改仅在当前窗口生效"));
  let sidebarPending = false;
  function scheduleSidebar() {
    if (sidebarPending) return;
    sidebarPending = true;
    queueMicrotask(() => {
      sidebarPending = false;
      renderSidebar();
    });
  }
  function titleAlias(key) {
    if (!titleCache.has(key)) titleCache.set(key, localStorage.getItem("herdr.title." + key));
    return titleCache.get(key);
  }
  function conversationKey(session, sid) {
    if (session.handoff?.conversation_id) return session.handoff.conversation_id;
    const nativeId = sid.startsWith("past:") ? session.session_id : session.agent_session_id;
    const agent = catalogKey(session.agent);
    // Pi uses the supplied --session-id verbatim. Other adapters obtain
    // their native ID from the process after startup.
    return nativeId && (agent === "pi" || !nativeId.startsWith("hub-")) ? agent + ":" + nativeId : sid;
  }
  function conversationTitle(session, sid) {
    return titleAlias(conversationKey(session, sid)) || session.title || "未命名会话";
  }
  function conversations() {
    const rows = new Map();
    const files = new Map();
    const inUse = sid => sid === store.herdr.selectedSessionId || activeStreams.has(sid) ||
      queues.has(sid) || drafts.has(sid) || attachments.has(sid);
    function add(session, sid) {
      const key = conversationKey(session, sid);
      if (sid.startsWith("past:") && session.path) {
        if (!files.has(key)) files.set(key,[]);
        files.get(key).push(session);
      }
      const title = conversationTitle(session, sid);
      if (title !== session.title) session = {...session, title};
      const old = rows.get(key);
      const updated = Number(session.updated_ms || session.updated_at) || 0;
      const time = Math.max(old?.time || 0, updated);
      const start = Number(session.created_ms || session.created_at || updated) || time;
      const created = old?.created && start ? Math.min(old.created, start) : old?.created || start;
      const path = session.path && (!old?.path || updated > old.time) ? session.path : old?.path || session.path;
      const branch = session.branch || old?.session.branch;
      // A paginated Codex thread has one file per segment. Keep its newest
      // path unless a specific segment is still open or has unsent work.
      if (old && (inUse(old.sid) || (sid.startsWith("past:") && !inUse(sid) && old.time >= updated))) {
        Object.assign(old,{time,created,path});
        if (branch && !old.session.branch) old.session = {...old.session, branch};
        return;
      }
      rows.set(key, {key,sid, session:branch ? {...session,branch} : session, source:"对话", time,created,path});
    }
    // Bound group transcripts belong in the group. Preserve a manually
    // opened history row and any separately registered conversation.
    const groupSessions = new Set();
    for (const room of store.stella.swarm_rooms || []) {
      for (const m of room.members || []) {
        if (m.agent_session_id) groupSessions.add(catalogKey(m.agent_type)+":"+m.agent_session_id);
      }
    }
    const retired = new Set(store.herdr.agentSessions.map(s => s.handoff?.previous_id).filter(Boolean));
    const linked = new Set([...retired, ...store.herdr.agentSessions.filter(s => s.handoff).map(s => s.id)]);
    for (const h of historySessions) {
      if (linked.has(h.managed_id)) continue;
      const sid="past:"+h.id;
      if (inUse(sid) || !groupSessions.has(conversationKey(h,sid))) add(h,sid);
    }
    for (const s of store.herdr.agentSessions) if (!retired.has(s.id) && !memberIds.has(conversationKey(s, s.id))) add(s, s.id);
    for (const row of rows.values()) row.sources = sessionSources(files.get(row.key) || []);
    return [...rows.values()].sort((a,b) => b.time - a.time);
  }
  const reading = r => store.activeView === "herdr" && !document.hidden && store.windowVisible &&
    activeSubView === "chat" && r.sid === store.herdr.selectedSessionId;
  function libraryRows(observe = false) {
    const rows = conversations().filter(r => !removedFolders.has(folderId(r.session.cwd)));
    if (observe) lib.observe(rows,reading);
    for (const r of rows) {
      const {session:s,sid,key} = r;
      r.folder = folderId(s.cwd);
      r.project = r.folder ? lib.names.get(r.folder) || s.cwd.split(/[\\/]/).filter(Boolean).pop() || s.cwd : "临时聊天";
      r.memberCount = memberCounts.get(key) || 0;
      r.waiting = queues.has(sid);
      r.busy = controls.active(sid) || r.waiting || galaxiaCalls(store.stella.swarm_rooms,sid).some(hiveBusy);
      r.attention = paused.has(sid) || pendingApprovals.has(sid) || pendingApprovals.has(s.session_id || s.agent_session_id);
      r.draft = drafts.has(sid) || attachments.has(sid);
      r.unread = lib.unread.has(key);
      r.archived = lib.archived.get(key) || 0;
      r.index = [s.title,r.project,s.cwd,s.agent,s.model,s.branch,s.session_id,s.agent_session_id,sid,formatSessionStamp(r.time),
        lib.sections.find(p => p.id === lib.owners.get(key))?.name].filter(Boolean).join(" ").toLowerCase();
    }
    return rows;
  }
  function openById(sid,reveal=false) {
    const row = libraryRows().find(r => r.sid === sid);
    if (row?.archived) return;
    if (row && reveal) library.beforeOpen(row);
    const ready = sid.startsWith("past:") ? selectPastSession(sid) : selectSession(sid);
    if (reveal) {
      const selectedRow = sessionListEl.querySelector(".conv-row.is-selected");
      if (selectedRow) {
        const ids = [];
        for (let el = selectedRow.closest(".folder-group"); el; el = el.parentElement.closest(".folder-group")) ids.push(el.dataset.fid);
        expandGroups(ids);
        selectedRow.scrollIntoView({block:"nearest"});
      }
    }
    return ready;
  }
  function expandGroups(ids) {
    const groups = [...sessionListEl.querySelectorAll(".folder-group.is-collapsed")].filter(g => ids.includes(g.dataset.fid));
    if (groups.length) setFoldersCollapsed(groups,false);
  }
  const controls = installHerdrControls({
    updateAction,
    container, activeStreams,
    isVisible: () => !document.hidden && store.windowVisible && store.activeView === "herdr",
    getSessions: () => [
      ...libraryRows().filter(r => !r.archived),
      ...store.herdr.sessions.filter(s => !isShellSession(s)).map(session => ({
        sid: session.id, session, source: session.is_live ? "实时终端" : "终端记录",
      })),
    ].map(row => ({...row, busy: row.busy || controls.active(row.sid) || row.session.activity === "working"})),
    select: sid => openById(sid,true),
    repaint: () => {
      scheduleSidebar();
      renderConversation();
      for (const sid of queues.keys()) drainQueue(sid);
    },
    reconnect: async sid => {
      if (sid !== store.herdr.selectedSessionId) return;
      if (subscribedSessionId === sid) subscribedSessionId = null;
      await watchTerminal(sid);
      renderConversation();
    },
  });

  function projectForChanges(sid) {
    if (!sid || sid !== store.herdr.selectedSessionId || activeSubView !== "chat") return null;
    if (sid.startsWith("chat-")) return store.herdr.agentSessions.find(s => s.id === sid)?.cwd;
    if (sid.startsWith("past:")) return historySessions.find(h => "past:" + h.id === sid)?.cwd;
    return null;
  }
  let composerSid = null;
  let newChatDraft = "";
  let creatingChat = false;
  function setDraft(sid, value) {
    if (!sid) return;
    if (drafts.has(sid) !== Boolean(value)) scheduleSidebar();
    if (value) drafts.set(sid, value);
    else drafts.delete(sid);
    if (composerSid === sid) {
      if (promptInput.value !== value) promptInput.value = value;
      controls.paint();
    }
  }

  function restoreUnsentDraft(sid, text, { notice } = {}) {
    if (!sid) return false;
    const restored = String(text ?? "").trim();
    if (!restored) return false;
    const isVisible = sid === store.herdr.selectedSessionId && activeSubView === "chat";
    const existing = (isVisible && composerSid === sid ? promptInput.value : drafts.get(sid)) || "";
    const trimmedExisting = existing.trim();
    const next = !trimmedExisting
      ? restored
      : (trimmedExisting === restored || trimmedExisting.startsWith(`${restored}\n\n`))
        ? existing
        : `${restored}\n\n${existing}`;
    if (composerSid === sid && next) clearComposerPrediction(sid, true);
    setDraft(sid, next);
    if (notice) controls.setNotice(sid, notice);
    return true;
  }

  function bindComposer(sid) {
    if (composerSid === sid) return;
    const prevSid = composerSid;
    closeSlashMenu();
    closeMentionMenu();
    composerSid = sid;
    promptInput.value = drafts.get(sid) || "";
    if (prevSid) clearComposerPrediction(prevSid, true);
    renderComposerPrediction(sid);
  }

  function composerSelection(session) {
    const choice = composerChoices.get(session.id) || session;
    return { ...modelChoice(session.agent, choice.model, choice.thinking), contextWindow: choice.contextWindow || null };
  }
  function deckSelection(agent) {
    return {
      ...modelChoice(agent, selectedDeckModelByAgent.get(agent), selectedDeckThinkingByAgent.get(agent)),
      contextWindow: selectedDeckContextByAgent.get(agent) || null,
    };
  }
  let subscribedSessionId = null;
  let agentPickerSignature = "";

  function currentAgentPickerSignature(agents) {
    return JSON.stringify([
      agents.map((a) => [a.agent_type, a.name, Boolean(a.liveGroup)]),
      getService("agentTelemetry")?.stamp,
    ]);
  }

  function resetNewChatView() {
    syncFolderPicker = null;
    syncModelPicker = null;
    agentPickerSignature = "";
  }

  function getAgentReasoningOptions(agentType, modelId = null) {
    const mid =
      modelId ||
      selectedDeckModelByAgent.get(agentType) ||
      agentDefaultModel(agentType).model ||
      "";
    const { embedded, levels } = catalogThinkingFor(agentType, mid);
    if (embedded || !levels.length) {
      return [{ value: "", label: "默认推理", sub: embedded ? "档位已含在模型内" : "跟随模型" }];
    }
    return [
      { value: "", label: "默认推理", sub: "跟随模型" },
      ...levels.map((lvl) => ({ value: lvl, label: lvl, sub: THINKING_LABELS[lvl] || "Agent" })),
    ];
  }

  let pluginHostActive = agentKeys().some((k) => Boolean(getService("agent:" + k)));

  function isAgentPluginDisabled(agentType) {
    const key = agentServiceKey(agentType);
    // An external managed Agent only becomes usable when its downloaded plugin has registered.
    if (!pluginHostActive && key === "native") return false;
    return (hooks.pluginHost?.()?.get?.("agent-" + key) || /^ext-\d+-\d+$/.test(key)) && !getService("agent:" + key);
  }

  function currentCapabilities(agent) {
    const cap = getAgentCapabilities(agent);
    if (cap) return cap;
    return pluginHostActive ? null : undefined;
  }

  function hasMagpieProviderForAgent(agentType) {
    const items = (store.magpie?.items || []).filter((it) => it && it.enabled !== false && !it.error);
    return agentMatchesMagpieProvider(agentType, items);
  }

  function getEnabledAgents() {
    const liveGroups = getUniqueLiveAgents(store.herdr.sessions.filter((s) => !isShellSession(s)));
    const liveByType = new Map(liveGroups.map((g) => [String(g.agent || "").toLowerCase(), g]));
    const byType = new Map();

    const managedOff = new Set(
      agentsCatalog
        .filter((a) => a?.enabled === false)
        .map((a) => String(a.agent_type || a.agentType || "").toLowerCase())
    );
    for (const a of agentsCatalog) {
      const type = a?.agent_type || a?.agentType;
      if (!type) continue;
      if (a?.enabled === false) continue;
      if (isAgentPluginDisabled(type)) continue;
      const liveGroup = liveByType.get(String(type).toLowerCase()) || null;
      const available = Boolean(a.available !== false);
      const magpieConnected = hasMagpieProviderForAgent(type);
      byType.set(type, {
        agent_type: type,
        name: agentDisplayName(type, agentsCatalog),
        available,
        builtin: a.transport === "builtin" || type === "native",
        magpieConnected,
        enabled: true,
        liveGroup,
      });
    }

    // Registration can finish before the next terminal/catalog poll.
    for (const a of store.config.custom_agents || []) {
      if (a.adapter && getService("agent:" + a.id) && !byType.has(a.id)) {
        byType.set(a.id, { agent_type: a.id, name: a.name, available: true, enabled: true });
      }
    }
    for (const g of liveGroups) {
      if (managedOff.has(String(g.agent || "").toLowerCase())) continue;
      if (isAgentPluginDisabled(g.agent)) continue;
      if (!Array.from(byType.keys()).some((k) => k.toLowerCase() === String(g.agent || "").toLowerCase())) {
        byType.set(g.agent, {
          agent_type: g.agent,
          name: agentDisplayName(g.agent, agentsCatalog),
          available: true,
          magpieConnected: hasMagpieProviderForAgent(g.agent),
          enabled: true,
          liveGroup: g,
        });
      }
    }

    return Array.from(byType.values()).sort((a, b) => {
      if (Boolean(a.liveGroup) !== Boolean(b.liveGroup)) {
        return a.liveGroup ? -1 : 1;
      }
      if (Boolean(a.available) !== Boolean(b.available)) {
        return a.available ? -1 : 1;
      }
      if (Boolean(a.magpieConnected) !== Boolean(b.magpieConnected)) {
        return a.magpieConnected ? -1 : 1;
      }
      return 0;
    });
  }

  offlineCfgBtn.addEventListener("click", () => hooks.openSettings?.());

  recentDirs = loadRecentDirs();

  const ctxMenu = createContextMenuController();
  function refreshLibrary() {
    sidebarSig = "";
    renderSidebar();
  }
  const forking = new Set();
  async function forkConversation(row,title) {
    if (forking.has(row.key)) return;
    forking.add(row.key);
    const current = store.herdr.selectedSessionId;
    const view = activeSubView;
    library.notify("正在创建 Codex 分支…");
    try {
      const session = await api.herdrAgentFork(row.sid,title);
      if (!session?.id || !session.agent_session_id || session.agent_session_id ===
          (row.session.agent_session_id || row.session.session_id)) throw new Error("没有收到独立的分支编号");
      registerChat(session);
      chatHistoryLoaded.delete(session.id);
      historyLoadedAt = 0;
      renderSidebar();
      if (current === store.herdr.selectedSessionId && view === activeSubView) {
        await openById(session.id,true);
        if (store.herdr.selectedSessionId === session.id) promptInput.focus();
      }
      library.notify("已创建分支 · "+title);
    } catch (err) {
      library.notify("创建分支失败 · "+String(err?.message || err));
    } finally {
      forking.delete(row.key);
    }
  }
  function visibleMessages(sid,detail) {
    const history = (detail?.turns || []).filter(t => t.role === "assistant" || t.role === "user")
      .map(t => ({role:t.role,text:t.role === "user" ? parseUserAttachments(turnText(t)).text : turnText(t)}));
    const latest = (store.herdr.logsBySession.get(sid) || []).filter(m =>
      !m._pending && (m.kind === "prompt" || m.kind === "assistant"))
      .map(m => ({role:m.kind === "prompt" ? "user" : "assistant",text:m.content}));
    return [...history,...latest].filter(m => m.text?.trim());
  }
  async function readReference({sid,session}) {
    const past = sid.startsWith("past:");
    let detail = (past ? detailsBySessionId : chatHistoryDetailBySessionId).get(sid);
    if (!detail && !store.herdr.logsBySession.get(sid)?.length) {
      const response = past ? await api.getAgentSession(session.path) : await api.getChatTranscript(sid);
      detail = response?.detail;
    }
    return visibleMessages(sid,detail);
  }
  const projectTerminal = installProjectTerminal(container,{
    targetFor: id => id.startsWith("project:") ? projectRecipients(id.slice(8)) : projectAgentTarget(id),
    notify: text => library.notify(text),
  });
  const configureLsp = root => openLspSetup(root,hooks.pluginHost()).catch(e=>library.notify(String(e?.message || e)));
  window.addEventListener("astrism:project-lsp",e=>configureLsp(e.detail.root));
  const projectLayout = installProjectLayout(container,{terminal:projectTerminal,openGit,configureLsp});
  function syncProjectTools() {
    const cwd = isProMode() && selectedLocalProject();
    const sid = store.herdr.selectedSessionId;
    const id = activeSubView==="chat" && sid?.startsWith("chat-") ? sid : "project:"+cwd;
    const mainLabel = activeSubView.startsWith("project:") ? "项目" : "会话";
    projectLayout.sync(cwd ? {id,cwd,mainLabel} : null);
  }
  const devBrowser = installDevBrowser(container);
  window.addEventListener("dev-browser-error",e=>library.notify(e.detail));
  const sideChat = installSideChat(container, {
    capture: async session => {
      const pending = activeStreams.get(session.id)?.entry;
      const partial = pending?.content?.trim();
      const snapshot = await readReference({sid:session.id, session});
      if (partial) snapshot.push({role:"assistant",text:"[进行中的回答片段] "+partial});
      return snapshot;
    },
    send: (...args) => api.aureoleSideChat(...args),
    cancel: async sid => {
      const id = "side-chat:" + sid;
      const running = (await api.runningHerdrTurns()).find(turn => turn.session_id === id);
      if (!running) throw new Error("旁聊尚未开始或已经结束");
      return api.cancelHerdrTurn(id, running.run_id);
    },
    selection: composerSelection,
    quote: quoteReference,
    copy: (button, text) => copyMessage(button, text),
  });
  function quoteReference(text) {
    const box = activeSubView === "new_chat" ? subpanelPaneEl.querySelector("#new-chat-prompt") :
      activeSubView.startsWith("galaxia:") ? subpanelPaneEl.querySelector("#galaxia-input") :
      activeSubView === "chat" && sessionFor(composerSid) ? promptInput : null;
    if (!box || box.disabled) return false;
    const excerpt = text.split(/\r?\n/).map(line => "> "+line).join("\n");
    const joiner = box.value && !box.value.endsWith("\n") ? "\n\n" : "";
    fillSlash(box,box.value+joiner+excerpt+"\n\n");
    box.setSelectionRange(box.value.length,box.value.length);
    return true;
  }
  function openParallel(row) {
    const agent = getEnabledAgents().find(a => a.agent_type === row.session.agent);
    if (agent && !newChatDraft && !attachments.has(NEW_FILES)) selectedNewChatAgent = agent.agent_type;
    openFolderChat(row.folder || TEMP_CHAT_FOLDER_ID);
    if (newChatDraft || attachments.has(NEW_FILES)) library.notify("已保留新对话里尚未发送的草稿");
  }
  function chooseEffort() {
    const area = activeSubView === "new_chat" ? subpanelPaneEl : composerWrapEl;
    const trigger = area.querySelector("[data-mtp-trigger]");
    if (!trigger || !trigger.offsetHeight) return library.notify("当前会话没有可选模型");
    if (trigger.getAttribute("aria-expanded") !== "true") trigger.click();
    area.querySelector("[data-mtp-think-val].is-active, [data-mtp-think-val]")?.focus();
  }
  const library = installLibrary({
    lib,container,ctxMenu,rows:libraryRows,folders:() => projectFolders,
    selected:() => activeSubView === "chat" ? store.herdr.selectedSessionId : null,
    isVisible:() => store.activeView === "herdr" && !document.hidden,
    open:openById,refresh:refreshLibrary,rename:renameConversation,remove:removeConversation,
    onArchive:() => {
      store.herdr.selectedSessionId = null;
      switchSubView("new_chat");
    },
    openNew:id => id === undefined ? openCurrentFolderChat() : openFolderChat(id || TEMP_CHAT_FOLDER_ID),
    addFolder:() => openAddFolderModal(),currentPath:selectedLocalProject,openLogic,openGit,controls,expand:expandGroups,
    settings:() => hooks.openSettings?.(),effort:chooseEffort,fork:forkConversation,
    reference:{read:readReference,quote:quoteReference,openNew:openParallel},
  });
  const sideBrowser = installSideBrowser(container, {
    ctxMenu,
    getPlusItems: () => library.overflowItems(),
  });
  container.querySelector("#side-browser-toggle")?.addEventListener("click", () => sideBrowser?.toggle());
  composerCardEl.addEventListener("attachment-change",scheduleSidebar);

  function observeComposerFit(footEl) {
    if (!footEl || typeof ResizeObserver === "undefined") return;
    let raf = 0;
    let lastWidth = -1;
    let lastChildCount = -1;
    const measure = () => {
      raf = 0;
      const w = footEl.clientWidth;
      if (!w) return;
      const left = footEl.querySelector(".composer-foot-left");
      const right = footEl.querySelector(".composer-foot-right");
      if (!left || !right) return;
      const childCount = left.childElementCount + right.childElementCount;
      const fits = () => {
        if (footEl.scrollWidth > footEl.clientWidth + 1) return false;
        if (left.scrollWidth > left.clientWidth + 1) return false;
        const rRect = right.getBoundingClientRect();
        for (const child of left.children) {
          if (child.hidden || !child.offsetParent) continue;
          if (child.getBoundingClientRect().right > rRect.left - 4) return false;
        }
        return true;
      };
      if (w === lastWidth && childCount === lastChildCount && fits()) return;
      lastWidth = w;
      lastChildCount = childCount;
      let chosen = "4";
      for (let lvl = 0; lvl <= 4; lvl++) {
        footEl.dataset.fit = String(lvl);
        if (fits()) { chosen = String(lvl); break; }
      }
      if (footEl.dataset.fit !== chosen) footEl.dataset.fit = chosen;
    };
    const schedule = () => {
      if (!raf) raf = requestAnimationFrame(measure);
    };
    const ro = new ResizeObserver(schedule);
    ro.observe(footEl);
    if (typeof MutationObserver !== "undefined") {
      const mo = new MutationObserver(schedule);
      mo.observe(footEl, { childList: true, subtree: true, attributes: true, attributeFilter: ["hidden", "class"] });
    }
    schedule();
  }
  observeComposerFit(container.querySelector("#chat-composer-foot"));

  function renderTelemetryCapsule(host,agent,model) {
    if (!host) return;
    const ctxHost = host.previousElementSibling?.classList?.contains("composer-context-wrap")
      ? host.previousElementSibling
      : null;
    if (ctxHost) {
      const isNewChat = ctxHost.id === "new-chat-context-ring";
      const sid = isNewChat ? "" : store.herdr.selectedSessionId;
      const logs = sid ? (store.herdr.logsBySession.get(sid) || []) : [];
      const history = sid?.startsWith("past:") ? detailsBySessionId : chatHistoryDetailBySessionId;
      const detail = sid ? history.get(sid) : null;
      try { renderContextRing(ctxHost, { agent, model, logs, detail }); } catch (e) { console.warn(e); }
    }
    const slot=getService("agentTelemetry");
    if (!slot) return host.replaceChildren();
    try {slot.render(host,agent,model);} catch (e) {host.replaceChildren();console.warn(e);}
  }

  function renderQuotaDock() {
    const host=container.querySelector("#sidebar-quota-dock");
    if (!host) return;
    const slot=getService("agentTelemetry");
    if (!slot?.renderDock) { host.hidden=true; return host.replaceChildren(); }
    try {slot.renderDock(host);} catch (e) {host.hidden=true;host.replaceChildren();console.warn(e);}
  }
  renderQuotaDock();

  const isGalaxiaPluginActive = () => Boolean(getService("galaxia"));
  const canShowGalaxiaTopbar = () => Boolean(getService("galaxia")?.showTopbarButton?.());
  const canUseGalaxiaSlash = () => Boolean(getService("galaxia")?.enableSlashCommand?.());
  const isStellaPluginActive = () => Boolean(getService("stella"));
  const canShowStellaSidebar = () => Boolean(getService("stella")?.showSidebarCard?.());
  const isSwarmRoomsPluginActive = () => Boolean(getService("swarm-rooms"));
  const canShowSwarmRoomsSidebar = () => Boolean(getService("swarm-rooms")?.showSidebarList?.());
  function syncStellaAndRoomsPluginUi() {
    renderOrchestratorSidebar();
    if (activeSubView === "chief" && !isStellaPluginActive()) {
      switchSubView("chat");
    }
    if (activeSubView.startsWith("galaxia:") && !isSwarmRoomsPluginActive()) {
      const rid = activeSubView.slice("galaxia:".length);
      const room = roomById(rid);
      if (!room?.hive) switchSubView("chat");
    }
  }
  function syncLumenTopbarUi() {
    const lumenBtn = container.querySelector("#lumen-session-btn");
    if (!lumenBtn) return;
    const isChat = activeSubView === "chat";
    const hasSid = Boolean(store.herdr.selectedSessionId);
    lumenBtn.hidden = !isChat || !hasSid || !Boolean(getService("lumen"));
  }
  function syncGalaxiaPluginUi() {
    const isProjectHub = activeSubView.startsWith("project:");
    const galaxiaOpenBtn = container.querySelector("#galaxia-open");
    if (galaxiaOpenBtn) galaxiaOpenBtn.hidden = activeSubView.startsWith("galaxia:") || isProjectHub || !canShowGalaxiaTopbar();
    syncLumenTopbarUi();
    if (activeSubView.startsWith("galaxia:") || isProjectHub || !isGalaxiaPluginActive()) galaxia?.close({ restore: false });
    else galaxia?.sync();
  }

  let serviceSet="";
  const currentIrisSig = () => {
    const iris = getService("iris");
    return iris ? `${Boolean(iris.isChatEnabled?.())}|${iris.getTier?.() || "standard"}` : "off";
  };
  let irisStateSig = currentIrisSig();
  subscribeStore((topic) => {
    if (topic === "stella") {
      scheduleSidebar();
    }
    if (topic === "agent-catalog") void refresh();
    if (topic === "native-models") {
      if (activeSubView === "new_chat" && catalogKey(selectedNewChatAgent) === "native") syncModelPicker?.();
      if (activeSubView === "chat" && catalogKey(sessionFor(store.herdr.selectedSessionId)?.agent) === "native") {
        renderConversation();
      }
    }
    if (topic === "plugins" || topic === "plugin:galaxia") {
      syncGalaxiaPluginUi();
    }
    if (topic === "plugins" || topic === "plugin:stella" || topic === "plugin:swarm-rooms") {
      syncStellaAndRoomsPluginUi();
    }
    if (topic === "plugins" || topic === "plugin:lumen") {
      syncLumenTopbarUi();
    }
    if (topic === "plugins" || topic === "plugin:iris") {
      const nextSig = currentIrisSig();
      if (nextSig !== irisStateSig) {
        irisStateSig = nextSig;
        if (activeSubView === "chat") {
          feed = null;
          renderConversation();
        }
      }
    }
    if (topic === "plugins" || String(topic).startsWith("plugin:agent:")) {
      pluginHostActive = true;
      controls.paint();
      if (activeSubView === "new_chat") {
        const nextAgents = getEnabledAgents();
        if (agentPickerSignature !== currentAgentPickerSignature(nextAgents)) {
          renderSubpanel("new_chat");
        } else {
          syncModelPicker?.();
        }
      } else if (activeSubView === "chat") {
        chatPickerSig = "";
        const id = store.herdr.selectedSessionId;
        const past = historySessions.find((h) => `past:${h.id}` === id);
        const cur = past ? { id, agent: past.agent, model: detailsBySessionId.get(id)?.model || past.model }
          : store.herdr.agentSessions.find((s) => s.id === id);
        if (cur) mountChatComposerPickers(cur);
      } else if (activeSubView.startsWith("galaxia:")) {
        const fields = [...subpanelPaneEl.querySelectorAll("textarea,input")].map((e) => [e.id, e.name, e.value, e.checked]);
        renderSubpanel(activeSubView);
        subpanelPaneEl.querySelectorAll("textarea,input").forEach((e, i) => {
          const f = fields[i];
          if (f && f[0] === e.id && f[1] === e.name) {
            e.value = f[2];
            e.checked = f[3];
          }
        });
      }
    }
    if (topic==="plugins") {
      const next=[!!getService("modelGateway"),!!getService("downloads")].join();
      if (serviceSet!==next && activeSubView==="chief") {
        // A plugin can change while this view is in the background. Keep all
        // draft text including the document drawer and the in-progress plan.
        const fields=[...subpanelPaneEl.querySelectorAll("textarea,input")].map(e=>[e.id,e.name,e.value,e.checked]);
        renderSubpanel("chief");
        subpanelPaneEl.querySelectorAll("textarea,input").forEach((e,i)=>{
          const f=fields[i];
          if (f && f[0]===e.id && f[1]===e.name) {e.value=f[2];e.checked=f[3];}
        });
      }
      serviceSet=next;
    }
    if (topic === "plugins" || topic === "plugin:agentTelemetry" || topic === "all") {
      renderQuotaDock();
      if (activeSubView === "chat") {
        const id = store.herdr.selectedSessionId;
        const past = historySessions.find((h) => `past:${h.id}` === id);
        const cur = past ? { id, agent: past.agent, model: detailsBySessionId.get(id)?.model || past.model }
          : store.herdr.agentSessions.find((s) => s.id === id) || store.herdr.sessions.find((s) => s.id === id);
        renderTelemetryCapsule(container.querySelector("#chat-telemetry-capsule"), cur?.agent, cur && composerSelection(cur).model);
      } else if (activeSubView === "new_chat") {
        renderTelemetryCapsule(container.querySelector("#new-chat-telemetry-capsule"), selectedNewChatAgent, deckSelection(selectedNewChatAgent).model);
      }
    }
  });

  function syncNewChatHeaderAndNav() {
    if (activeSubView !== "new_chat") return;
    const isTemp = selectedNewChatFolderId === TEMP_CHAT_FOLDER_ID;
    const curNavId = isTemp ? "temp_chat" : "new_chat";
    for (const btn of navListEl.querySelectorAll(".harness-nav-item")) {
      btn.classList.toggle("is-active", btn.dataset.subview === curNavId);
    }
    const f = isTemp ? null : projectFolders.find((x) => x.id === selectedNewChatFolderId);
    activeTitleEl.textContent = isTemp ? "临时聊天" : f ? f.name : "选择文件夹";
  }

  function updateSwitchTerminalBtn({ sid, chatSession, pastEntry, termSession } = {}) {
    if (!switchTerminalBtn) return;
    if (activeSubView !== "chat" || !sid || (!chatSession && !pastEntry && !termSession)) {
      switchTerminalBtn.hidden = true;
      switchTerminalBtn.disabled = true;
      switchTerminalBtn.dataset.targetKind = "";
      switchTerminalBtn.dataset.targetId = "";
      return;
    }
    if ((chatSession || pastEntry)?.agent === "native") {
      switchTerminalBtn.hidden = true;
      switchTerminalBtn.disabled = true;
      switchTerminalBtn.dataset.targetKind = "";
      switchTerminalBtn.dataset.targetId = "";
      return;
    }
    switchTerminalBtn.hidden = false;
    if (termSession) {
      const live = Boolean(termSession.is_live);
      switchTerminalBtn.disabled = !live;
      switchTerminalBtn.dataset.targetKind = live ? "terminal" : "";
      switchTerminalBtn.dataset.targetId = live ? termSession.id : "";
      switchTerminalBtn.title = live ? "切回真实终端 (hc attach)" : "终端已结束，无法切回实时终端";
      return;
    }
    const target = chatSession || pastEntry;
    const hasCwd = Boolean(String(target?.cwd || "").trim());
    switchTerminalBtn.disabled = !hasCwd;
    switchTerminalBtn.dataset.targetKind = hasCwd ? "agent" : "";
    switchTerminalBtn.dataset.targetId = hasCwd ? sid : "";
    switchTerminalBtn.title = hasCwd
      ? `在真实终端打开 ${agentDisplayName(target.agent, agentsCatalog)} 会话`
      : "当前会话缺少工作目录，无法切换终端";
  }

  switchTerminalBtn?.addEventListener("click", async () => {
    const kind = switchTerminalBtn.dataset.targetKind;
    const sid = store.herdr.selectedSessionId;
    if (!kind || !sid || switchTerminalBtn.disabled) return;
    switchTerminalBtn.disabled = true;
    try {
      if (kind === "terminal") {
        await api.openHerdrNative(sid);
        controls.setNotice(sid, "已请求打开真实终端窗口");
      } else if (kind === "agent") {
        const chatSession = store.herdr.agentSessions.find((s) => s.id === sid);
        const pastEntry = !chatSession && sid.startsWith("past:") ? historySessions.find((h) => `past:${h.id}` === sid) : null;
        const source = chatSession || (pastEntry && {
          id: sid,
          agent: pastEntry.agent,
          cwd: pastEntry.cwd,
          agent_session_id: pastEntry.session_id || pastEntry.agent_session_id || null,
          model: detailsBySessionId.get(sid)?.model || pastEntry.model || null,
          thinking: pastEntry.thinking || null,
          title: conversationTitle(pastEntry, sid),
          created_ms: pastEntry.created_at || 0,
          updated_ms: pastEntry.updated_at || 0,
        });
        if (!source?.cwd) throw new Error("当前会话缺少工作目录");
        if (source.agent === "native") throw new Error("Aureole 无需外部终端");
        await api.herdrOpenAgentNative(source);
        controls.setNotice(sid, "已在真实终端启动会话");
      }
    } catch (err) {
      controls.setNotice(sid, "切回终端失败：" + String(err?.message || err));
    } finally {
      updateSwitchTerminalBtn({
        sid: store.herdr.selectedSessionId,
        chatSession: store.herdr.agentSessions.find((s) => s.id === store.herdr.selectedSessionId),
        pastEntry: store.herdr.selectedSessionId?.startsWith("past:") ? historySessions.find((h) => `past:${h.id}` === store.herdr.selectedSessionId) : null,
        termSession: store.herdr.sessions.find((s) => s.id === store.herdr.selectedSessionId),
      });
    }
  });

  const agentPane = document.createElement("div");
  agentPane.className = "agent-workspace";
  const workspaceTools = initAgentWorkspace(agentPane, openProject, () => switchSubView("chat"), projectRecipients);
  const workspaceButtons = container.querySelectorAll("[data-workspace]");
  for (const button of workspaceButtons) {
    button.onclick = () => switchSubView(button.dataset.workspace);
  }
  let workspaceProject;
  const isDeveloperView = name => name === "trees" || name === "hooks";
  window.addEventListener("astrism:ui-prefs", () => {
    syncProjectTools();
    if (!isProMode() && isDeveloperView(activeSubView)) {
      switchSubView(store.herdr.selectedSessionId ? "chat" : "new_chat");
    }
  });
  function switchSubView(viewName, explicitProject = "") {
    if (!isProMode() && isDeveloperView(viewName)) return;
    const returning = activeSubView === "chief" && viewName !== "chief"
      ? activeTitleEl.querySelector(".chief-title-avatar")?.getBoundingClientRect() : null;
    if (isDeveloperView(viewName)) {
      if (explicitProject) workspaceProject = explicitProject;
      else if (!isDeveloperView(activeSubView)) workspaceProject = selectedLocalProject();
    }
    workspaceTools.hide();
    for (const button of workspaceButtons) {
      button.setAttribute("aria-pressed", String(button.dataset.workspace === viewName));
    }
    closeSlashMenu();
    closeMentionMenu();
    resetNewChatView();
    if (viewName === "temp_chat") {
      selectedNewChatFolderId = TEMP_CHAT_FOLDER_ID;
    }
    const effectiveView = viewName === "temp_chat" ? "new_chat" : viewName;
    disposeProjectHub();
    activeSubView = effectiveView;
    if (effectiveView !== "chat") {sideChat.sync(null);devBrowser.sync(null);}
    syncProjectTools();
    library.topState();
    const isChat = effectiveView === "chat";
    const isChief = effectiveView === "chief";
    const isProjectHub = effectiveView.startsWith("project:");
    if (isProjectHub || effectiveView==="new_chat") projectLayout.showMain();
    const isOrch = isChief || effectiveView.startsWith("galaxia:");
    chatPaneEl.classList.toggle("is-hidden", !isChat);
    composerWrapEl.classList.toggle("is-hidden", !isChat);
    subpanelPaneEl.classList.toggle("is-hidden", isChat);
    subpanelPaneEl.classList.toggle("is-orch-mode", isOrch || isProjectHub);
    const animateSidebar = (activeSubView === "chief") !== (viewName === "chief")
      && !matchMedia("(prefers-reduced-motion: reduce)").matches;
    const siblings = animateSidebar
      ? [...chiefCardEl.parentElement.children].filter(el => el !== chiefCardEl && el.offsetHeight)
      : [];
    const tops = siblings.map(el => el.getBoundingClientRect().top);
    chiefCardEl.classList.toggle("is-active", isChief);
    if (animateSidebar) {
      siblings.forEach((el, i) => {
        const delta = tops[i] - el.getBoundingClientRect().top;
        if (delta) el.animate([{translate: `0 ${delta}px`}, {translate: "0 0"}],
          {duration: 360, easing: "cubic-bezier(.2,.75,.25,1)"});
      });
    }
    if (!isProjectHub) {
      for (const el of sessionListEl.querySelectorAll(".folder-header.is-selected")) {
        el.classList.remove("is-selected");
        el.querySelector("[data-open-project]")?.removeAttribute("aria-current");
      }
    }
    const galaxiaOpenBtn = container.querySelector("#galaxia-open");
    const chiefDrawerBtn = container.querySelector("#chief-drawer-open");
    if (galaxiaOpenBtn) galaxiaOpenBtn.hidden = (isOrch && !isChief) || isProjectHub || !canShowGalaxiaTopbar();
    if (chiefDrawerBtn) chiefDrawerBtn.hidden = !isChief;
    syncLumenTopbarUi();
    if ((isOrch && !isChief) || isProjectHub || !isGalaxiaPluginActive()) galaxia?.close({ restore: false });
    if (isProjectHub) closeLumenPopover({ restoreFocus: false });

    if (!isChat) {
      controls.hide();
      setApprovalSession(null);
      wsTagEl.style.display = "none";
      activeAgentEl.style.display = "none";
      updateSwitchTerminalBtn();
      if (effectiveView === "new_chat") {
        syncNewChatHeaderAndNav();
      } else if (effectiveView === "chief") {
        for (const btn of navListEl.querySelectorAll(".harness-nav-item")) {
          btn.classList.remove("is-active");
        }
        showChiefTitle();
      } else if (effectiveView.startsWith("galaxia:")) {
        for (const btn of navListEl.querySelectorAll(".harness-nav-item")) {
          btn.classList.remove("is-active");
        }
        const rid = effectiveView.slice(8);
        const rm = (store.stella.swarm_rooms || []).find((r) => r.id === rid);
        activeTitleEl.textContent = rm?.title || "群聊";
      } else if (isProjectHub) {
        for (const btn of navListEl.querySelectorAll(".harness-nav-item")) {
          btn.classList.remove("is-active");
        }
        const pid = effectiveView.slice(8);
        const folder = projectFolders.find((f) => f.id === pid);
        activeTitleEl.textContent = folder?.name || "项目工作区";
      } else {
        for (const btn of navListEl.querySelectorAll(".harness-nav-item")) {
          btn.classList.toggle("is-active", btn.dataset.subview === effectiveView);
        }
        const navDef = NAV_ITEMS.find((n) => n.id === effectiveView);
        activeTitleEl.textContent = ({trees:"Git 工作树",hooks:"Agent Hooks"})[effectiveView] || navDef?.sub || navDef?.label || "";
      }
      renderSubpanel(effectiveView);
      if ((!isOrch || isChief) && !isProjectHub && isGalaxiaPluginActive()) galaxia?.sync();
    } else {
      for (const btn of navListEl.querySelectorAll(".harness-nav-item")) {
        btn.classList.toggle("is-active", btn.dataset.subview === "chat");
      }
      renderConversation();
    }
    if (returning) {
      subpanelPaneEl.__chiefResize?.disconnect();
      flyStellaAvatar(returning, chiefAvatarEl);
    }
  }

  function renderLiveConnections() {
    const liveItems = [];
    const seenIds = new Set();
    for (const s of store.herdr.sessions.filter((x) => !isShellSession(x))) {
      if (!s?.id || seenIds.has(s.id)) continue;
      seenIds.add(s.id);
      liveItems.push(s);
    }
    for (const sid of activeStreams.keys()) {
      if (!sid || seenIds.has(sid)) continue;
      const sess = sessionFor(sid);
      if (!sess?.agent) continue;
      seenIds.add(sid);
      liveItems.push({ id: sid, agent: sess.agent, status: "working", is_live: true });
    }
    for (const s of store.herdr.agentSessions || []) {
      if (!s?.id || seenIds.has(s.id) || !s.agent) continue;
      if (controls.active(s.id) || ["running", "working", "prompting", "busy"].includes(String(s.status || "").toLowerCase())) {
        seenIds.add(s.id);
        liveItems.push({ id: s.id, agent: s.agent, status: "working", is_live: true });
      }
    }
    for (const r of store.stella?.swarm_rooms || []) {
      for (const m of r.members || []) {
        if (m.status !== "working" || !m.agent_type) continue;
        const sid = `galaxia:${r.id}`;
        const key = `${sid}:${m.effective_id || m.id || m.agent_type}`;
        if (seenIds.has(key)) continue;
        seenIds.add(key);
        liveItems.push({ id: sid, agent: m.agent_type, status: "working", is_live: true });
      }
    }
    const groups = getUniqueLiveAgents(liveItems);
    if (!groups.length) {
      liveConnsStripEl.classList.add("is-hidden");
      liveConnsStripEl.innerHTML = "";
      return;
    }
    liveConnsStripEl.classList.remove("is-hidden");
    liveConnsStripEl.innerHTML = `
      <span class="live-conns-label">活跃</span>
      ${groups
        .map((g) => {
          const primary = g.connections[0];
          const selected =
            (activeSubView === "chat" &&
              g.connections.some((c) => c.id === store.herdr.selectedSessionId)) ||
            g.connections.some((c) => c.id === activeSubView)
              ? "is-selected"
              : "";
          const countBadge =
            g.connections.length > 1
              ? `<span class="live-conn-count">${g.connections.length}</span>`
              : "";
          return `
            <button class="live-conn-chip ${selected}" data-sid="${escapeHtml(primary.id)}" title="${escapeHtml(`${agentDisplayName(g.agent, agentsCatalog)} · ${g.connections.length} 个活跃会话`)}">
              ${agentSvg(g.agent, customAgentIconByType)}
              ${countBadge}
              <span class="live-conn-dot ${g.hasPrompting ? "is-prompting" : ""}"></span>
            </button>
          `;
        })
        .join("")}
    `;
  }

  function buildUiRenderBlock({ title, spec, markup, html }) {
    const parts = [];
    const cleanTitle = String(title || "").trim();
    const hasMarkupStr = typeof markup === "string" && markup.trim().length > 0;
    const hasSpec = spec != null && (typeof spec === "object" || (typeof spec === "string" && spec.trim().length > 0));
    const hasHtml = typeof html === "string" && html.trim().length > 0;
    if (!hasMarkupStr && !hasSpec && !hasHtml) return "";
    if (hasMarkupStr) {
      const body = markup.trim();
      if (cleanTitle && !/\btitle\s*=/.test(body)) {
        parts.push(`**${cleanTitle}**\n\n${body}`);
      } else {
        parts.push(body);
      }
    }
    if (hasSpec) {
      const json = typeof spec === "string" ? spec.trim() : JSON.stringify(spec, null, 2);
      const safeJson = json.replace(/```/g, "`\u200b``");
      const heading = cleanTitle && !hasMarkupStr ? `**${cleanTitle}**\n\n` : "";
      parts.push(`${heading}\`\`\`ui-spec\n${safeJson}\n\`\`\``);
    }
    if (hasHtml && !hasMarkupStr && !hasSpec) {
      const safeHtml = html.trim().replace(/```/g, "`\u200b``");
      const heading = cleanTitle ? `**${cleanTitle}**\n\n` : "";
      parts.push(`${heading}\`\`\`iris-boost\n${safeHtml}\n\`\`\``);
    }
    return parts.join("\n\n");
  }

  let irisHydrateAbort = null;
  function resetIrisHydrateAbort() {
    irisHydrateAbort?.abort();
    irisHydrateAbort = new AbortController();
    return irisHydrateAbort.signal;
  }

  function dispatchIrisPrompt(sid, prompt, { requireConfirm = false } = {}) {
    const targetSid = sid || composerSid || store.herdr.selectedSessionId;
    if (!targetSid || !prompt) return;
    const canSendNow = !requireConfirm && Boolean(sessionFor(targetSid)) && !controls.active(targetSid);
    if (canSendNow) {
      void sendChatMessage(targetSid, prompt);
    } else if (promptInput && !promptInput.disabled) {
      const existing = promptInput.value.trim();
      const nextVal = existing ? `${existing}\n${prompt}` : prompt;
      promptInput.value = nextVal;
      drafts.set(composerSid || targetSid, nextVal);
      promptInput.focus();
      controls.setNotice(
        composerSid || targetSid,
        requireConfirm
          ? "已将 Iris Boost 交互内容填入输入框，请确认后发送"
          : "当前会话忙或只读，已将 Iris 交互内容填入输入框"
      );
    }
  }

  function makeIrisHydrateOptions(sid) {
    return {
      sessionId: sid || "",
      signal: irisHydrateAbort?.signal,
      onSwitchTier: async (nextTier) => {
        const iris = getService("iris");
        if (!iris?.setTier) return;
        await iris.setTier(nextTier);
        feed = null;
        renderConversation();
      },
      onAction: (info, snapshot) => {
        if (!info) return;
        if (info.source === "boost") {
          const payloadStr = info.payload != null ? JSON.stringify(info.payload) : "";
          const clipped = payloadStr.length > 800 ? payloadStr.slice(0, 800) + "…" : payloadStr;
          const msg = `[Iris Boost · ${info.widgetId || "widget"}] 动作 ${info.action}${clipped ? `：${clipped}` : ""}`;
          // Never auto-dispatch prompts from untrusted Boost iframe scripts without user confirmation.
          dispatchIrisPrompt(info.sessionId || sid, msg, { requireConfirm: true });
          return;
        }
        if (info.dispatch) {
          if (info.action === "submit") {
            const vals = JSON.stringify(info.values || snapshot || {});
            const msg = `[Iris 表单 · ${info.target || "form"}] ${vals}`;
            dispatchIrisPrompt(info.sessionId || sid, msg);
          } else {
            const detail = info.value ? `：${info.value}` : "";
            const msg = `[Iris 交互 · ${info.label || info.target || info.action}]${detail}`;
            dispatchIrisPrompt(info.sessionId || sid, msg);
          }
        }
      },
    };
  }

  function resolveUiRenderSessionId(rawSid) {
    const sid = String(rawSid || "").trim();
    if (!sid) return "";
    if (sid.startsWith("chat-") || sid.startsWith("past:")) return sid;
    const chat = store.herdr.agentSessions.find((s) => s.id === sid || s.agent_session_id === sid);
    if (chat) return chat.id;
    const past = historySessions.find((h) => "past:" + h.id === sid || h.id === sid || h.session_id === sid);
    if (past) return "past:" + past.id;
    const term = store.herdr.sessions.find((s) => s.id === sid);
    if (term) return term.id;
    return sid;
  }

  function upsertUiWidgetPart(parts, widgetPart) {
    const list = Array.isArray(parts) ? parts : [];
    const idx = widgetPart.id ? list.findIndex((p) => p.kind === "ui_widget" && p.id === widgetPart.id) : -1;
    if (idx >= 0) {
      const prev = list[idx];
      if (prev.content === widgetPart.content && prev.html === widgetPart.html &&
          prev.title === widgetPart.title && prev.tier === widgetPart.tier) return list;
      return list.with(idx, widgetPart);
    }
    return [...list, widgetPart];
  }

  function mergeHiveRoomsSnapshot(rooms) {
    if (!Array.isArray(rooms)) return;
    const priorHive = new Map((store.stella.swarm_rooms || []).filter((r) => r.hive).map((r) => [r.id, r]));
    store.stella.swarm_rooms = rooms.map((r) => {
      const old = priorHive.get(r.id);
      if (!old) return r;
      const oldTime = Number(old.updated_at_ms || 0);
      const nextTime = Number(r.updated_at_ms || 0);
      if (nextTime > oldTime) return r;
      return (old.messages || []).length > (r.messages || []).length ? old : r;
    });
  }

  function applyStellaSnapshot(next, {syncPanel = true} = {}) {
    if (!next) return;
    applyStellaStateSnapshot(next, { mergeRooms: mergeHiveRoomsSnapshot, notify: false });
    store.stella.online = true;
    store.stella.error = "";
    if (syncPanel) galaxia?.sync();
  }

  function regularGalaxiaRooms() {
    return (store.stella.swarm_rooms || []).filter((r) => r && !r.hive);
  }

  function roomFolderId(room, folderIdSet) {
    const fid = folderId(room?.project_dir);
    return fid && folderIdSet.has(fid) ? fid : null;
  }

  function renderGalaxiaRoomRow(r, { projectBound = false } = {}) {
    const rid = String(r.id || "");
    const active = activeSubView === `galaxia:${rid}` ? "is-active" : "";
    const workingCount = (r.members || []).filter((m) => m.status === "working").length;
    const avatars = (r.members || [])
      .slice(0, 4)
      .map(
        (m) =>
          `<span class="galaxia-mini-ava ${m.status === "working" ? "is-working" : ""}">${m.avatar ? `<img class="galaxia-avatar-img" src="${escapeHtml(m.avatar)}" alt="" />` : agentSvg(m.agent_type, customAgentIconByType)}</span>`
      )
      .join("");
    const tip = projectBound
      ? `${r.title} · 项目统筹群聊${r.goal ? ` — ${r.goal}` : ""}`
      : r.title;
    return `
      <div class="galaxia-room-row ${projectBound ? "is-project-bound " : ""}${active}" data-galaxia-room="${escapeHtml(rid)}" title="${escapeHtml(tip)}">
        <div class="galaxia-room-main">
          <div class="galaxia-room-avatars">${avatars}</div>
          <span class="galaxia-room-title">${escapeHtml(r.title)}</span>
          ${projectBound ? `<span class="galaxia-room-kind" title="项目统筹群聊">群聊</span>` : ""}
        </div>
        <span class="galaxia-room-meta">
          ${r.hive ? `<span class="conv-age">${hiveProgress(r)}</span>` : workingCount > 0 ? `<span class="galaxia-working-dot"></span>` : `<span class="conv-age">${(r.messages || []).length}</span>`}
          <button class="icon-mini-btn galaxia-room-del" type="button" data-galaxia-del="${escapeHtml(rid)}" ${hiveBusy(r) ? "disabled" : ""} title="${hiveBusy(r) ? "Galaxia 协作运行中" : "删除群聊"}">×</button>
        </span>
      </div>
    `;
  }

  function renderOrchestratorSidebar() {
    if (!chiefCardEl || !galaxiaListEl) return;
    const showChief = canShowStellaSidebar();
    chiefCardEl.hidden = !showChief;
    const chiefName = store.stella.chief_name || "Stella";
    const chiefAvatar = chiefAvatarUrl(store.stella.chief_avatar);
    if (chiefAvatarEl && (chiefAvatarEl.getAttribute("src") || "") !== chiefAvatar) {
      if (chiefAvatar) chiefAvatarEl.src = chiefAvatar;
      else chiefAvatarEl.removeAttribute("src");
    }
    if (activeSubView === "chief") showChiefTitle();
    if (chiefNameEl) chiefNameEl.textContent = chiefName;
    if (chiefStatusEl) {
      chiefStatusEl.textContent = store.stella.thinking ? "思考中" : "就绪";
      chiefStatusEl.classList.toggle("is-busy", Boolean(store.stella.thinking));
    }
    if (chiefSubEl) {
      chiefSubEl.textContent = `${(store.stella.memories || []).length} 记忆 · ${(store.stella.missions || []).length} 任务`;
    }
    chiefCardEl.classList.toggle("is-active", activeSubView === "chief");
    chiefCardEl.classList.toggle("is-busy", Boolean(store.stella.thinking));

    const showRooms = canShowSwarmRoomsSidebar();
    const folderIdSet = new Set(projectFolders.map((f) => f.id));
    const rooms = showRooms ? regularGalaxiaRooms().filter((r) => !roomFolderId(r, folderIdSet)) : [];
    const galaxiaSecEl = container.querySelector("#hub-galaxia-section");
    if (galaxiaSecEl) {
      galaxiaSecEl.classList.toggle("is-empty", rooms.length === 0);
      galaxiaSecEl.hidden = !showRooms || rooms.length === 0;
    }
    if (newGalaxiaBtn) newGalaxiaBtn.hidden = !isSwarmRoomsPluginActive();
    galaxiaListEl.innerHTML = rooms.length
      ? rooms.map((r) => renderGalaxiaRoomRow(r)).join("")
      : "";
  }

  const toggleFoldersBtn = container.querySelector("#btn-toggle-folders");

  function folderBlock({ id, label, icon, title = label, path = "", parent = "", action = "", rows, project=false, section=false }) {
    const collapsed = collapsedFolders.has(id);
    const selected = project && activeSubView === `project:${id}`;
    return `<div class="folder-group${collapsed ? " is-collapsed" : ""}${section ? " library-section" : ""}" data-fid="${escapeHtml(id)}" ${project ? `data-library-key="${escapeHtml(id)}"` : ""}>
      <div class="folder-header${selected ? " is-selected" : ""}"${project ? ' draggable="true"' : ""}>
        ${project ? `<button type="button" class="folder-chevron-btn" data-toggle-folder="${escapeHtml(id)}"
                aria-expanded="${!collapsed}" aria-label="${collapsed ? "展开" : "收起"} ${escapeHtml(label)}" title="${collapsed ? "展开对话列表" : "收起对话列表"}">
          <svg class="folder-chevron" aria-hidden="true" width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m6 4 4 4-4 4"/></svg>
        </button>
        <button type="button" class="folder-open-btn" data-open-project="${escapeHtml(id)}" data-project-path="${escapeHtml(path || title)}" data-project-name="${escapeHtml(label)}" ${selected ? 'aria-current="true"' : ""} title="${escapeHtml(title)}">
          ${icon}
          <span class="folder-name">${escapeHtml(label)}</span>
          ${parent ? `<span class="folder-parent">${escapeHtml(parent)}</span>` : ""}
        </button>` : `<button type="button" class="folder-toggle" data-toggle-folder="${escapeHtml(id)}"
                aria-expanded="${!collapsed}" title="${escapeHtml(title)}">
          <svg class="folder-chevron" aria-hidden="true" width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m6 4 4 4-4 4"/></svg>
          ${icon}
          <span class="folder-name">${escapeHtml(label)}</span>
          ${parent ? `<span class="folder-parent">${escapeHtml(parent)}</span>` : ""}
        </button>`}
        ${action}
      </div>
      <div class="folder-items">${rows}</div>
    </div>`;
  }

  function syncFolderControl() {
    const allClosed = !sessionListEl.querySelector(".folder-group:not(.is-collapsed)");
    const label = allClosed ? "全部展开" : "全部收起";
    if (toggleFoldersBtn.textContent !== label || !toggleFoldersBtn.querySelector("svg")) {
      toggleFoldersBtn.innerHTML = icon(allClosed ? "expand" : "collapse",15) + "<span>"+label+"</span>";
    }
    toggleFoldersBtn.title = label;
    toggleFoldersBtn.setAttribute("aria-label",label);
  }

  function setFoldersCollapsed(groups, collapsed) {
    // Toggle in place so the sidebar render cache cannot swallow clicks or reset focus.
    for (const group of groups) {
      const key = group.dataset.fid;
      if (collapsed) collapsedFolders.add(key);
      else collapsedFolders.delete(key);
      group.classList.toggle("is-collapsed", collapsed);
      group.querySelector("[data-toggle-folder]").setAttribute("aria-expanded", String(!collapsed));
    }
    syncFolderControl();
    try {
      localStorage.setItem(COLLAPSED_FOLDERS_KEY, JSON.stringify([...collapsedFolders]));
    } catch {
      // Keep the in-memory selection if storage is unavailable.
    }
  }

  toggleFoldersBtn.addEventListener("click", () => {
    const collapse = Boolean(sessionListEl.querySelector(".folder-group:not(.is-collapsed)"));
    setFoldersCollapsed(sessionListEl.querySelectorAll(".folder-group"), collapse);
  });

  function renderConnectionStatus() {
    const { error } = store.herdr;
    offlineBanner.classList.toggle("is-hidden", !error);
    offlineMsg.textContent = error ? `Herdr 离线，正在自动重连。${error}` : "";
  }

  let sidebarSig = "";
  function renderSidebar() {
    const { selectedSessionId } = store.herdr;
    const sessions = store.herdr.sessions.filter((s) => !isShellSession(s));
    const rows = libraryRows(true);
    const filter = library.filter();
    // Rebuilding the whole sidebar every poll is wasted DOM churn; only
    // repaint when something visible actually changed.
    const sig = JSON.stringify([
      selectedSessionId, activeSubView, recentDirs, [...removedFolders],
      regularGalaxiaRooms().map(r => [r.id, r.title, r.goal || "", r.project_dir || "", (r.messages || []).length, (r.members || []).filter(m => m.status === "working").length]),
      rows.map(r => [r.sid,r.key,r.time,r.created,r.session.title,r.session.cwd,r.session.model,r.session.branch,
        r.unread,r.attention,r.busy,r.waiting,r.draft,r.archived,r.memberCount]),
      sessions.map((s) => [s.id, s.agent, s.title, s.is_live, s.status, s.activity, s.updated_at, s.instance_id, s.exit_code]),
    ]);
    if (sig === sidebarSig) return;
    sidebarSig = sig;
    renderLiveConnections();

    // The sidebar, new-chat picker and galaxia dialogs share one directory list.
    const folderMap = new Map();
    const registerFolder = path => {
      const id = folderId(path);
      if (!id || removedFolders.has(id) || folderMap.has(id)) return;
      const name = lib.names.get(id) || path.split(/[\\/]/).filter(Boolean).pop() || path;
      folderMap.set(id,{id,name,path});
    };
    for (const path of recentDirs) registerFolder(path);
    for (const r of rows) registerFolder(r.session.cwd);
    const folders = lib.sortFolders([...folderMap.values()]);
    if (folders.length !== projectFolders.length || folders.some((f,i) =>
        f.path !== projectFolders[i].path || f.name !== projectFolders[i].name)) {
      projectFolders = folders;
      void api.remoteSetProjects(folders.map(({path,name})=>({path,name}))).catch(()=>{});
      syncFolderPicker?.();
    }
    const folderIdSet = new Set(folders.map((f) => f.id));
    renderOrchestratorSidebar();

    const projectRoomsByFolder = new Map();
    for (const r of regularGalaxiaRooms()) {
      const fid = roomFolderId(r, folderIdSet);
      if (!fid) continue;
      if (!projectRoomsByFolder.has(fid)) projectRoomsByFolder.set(fid, []);
      projectRoomsByFolder.get(fid).push(r);
    }
    const blockWithProjectRooms = (args) => {
      if (args.project) {
        const boundRooms = projectRoomsByFolder.get(args.id) || [];
        if (boundRooms.length) {
          const roomRowsHtml = boundRooms
            .map((r) => renderGalaxiaRoomRow(r, { projectBound: true }))
            .join("");
          const baseRows = args.rows === '<div class="library-empty">暂无会话</div>' ? "" : args.rows;
          return folderBlock({ ...args, rows: roomRowsHtml + baseRows });
        }
      }
      return folderBlock(args);
    };

    const more = (id, list, render) => {
      const n = list.length;
      const limit = lib.prefs.limit;
      if (!limit || n <= limit) return list.map(render).join("");
      const expanded = expandedGroups.has(id);
      const visible = expanded ? list : list.slice(0,limit);
      const selected = row => (row.sid || row.id) === selectedSessionId;
      if (!expanded && !visible.some(selected)) {
        const current = list.find(selected);
        if (current) visible[limit-1] = current;
      }
      const body = visible.map(render).join("");
      return body + `<button type="button" class="herdr-more" data-expand-group="${escapeHtml(id)}" aria-expanded="${expanded}">${expanded ? "收起" : "显示其余 " + (n - limit) + " 个会话"}</button>`;
    };
    const folderBlocks = libraryGroups({
      lib,filter,rows,folders,block:blockWithProjectRooms,more,agentName:agent => agentDisplayName(agent,agentsCatalog),
      newIcon:NEW_CHAT_ICON,chat:(r,showProject) => renderChat(r,{
        selected:activeSubView === "chat" && r.sid === selectedSessionId,stamp:formatSessionStamp(r.time),
        avatar:agentSvg(r.session.agent,customAgentIconByType),agent:agentDisplayName(r.session.agent,agentsCatalog),showProject,
      }),
    });
    const liveTerms = sessions.filter(s => s.is_live && (filter === "all" ?
      lib.prefs.view !== "activity" || ["needs_input","working"].includes(s.activity) :
      filter === "busy" ? s.activity === "working" : filter === "attention" ? s.activity === "needs_input" : false));

    const renderTermRow = (s, mode) => {
      const selected = activeSubView === "chat" && s.id === selectedSessionId ? "is-selected" : "";
      const st = String(s.status || "").toLowerCase();
      const act = String(s.activity || "");
      const dotCls =
        !s.is_live && Number.isInteger(s.exit_code) ? (s.exit_code===0 ? "is-done" : "is-error") :
        act === "needs_input"
          ? "is-needs"
          : act === "working"
          ? "is-working"
          : act === "done"
          ? "is-done"
          : st.includes("error") || st.includes("fail")
          ? "is-error"
          : "";
      return `
        <button class="conv-row ${selected}" data-term="${escapeHtml(s.id)}" title="${escapeHtml(
          mode === "live" ? `${s.title} · 点击聊天` : `${s.title} · 点击查看历史输出`
        )}">
          <span class="conv-icon-wrap">
            ${agentSvg(s.agent, customAgentIconByType)}
            <span class="conv-status-dot ${dotCls}"></span>
          </span>
          <span class="conv-title">${escapeHtml(s.title)}</span>
          <span class="conv-age">${escapeHtml(String(s.updated_at || ""))}</span>
        </button>
      `;
    };


    // Alma-style grouping: what needs you first, then what is running,
    // then finished turns, then plain shells.
    const activityOf = (s) => String(s.activity || "");
    const termGroups = [
      {
        id: "live-needs",
        label: "需要输入",
        icon: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><path d="M12 8v5"/><circle cx="12" cy="17" r=".5"/><circle cx="12" cy="12" r="9"/></svg>`,
        rows: liveTerms.filter((s) => activityOf(s) === "needs_input"),
      },
      {
        id: "live-working",
        label: "工作中",
        icon: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><path d="M21 12a9 9 0 1 1-2.64-6.36"/><polyline points="21 3 21 9 15 9"/></svg>`,
        rows: liveTerms.filter((s) => activityOf(s) === "working"),
      },
      {
        id: "live-done",
        label: "已完成",
        icon: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><polyline points="20 6 9 17 4 12"/></svg>`,
        rows: liveTerms.filter((s) => activityOf(s) === "done"),
      },
      {
        id: "live-terminals",
        label: "其他终端",
        icon: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><polyline points="4 17 10 11 4 5"/><line x1="12" y1="19" x2="20" y2="19"/></svg>`,
        rows: liveTerms.filter((s) => !["needs_input", "working", "done"].includes(activityOf(s))),
      },
    ];
    for (const group of termGroups) {
      if (!group.rows.length) continue;
      folderBlocks.push(folderBlock({
        id: group.id,
        label: group.label,
        icon: group.icon,
        rows: more(group.id, group.rows, (s) => renderTermRow(s, "live")),
      }));
    }

    const focused = sessionListEl.contains(document.activeElement) ? document.activeElement : null;
    const attr = ["data-sid","data-term","data-past","data-open-project","data-toggle-folder","data-expand-group","data-new-in-folder"].find(a => focused?.hasAttribute(a));
    const top = sessionListEl.scrollTop;
    sessionListEl.innerHTML = folderBlocks.join("") || `<div class="library-empty-state">${icon(lib.prefs.view === "activity" ? "activity" : "find",24)}<span>${lib.prefs.view === "activity" ? "暂时没有新动态" : "没有匹配的对话"}</span></div>`;
    if (attr) [...sessionListEl.querySelectorAll("["+attr+"]")].find(n => n.getAttribute(attr) === focused.getAttribute(attr))?.focus({preventScroll:true});
    sessionListEl.scrollTop = top;
    library.paint(rows);
    syncFolderControl();
    controls.badges();
  }

  chatPaneEl.addEventListener("toggle", (event) => {
    const node = event.target;
    if (node.open && node.classList.contains("tl-node")) showTimelineBody(node);
  }, true);

  let feed = null;

  function showChatEmpty(text) {
    irisHydrateAbort?.abort();
    feed = null;
    chatPaneEl.innerHTML = `<div class="empty-state">${escapeHtml(text)}</div>`;
  }

  function nearBottom() {
    return chatPaneEl.scrollHeight - chatPaneEl.clientHeight - chatPaneEl.scrollTop <= 40;
  }

  // Terminal polls return fresh objects, even for an unchanged transcript.
  function sameTurn(a, b) {
    if (a === b) return true;
    if (!a || !b || a.role !== b.role || a.timestamp !== b.timestamp) return false;
    const blocks = a.blocks || [];
    return blocks.length === (b.blocks || []).length && blocks.every((block, i) => {
      const other = b.blocks[i];
      return block.block_type === other.block_type && block.text === other.text &&
        block.tool_use_id === other.tool_use_id && block.tool_name === other.tool_name &&
        block.input_preview === other.input_preview && block.output_preview === other.output_preview &&
        block.is_error === other.is_error;
    });
  }

  // Older slices are pinned to the first read's byte boundary. In-memory
  // sends live below them; never replay them when the transcript grows.
  const readFailures = new Set();
  const readingEarlier = new Set();
  function retryHistory(sid, message) {
    showChatEmpty(message);
    const btn = document.createElement("button");
    btn.className = "btn btn-sm";
    btn.type = "button";
    btn.textContent = "重新加载";
    btn.setAttribute("data-history-retry", "");
    btn.onclick = () => {
      if (store.herdr.selectedSessionId !== sid) return;
      btn.disabled = true;
      readFailures.delete(sid);
      chatHistoryLoaded.delete(sid);
      if (sid.startsWith("past:")) selectPastSession(sid);
      else selectSession(sid);
    };
    chatPaneEl.firstElementChild.append(" ", btn);
  }
  async function loadEarlier(btn) {
    const sid = feed?.sid;
    if (!sid || readingEarlier.has(sid)) return;
    const managed = sid.startsWith("chat-");
    const cache = managed ? chatHistoryDetailBySessionId : detailsBySessionId;
    const before = cache.get(sid);
    const {next_limit: limit, snapshot_end: end} = before?.page || {};
    if (!limit || !end) return;
    const past = managed ? null : historySessions.find(h => "past:" + h.id === sid);
    if (!managed && !past?.path) return;
    readingEarlier.add(sid);
    btn.disabled = true;
    btn.textContent = "加载中…";
    try {
      const res = managed ? await api.getChatTranscript(sid, limit, end) : await api.getAgentSession(before.historyPath || past.path, limit, end);
      if (!res?.available || !res.detail || res.page?.snapshot_end !== end) throw new Error("历史已变化，请重新打开会话。");
      if (cache.get(sid) !== before) return;
      const info = {...res.detail, page: res.page, historyPath:before.historyPath || res.path};
      const offset = info.turns.length - before.turns.length;
      if (offset < 0 || !before.turns.slice(1).every((turn, i) => sameTurn(turn, info.turns[i + 1 + offset]))) {
        throw new Error("历史已变化，请重新打开会话。");
      }
      cache.set(sid, info);
      if (feed?.sid !== sid || store.herdr.selectedSessionId !== sid || activeSubView !== "chat") return;
      const prev = chatPaneEl.scrollHeight - chatPaneEl.scrollTop;
      renderConversation();
      chatPaneEl.scrollTop = Math.max(0, chatPaneEl.scrollHeight - prev);
    } catch (error) {
      btn.textContent = "加载失败，重试";
      btn.title = String(error?.message || error);
    } finally {
      btn.disabled = false;
      readingEarlier.delete(sid);
    }
  }

  const persistedUiWidgetsBySession = new Map();
  const widgetEntries = new WeakMap();
  const loadingUiWidgets = new Set();

  function ensurePersistedUiWidgets(sid) {
    if (!sid || !sid.startsWith("chat-")) return;
    if (persistedUiWidgetsBySession.has(sid) || loadingUiWidgets.has(sid)) return;
    if (typeof api.herdrListUiWidgets !== "function") {
      persistedUiWidgetsBySession.set(sid, []);
      return;
    }
    loadingUiWidgets.add(sid);
    api.herdrListUiWidgets(sid)
      .then((items) => {
        const list = Array.isArray(items) ? items : [];
        persistedUiWidgetsBySession.set(sid, list);
        if (list.length && activeSubView === "chat" && store.herdr.selectedSessionId === sid) {
          renderConversation();
        }
      })
      .catch(() => {
        persistedUiWidgetsBySession.set(sid, []);
      })
      .finally(() => {
        loadingUiWidgets.delete(sid);
      });
  }

  function renderFeed(sid, detail, emptyText, terminalHasTranscript = null) {
    ensurePersistedUiWidgets(sid);
    const turns = detail?.turns || [];
    const logs = store.herdr.logsBySession.get(sid) || [];
    const rows = [];
    if (turns.length && (detail.total_turns > turns.length || detail.page?.byte_clipped)) {
      const visible = detail.page?.byte_clipped ? String(turns.length) : turns.length + " / " + detail.total_turns;
      rows.push({ note: "已加载最近 " + visible + " 条消息", earlier: detail.page?.next_limit || 0 });
    }
    for (const turn of turns) rows.push({ turn });

    const lastUserText = terminalHasTranscript
      ? turns.findLast((turn) => turn.role === "user")?.blocks?.map((b) => b.text).filter(Boolean).join("\n")
      : null;
    const existingWidgetIds = new Set();
    logs.forEach((entry, index) => {
      if (terminalHasTranscript !== null && entry._pending) return;
      const parts = entry.parts ?? entry.raw?.agent_meta?.parts;
      if (Array.isArray(parts)) {
        for (const p of parts) {
          if (p?.kind === "ui_widget" && p.id) existingWidgetIds.add(p.id);
        }
      }
      const hasUiWidget = Boolean(parts?.some((p) => p.kind === "ui_widget"));
      if (terminalHasTranscript && entry.kind !== "error" && !entry.terminalPath && !hasUiWidget &&
          (entry.kind !== "prompt" || entry.content === lastUserText)) return;
      // Terminal deltas and edited prompts can mutate an existing log entry.
      rows.push({ entry, index, content: entry._pending ? null : entry.content });
    });
    const persistedWidgets = persistedUiWidgetsBySession.get(sid) || [];
    for (const w of persistedWidgets) {
      const wid = String(w?.widget_id || "");
      if (!wid || existingWidgetIds.has(wid)) continue;
      existingWidgetIds.add(wid);
      const ts = Number(w.timestamp_ms) || 0;
      let entry = widgetEntries.get(w);
      if (!entry) {
        const content = buildUiRenderBlock(w);
        if (!content) continue;
        const part = uiWidgetPart(w, content);
        entry = { kind: "assistant", content: "", timestamp_ms: ts,
          raw: { agent_meta: { tools: [], parts: [part] } } };
        widgetEntries.set(w, entry);
      }
      const at = ts
        ? rows.findIndex((r) => (r.entry?.timestamp_ms || Date.parse(r.turn?.timestamp)) > ts)
        : -1;
      rows.splice(at < 0 ? rows.length : at, 0, { entry, index: -1, content: `ui:${wid}` });
    }
    for (const call of galaxiaCalls(store.stella.swarm_rooms, terminalHasTranscript!==null ? "terminal:"+sid : sid)) {
      const at = rows.findIndex(r => (r.call?.created_at_ms || r.entry?.timestamp_ms ||
        Date.parse(r.turn?.timestamp)) > call.created_at_ms);
      const row = {
        call,
        content: JSON.stringify([
          call.updated_at_ms,
          (call.messages || []).length,
          call.hive.status,
          call.hive.active_agent,
          call.hive.turn,
          call.hive.steps,
        ]),
      };
      rows.splice(at < 0 ? rows.length : at, 0, row);
    }
    if (!rows.length) {
      showChatEmpty(emptyText);
      return;
    }

    const fresh = feed?.sid !== sid;
    if (fresh) {
      const el = document.createElement("div");
      el.className = "harness-feed";
      feed = { sid, el, rows: [] };
    }
    const { el, rows: old } = feed;
    el.classList.toggle("is-sending", controls.active(sid));
    // Keep the common prefix, including open details, text selections and edits.
    function reuseRow(row, prev) {
      if (row.call?.id !== prev.call?.id || row.entry !== prev.entry || row.content !== prev.content || row.index !== prev.index ||
          row.note !== prev.note || row.earlier !== prev.earlier || !sameTurn(row.turn, prev.turn)) return false;
      row.el = prev.el;
      row.empty = prev.empty;
      return true;
    }
    let start = 0;
    while (start < rows.length && start < old.length && reuseRow(rows[start], old[start])) start++;
    if (start === old.length && start === rows.length) {
      if (activeStreams.has(sid)) streamRender(sid);
      return;
    }
    // History and persisted widgets can arrive after streaming has started.
    // Keep the unchanged tail mounted when inserting rows ahead of it.
    let end = rows.length, oldEnd = old.length;
    while (end > start && oldEnd > start && reuseRow(rows[end - 1], old[oldEnd - 1])) {
      end--;
      oldEnd--;
    }
    const lastEntry = rows.at(-1).entry;
    const follow = fresh || nearBottom() || (lastEntry?._pending && lastEntry !== old.at(-1)?.entry);
    const bodies = [];
    const parts = [];
    const sess = sessionFor(sid);
    const sessionAgent = sess?.agent || "";
    const sessionModel = sess?.model || "";
    for (let i = start; i < end; i++) {
      const row = rows[i];
      const prevRow = i > 0 ? rows[i - 1] : null;
      const prevText = prevRow?.turn?.role === "user"
        ? turnText(prevRow.turn)
        : prevRow?.entry?.kind === "prompt" ? prevRow.entry.content : "";
      const afterSkillCommand = Boolean(prevText && isSkillCommandText(prevText));
      const renderOpts = { afterSkillCommand, sessionId: sid, agent: row.turn?.agent || sessionAgent, model: row.turn?.agent ? row.turn.model || "" : sessionModel };
      const html = row.call ? galaxiaResult(row.call, renderSafeMarkdown)
        : row.turn ? renderTurnHtml(row.turn, bodies, terminalHasTranscript === null, renderOpts)
        : row.entry ? renderChatEntryHtml(row.entry, row.index, bodies, terminalHasTranscript === null, renderOpts)
        : `<div class="account-note herdr-earlier">${escapeHtml(row.note)}${row.earlier ? '<button type="button" class="btn btn-sm" data-load-earlier>加载更早消息</button>' : ""}</div>`;
      if (html) parts.push(html);
      else row.empty = true;
    }
    const fragment = timelineFragment(parts.join(""), bodies);
    const changesCwd = projectForChanges(sid);
    prepareChangeButtons(fragment, changesCwd);
    if (changesCwd) {
      let turnTools = null;
      let turnText = "";
      for (let i = rows.length - 1; i >= 0; i--) {
        const r = rows[i];
        if (r?.entry?.kind === "prompt" || r?.turn?.role === "user") break;
        if (r?.entry?.kind === "assistant" || r?.entry?.finishedTools) {
          const meta = r.entry.raw?.agent_meta;
          turnTools = withTrailFiles(meta?.tools || r.entry.tools || r.entry.finishedTools,
            meta?.trailFiles || r.entry.trailFiles, changesCwd);
          turnText = r.entry.content || "";
          break;
        }
        if (r?.turn?.role === "assistant" && Array.isArray(r.turn.blocks)) {
          const blocks = r.turn.blocks;
          const resById = new Map(blocks.filter(b => b.block_type === "tool_result" && b.tool_use_id).map(b => [b.tool_use_id, b]));
          const comp = blocks
            .filter(b => b.block_type === "tool_use" && !b.is_error && (!b.tool_use_id || resById.get(b.tool_use_id)?.is_error === false))
            .map(b => ({ name: b.tool_name, input: b.input_preview, output: resById.get(b.tool_use_id)?.output_preview, is_error: false }));
          if (comp.length) {
            turnTools = comp;
            turnText = blocks.filter(b => b.block_type === "text" && b.text).map(b => b.text).join("\n");
            break;
          }
        }
      }
      updateTurnChanges(changesCwd, turnTools ? extractTurnChanges(turnTools, changesCwd, turnText) : []);
    }
    const liveStreamPlan = latestPlanFromEntry(activeStreams.get(sid)?.entry);
    paintPinnedPlan(liveStreamPlan || latestPlanFromRows(rows), sid);
    if (fresh) resetIrisHydrateAbort();
    const removed = old.slice(start, oldEnd).map(row => row.el);
    const moveBoost = retainIrisBoost(removed, fragment);
    // When a stream finishes, keep any details the reader is inspecting open.
    const previous = old[start];
    if (previous?.entry?._pending && rows[start]?.entry?.raw?.agent_meta) {
      for (const selector of [".tl-think-node", ".tl-command-group", ".tl-tool-group", ".tl-tool-node", ".mem-sources", ".tl-log-collapse"]) {
        const replacements = fragment.querySelectorAll(selector);
        previous.el.querySelectorAll(selector).forEach((node, i) => {
          if (replacements[i]) {
            replacements[i].open = node.open;
            if (node.open) showTimelineBody(replacements[i]);
          }
        });
      }
    }
    let next = fragment.firstElementChild;
    for (let i = start; i < end; i++) {
      if (rows[i].empty) continue;
      rows[i].el = next;
      if (rows[i].call && rows[i].call.id === old[i]?.call?.id) {
        const details = next.querySelectorAll("details");
        old[i].el.querySelectorAll("details").forEach((node, j) => {
          if (details[j]) details[j].open = node.open;
        });
      }
      if (rows[i].turn?.role === "user") {
        mountMessageFiles(next, parseUserAttachments(turnText(rows[i].turn)).files);
      } else if (rows[i].entry?.kind === "prompt") {
        mountMessageFiles(next, rows[i].entry.files, rows[i].entry.terminalPath);
      }
      next = next.nextElementSibling;
    }
    const anchor = rows.slice(end).find(row => row.el)?.el;
    el.insertBefore(fragment, anchor || null);
    moveBoost?.();
    for (const node of removed) {
      node?.__irisHandle?.();
      for (const part of node?.querySelectorAll("[data-stream-parts] > *") || []) part.__irisHandle?.();
      node?.remove();
    }
    for (let i = start; i < end; i++) {
      const node = rows[i].el;
      if (node) node.__irisHandle = hydrateIris(node, makeIrisHydrateOptions(sid));
    }
    feed.rows = rows;
    if (fresh) chatPaneEl.replaceChildren(el);
    if (activeStreams.has(sid)) streamRender(sid);
    if (follow) chatPaneEl.scrollTop = chatPaneEl.scrollHeight;
  }

  const acpInstallNote = container.querySelector("#herdr-acp-install-note");
  const acpNoteText = acpInstallNote.querySelector("[data-acp-note-text]");
  const acpDismissBtn = acpInstallNote.querySelector("[data-acp-dismiss]");
  const acpManageBtn = acpInstallNote.querySelector("[data-acp-manage]");
  const acpInstallBtn = acpInstallNote.querySelector("[data-acp-install]");
  const dismissedAcpPrompts = new Set();
  let acpInstallBusy = false;
  let acpNoteState = null;

  function acpDismissKey(registryId) {
    return `hub-acp-dismissed:${registryId}`;
  }
  function isAcpPromptDismissed(registryId) {
    if (dismissedAcpPrompts.has(registryId)) return true;
    try { return localStorage.getItem(acpDismissKey(registryId)) === "1"; } catch { return false; }
  }
  function acpInstallTarget(agent) {
    if (!agent) return null;
    const key = catalogKey(agent);
    if (!key) return null;
    const pluginId = `agent-${key}`;
    const registryId = store.config.agent_registry_ids?.[pluginId];
    if (!registryId) return null;
    const conn = store.config.agent_connections?.[pluginId];
    const customMatch = (store.config.custom_agents || []).some((a) => a?.adapter?.registry?.id === registryId);
    if (conn?.adapter?.registry?.id === registryId || customMatch) return null;
    if (isAcpPromptDismissed(registryId)) return null;
    return { key, pluginId, registryId, label: agentDisplayName(agent, agentsCatalog) };
  }
  function syncAcpInstallNote(sid, chatSession, pastEntry) {
    if (acpInstallBusy) {
      acpInstallNote.hidden = false;
      return;
    }
    const target = acpInstallTarget((chatSession || pastEntry)?.agent);
    if (!target) {
      acpNoteState = null;
      acpInstallNote.hidden = true;
      return;
    }
    if (acpNoteState?.registryId !== target.registryId || acpNoteState?.mode !== "login") {
      acpNoteState = { ...target, mode: "install" };
      acpNoteText.textContent = `当前 ${target.label} 正在使用 CLI 兜底。安装官方 ACP 连接可启用 Herdr 保活与实时流式交互。`;
      acpManageBtn.textContent = "插件页";
      acpInstallBtn.hidden = false;
      acpInstallBtn.disabled = false;
      acpInstallBtn.textContent = "一键安装 ACP";
      acpDismissBtn.hidden = false;
    }
    acpInstallNote.hidden = false;
  }
  acpDismissBtn.addEventListener("click", () => {
    if (!acpNoteState?.registryId) return;
    dismissedAcpPrompts.add(acpNoteState.registryId);
    try { localStorage.setItem(acpDismissKey(acpNoteState.registryId), "1"); } catch {}
    acpNoteState = null;
    acpInstallNote.hidden = true;
  });
  acpManageBtn.addEventListener("click", () => {
    if (!acpNoteState?.pluginId) return;
    hooks.openPlugins?.(acpNoteState.pluginId);
  });
  acpInstallBtn.addEventListener("click", async () => {
    if (!acpNoteState || acpInstallBusy) return;
    const target = { ...acpNoteState };
    acpInstallBusy = true;
    acpInstallBtn.disabled = true;
    acpDismissBtn.disabled = true;
    acpInstallBtn.textContent = "安装中…";
    acpNoteText.textContent = `正在读取官方 ACP Registry 并安装 ${target.label}…`;
    try {
      const catalog = await api.acpRegistryList();
      const entry = catalog?.agents?.find((a) => a.id === target.registryId);
      if (!entry) throw new Error(`官方目录未找到 ${target.registryId}`);
      if (entry.reason) throw new Error(entry.reason);
      const { agent, methods, pluginId } = await api.acpRegistryInstall(entry.id, entry.version);
      const resolvedPlugin = pluginId || target.pluginId;
      (store.config.agent_connections ??= {})[resolvedPlugin] = agent;
      notifyStore("agent-catalog");
      if (methods?.length) {
        acpNoteState = { ...target, pluginId: resolvedPlugin, mode: "login" };
        acpNoteText.textContent = `${target.label} ACP 已安装，需前往插件页完成登录后使用。`;
        acpManageBtn.textContent = "去登录";
        acpInstallBtn.hidden = true;
      } else {
        const sid = store.herdr.selectedSessionId;
        if (sid) appendLog(sid, { kind: "system", content: `已安装 ${target.label} ACP 连接（${entry.version}），新对话将优先走 Herdr 保活 + ACP。`, timestamp_ms: Date.now() });
        acpNoteState = null;
        acpInstallNote.hidden = true;
        renderConversation();
      }
    } catch (err) {
      acpNoteText.textContent = `${target.label} ACP 安装失败：${String(err?.message || err)}`;
      acpInstallBtn.textContent = "重试安装";
      acpInstallBtn.disabled = false;
    } finally {
      acpInstallBusy = false;
      acpDismissBtn.disabled = false;
    }
  });

  function registerChat(session) {
    if (!store.herdr.agentSessions.some((s) => s.id === session.id)) store.herdr.agentSessions.unshift(session);
    sessionRevision++;
    chatHistoryLoaded.add(session.id);
    notifyStore("herdr");
  }

  function renderConversation() {
    if (activeSubView !== "chat") return;
    if (document.hidden || !store.windowVisible || store.activeView !== "herdr") return;
    const sid = store.herdr.selectedSessionId;
    const isChatSid = String(sid || "").startsWith("chat-");
    const isPastSid = String(sid || "").startsWith("past:");
    const chatSession = isChatSid ? store.herdr.agentSessions.find((s) => s.id === sid) : null;
    sideChat.sync(chatSession && catalogKey(chatSession.agent) === "native" ? chatSession : null);
    devBrowser.sync(chatSession?.id || null);
    syncProjectTools();
    const termSession = !isChatSid && !isPastSid ? store.herdr.sessions.find((s) => s.id === sid) : null;
    const pastEntry = isPastSid ? historySessions.find((h) => `past:${h.id}` === sid) : null;

    bindComposer(chatSession || termSession || pastEntry ? sid : null);
    attachments.bind(promptInput, composerSid, (chatSession || pastEntry || termSession)?.agent,
      termSession ? (termSession.is_live ? "terminal" : "readonly") : "chat");
    syncAcpInstallNote(sid, chatSession, pastEntry);
    const activeAgentKey = catalogKey((chatSession || pastEntry || termSession)?.agent) || "";
    composerWrapEl.dataset.activeAgent = activeAgentKey;
    activeAgentEl.dataset.agentTone = activeAgentKey;
    activeAgentEl.disabled = !chatSession || controls.active(sid) || activeStreams.has(sid);
    activeAgentEl.title = chatSession ? "切换 Agent" : "";
    const routingSlot = container.querySelector("#chat-routing-slot");
    const routing = getService("chat-routing");
    routingSlot.hidden = !chatSession || !routing;
    if (!routingSlot.hidden) routing.mount(routingSlot, {
      key: conversationKey(chatSession,sid), session: chatSession, selection: composerSelection(chatSession),
      busy: controls.active(sid) || activeStreams.has(sid),
      pickRoute: mountRoutePicker, switchRoute: route => switchConversation(sid,route),
    });
    else routingSlot.replaceChildren();
    const displaySession = chatSession || (pastEntry && {id: sid, agent: pastEntry.agent, model: detailsBySessionId.get(sid)?.model || pastEntry.model});
    galaxia?.sync();
    setApprovalSession(composerSid);
    controls.update({sid: composerSid, chat: chatSession, past: pastEntry, term: termSession,
      connection: sid === subscribedSessionId ? store.herdr.wsStatus : termSession?.is_live ? "error" : "idle",
      selection: displaySession ? composerSelection(displaySession) : null});
    updateSwitchTerminalBtn({ sid, chatSession, pastEntry, termSession });
    syncLumenTopbarUi();
    paintQueue();
    if (!sid || (!chatSession && !termSession && !pastEntry)) {
      activeTitleEl.textContent = "未选择会话";
      activeAgentEl.style.display = "none";
      wsTagEl.style.display = "none";
      promptInput.disabled = true;
      promptInput.placeholder = "发送消息，输入 / 查看命令";
      sendBtn.disabled = true;
      clearComposerModelPicker();
      paintPinnedPlan(null);
      showChatEmpty('请从左侧列表选择聊天会话，或通过"新建会话"创建。');
      return;
    }

    if (pastEntry) {
      activeTitleEl.textContent = conversationTitle(pastEntry, sid);
      activeAgentEl.textContent = agentDisplayName(pastEntry.agent, agentsCatalog);
      activeAgentEl.style.display = "inline-flex";
      wsTagEl.style.display = "none";
      promptInput.disabled = false;
      promptInput.placeholder = "发送消息，输入 / 查看命令";
      
      const detail = detailsBySessionId.get(sid);
      const pastState = { id: sid, agent: pastEntry.agent, model: detail?.model || pastEntry.model || null };
      renderTelemetryCapsule(container.querySelector("#chat-telemetry-capsule"), pastEntry.agent, composerSelection(pastState).model);
      mountChatComposerPickers(pastState);
      if (loadingDetailId === sid && !detail) {
        const livePlan = latestPlanFromEntry(activeStreams.get(sid)?.entry);
        if (livePlan) paintPinnedPlan(livePlan, sid);
        else if (pinnedPlanSid !== sid) paintPinnedPlan(null, sid);
        showChatEmpty('正在加载...');
        return;
      }
      if (!detail) {
        const livePlan = latestPlanFromEntry(activeStreams.get(sid)?.entry);
        if (livePlan) paintPinnedPlan(livePlan, sid);
        else paintPinnedPlan(null, sid);
        retryHistory(sid, "无法读取该会话的转录。");
        return;
      }
      renderFeed(sid, detail, "暂无对话");
      return;
    }

    if (chatSession) {
      activeTitleEl.textContent = conversationTitle(chatSession, sid);
      activeAgentEl.textContent = agentDisplayName(chatSession.agent, agentsCatalog);
      activeAgentEl.style.display = "inline-flex";
      wsTagEl.style.display = "none";
      promptInput.disabled = false;
      promptInput.placeholder = "发送消息，输入 / 查看命令";

      renderTelemetryCapsule(container.querySelector("#chat-telemetry-capsule"), chatSession.agent, composerSelection(chatSession).model);
      mountChatComposerPickers(chatSession);

      if (readFailures.has(sid) && !store.herdr.logsBySession.get(sid)?.length) {
        retryHistory(sid, "未能恢复此对话的历史。");
        return;
      }
      renderFeed(sid, chatHistoryDetailBySessionId.get(sid),
        `已选中 ${chatSession.title || chatSession.id}，在下方输入消息即可开始对话。`);
      return;
    }

    // Terminal session: the agent's own transcript when we can find it,
    // otherwise the screen. Live panes accept input through terminal.send.
    clearComposerModelPicker();
    const transcriptInfo = transcriptInfoBySessionId.get(sid);
    const hasTranscript = Boolean(transcriptInfo?.available);
    activeTitleEl.textContent = termSession.title;
    activeAgentEl.textContent = agentDisplayName(termSession.agent, agentsCatalog);
    activeAgentEl.style.display = "inline-flex";
    if (hasTranscript) {
      wsTagEl.style.display = "none";
    } else {
      wsTagEl.style.display = "";
      wsTagEl.textContent = `STREAM: ${store.herdr.wsStatus}`;
    }
    promptInput.disabled = !termSession.is_live || !termSession.instance_id;
    promptInput.placeholder = termSession.is_live
      ? `发送到 ${agentDisplayName(termSession.agent, agentsCatalog)} 终端...`
      : "历史终端 · 只读";

    renderTelemetryCapsule(container.querySelector("#chat-telemetry-capsule"), termSession.agent, termSession.model);

    const detail = detailsBySessionId.get(sid);

    if (loadingDetailId === sid && !detail) {
      showChatEmpty('正在加载对话时间线...');
      return;
    }

    renderFeed(sid, detail, `已选中 ${termSession.title}`, hasTranscript);
  }

  // Both the ordinary switch and optional router use the same model picker.
  function mountRoutePicker(host, value, onChange) {
    const select = document.createElement("select");
    select.className = "input";
    select.setAttribute("aria-label","Agent");
    for (const a of getEnabledAgents()) {
      const opt = new Option(a.name,a.agent_type);
      select.append(opt);
    }
    if (value?.agent && !Array.from(select.options).some(o=>o.value===value.agent)) select.append(new Option(value.agent,value.agent));
    select.value = value?.agent || select.options[0]?.value || "";
    const picker = document.createElement("div");
    picker.className="model-picker-host";
    host.replaceChildren(select,picker);
    let route = {...value,agent:select.value}, generation = 0;
    async function paint() {
      const gen=++generation, agent=route.agent;
      picker.replaceChildren();
      if(!agent)return;
      await loadAgentCatalog(agent);
      if(gen!==generation || !picker.isConnected)return;
      const selected=route.model ? modelChoice(agent,route.model,route.thinking) : agentDefaultModel(agent);
      route={agent,...selected};
      onChange(route);
      mountModelThinkingPopover(picker,{agent,options:catalogModelOptions(agent),currentModel:route.model,currentThinking:route.thinking,
        onChange:(model,thinking)=>{route={agent,model,thinking};onChange(route);}});
    }
    select.onchange=()=>{route={agent:select.value};onChange(route);void paint();};
    onChange(route);
    void paint();
  }

  async function switchConversation(sid, route, automatic = false) {
    const source = sessionFor(sid);
    if (!source || (!automatic && controls.active(sid)) || activeStreams.has(sid)) throw new Error("请先结束当前轮次");
    const next = await api.herdrAgentSwitch(sid,route.agent,route.model || null,route.thinking || null,automatic);
    sessionRevision++;
    store.herdr.agentSessions = [next,...store.herdr.agentSessions.filter(s=>s.id!==next.id)];
    const from=conversationKey(source,sid), to=conversationKey(next,next.id);
    if(from!==to){
      lib.migrate(from,to);library.migrate(from,to);
      const alias=titleAlias(from);if(alias)localStorage.setItem("herdr.title."+to,alias);
      titleCache.delete(to);
      getService("chat-routing")?.move?.(from,to);
    }
    if(drafts.has(sid)) {drafts.set(next.id,drafts.get(sid));drafts.delete(sid);}
    attachments.move(sid,next.id);
    const pending=queues.get(sid);
    if(pending?.length){queues.delete(sid); queues.set(next.id,pending.map(item=>({...item,selection:composerSelection(next),approvalMode:permissionFor(next.agent)})));}
    paused.delete(sid);
    composerChoices.delete(sid);
    if (store.herdr.selectedSessionId===sid) await selectSession(next.id);
    else renderSidebar();
    notifyStore("herdr");
    return next;
  }

  activeAgentEl.onclick=()=>{
    const sid=store.herdr.selectedSessionId,session=sessionFor(sid);
    if(!session || !sid?.startsWith("chat-") || controls.active(sid) || activeStreams.has(sid))return;
    const dialog=document.createElement("dialog");dialog.className="herdr-dialog";
    const header=document.createElement("header"), title=document.createElement("strong");
    title.textContent="切换 Agent";header.append(title);
    const body=document.createElement("section"), picker=document.createElement("div");
    picker.style.display="grid";picker.style.gap="8px";body.append(picker);
    const footer=document.createElement("div");footer.style.cssText="display:flex;justify-content:flex-end;gap:8px;margin-top:16px";
    const cancel=document.createElement("button"), apply=document.createElement("button");
    cancel.className=apply.className="btn";cancel.textContent="取消";apply.textContent="切换";
    const status=document.createElement("div");status.setAttribute("role","status");
    footer.append(cancel,apply);body.append(status,footer);dialog.append(header,body);document.body.append(dialog);
    let route={agent:session.agent,...composerSelection(session)};
    mountRoutePicker(picker,route,v=>{route=v;apply.disabled=!v.agent;});
    cancel.onclick=()=>dialog.close();
    apply.onclick=async()=>{apply.disabled=true;try{await switchConversation(sid,route);dialog.close();}catch(e){status.textContent=String(e?.message||e);apply.disabled=false;}};
    dialog.addEventListener("close",()=>dialog.remove(),{once:true});dialog.showModal();
  };

  function clearComposerModelPicker() {
    const modelHost = container.querySelector("#chat-model-picker");
    if (!modelHost) return;
    chatHypernovaPicker = null;
    if (modelHost.childElementCount || chatPickerSig !== "__none__") {
      modelHost.innerHTML = "";
      chatPickerSig = "__none__";
    }
  }

  function mountChatComposerPickers(session) {
    const modelHost = container.querySelector("#chat-model-picker");
    if (!modelHost) return;
    const cached = catalogFor(session.agent);
    const options = catalogModelOptions(session.agent);
    const { model: effectiveModel, thinking: effectiveThinking } = composerSelection(session);
    if (effectiveModel && !options.some((o) => o.value === effectiveModel)) {
      options.unshift({ value: effectiveModel, label: shortModelName(effectiveModel), sub: "当前" });
    }
    // One popover holding BOTH sections; skip remount so open menus survive.
    const cap = getAgentCapabilities(session.agent);
    const pickerSignature = (model, thinking, opts = options) => JSON.stringify([session.id,session.agent,model,thinking,cached?.source,opts.map(o=>o.value),catalogThinkingFor(session.agent,model).levels,cap?.thinkingEmbedded]);
    const baseSignature = JSON.stringify([session.id, session.agent, cached?.source, options.map(o => o.value), cap?.thinkingEmbedded]);
    const sig = pickerSignature(effectiveModel,effectiveThinking);
    const menuOpen = Boolean(modelHost.querySelector("[data-mtp-menu]:not(.is-hidden)"));
    if ((sig === chatPickerSig || (menuOpen && modelHost.dataset.baseSig === baseSignature)) && modelHost.childElementCount) {
      chatPickerSig = sig;
      return;
    }
    chatPickerSig = sig;
    modelHost.dataset.baseSig = baseSignature;
    const isAureole = catalogKey(session.agent) === "native";
    const supportsNova = isAureole && String(session.id).startsWith("chat-");
    chatHypernovaPicker = mountModelThinkingPopover(modelHost, {
      options,
      agent: session.agent,
      currentModel: effectiveModel,
      currentThinking: effectiveThinking,
      currentContextWindow: composerChoices.get(session.id)?.contextWindow || null,
      hypernova: isAureole ? hypernova.picker(session.id,supportsNova) : null,
      onChange: (model, think, {preservePicker=false, contextWindow=null}={}) => {
        composerChoices.set(session.id, { model, thinking: think, contextWindow });
        if (preservePicker) {
          const { model: nextM, thinking: nextT } = composerSelection(session);
          const nextOpts = catalogModelOptions(session.agent);
          if (nextM && !nextOpts.some((o) => o.value === nextM)) {
            nextOpts.unshift({ value: nextM, label: shortModelName(nextM), sub: "当前" });
          }
          chatPickerSig = pickerSignature(nextM, nextT, nextOpts);
        } else {
          chatPickerSig = "";
        }
        renderConversation();
      },
    });
    if (supportsNova) { aureole.read(session.id); hypernova.read(session.id); }
    if (!isAgentCatalogLoaded(session.agent)) {
      loadAgentCatalog(session.agent).then(() => {
        if (activeSubView !== "chat" || store.herdr.selectedSessionId !== session.id) return;
        chatPickerSig = "";
        renderConversation();
      });
    }
  }

  function inferParentDirs() {
    const parents = [];
    const seen = new Set();
    for (const f of projectFolders) {
      const p = String(f.path || "").trim().replace(/[\\/]+$/, "");
      if (!p) continue;
      const idx = Math.max(p.lastIndexOf("\\"), p.lastIndexOf("/"));
      if (idx > 0) {
        const dir = p.slice(0, idx === 2 && p[1] === ":" ? idx + 1 : idx);
        const key = dir.toLowerCase();
        if (!seen.has(key)) {
          seen.add(key);
          parents.push(dir);
        }
      }
    }
    return parents;
  }

  function joinProjectPath(parentDir, name) {
    const p = String(parentDir || "").trim().replace(/[\\/]+$/, "");
    const n = String(name || "").trim();
    if (!p && !n) return "";
    if (!p) return n;
    const sep = p.includes("/") && !p.includes("\\") ? "/" : "\\";
    return n ? `${p}${sep}${n}` : p;
  }

  async function resolveTargetWorkingDir(isTempChat, folder) {
    if (!isTempChat) {
      if (!folder?.path) throw new Error("请选择对话所在的文件夹");
      return folder.path;
    }
    try {
      return (await api.ensureTempChatDir()) || "";
    } catch {
      return "";
    }
  }

  function openAddFolderModal() {
    const existing = document.querySelector(".hub-modal-backdrop[data-create-project='1']");
    if (existing) existing.remove();

    const parentCandidates = inferParentDirs();
    const defaultParent = parentCandidates[0] || "";

    const backdrop = document.createElement("div");
    backdrop.className = "hub-modal-backdrop";
    backdrop.dataset.createProject = "1";
    backdrop.innerHTML = `
      <form class="hub-modal" id="create-proj-form">
        <div class="hub-modal-head">
          <h4>添加文件夹</h4>
          <button type="button" class="icon-mini-btn" id="create-proj-close" title="关闭 (Esc)">✕</button>
        </div>
        <button type="button" class="btn" id="add-existing-folder">选择已有文件夹…</button>
        <div class="folder-divider">或新建文件夹</div>
        <div class="inline-field">
          <label for="create-proj-name">文件夹名称</label>
          <input class="input input-mono" id="create-proj-name" name="name" placeholder="例如 my-agent-app" required autocomplete="off" />
        </div>
        <div class="inline-field">
          <label for="create-proj-parent">父目录路径</label>
          <div style="display:flex;gap:6px;align-items:center;">
            <input class="input input-mono" style="flex:1;min-width:0;" id="create-proj-parent" name="parentDir" value="${escapeHtml(defaultParent)}" placeholder="例如 D:\\code" required />
            <button type="button" class="btn btn-sm" id="create-proj-browse">选择父目录…</button>
          </div>
          ${
            parentCandidates.length
              ? `<div class="create-proj-parent-chips">${parentCandidates
                  .slice(0, 4)
                  .map((p) => `<button type="button" class="meta-action-btn" data-parent-pick="${escapeHtml(p)}">${escapeHtml(p)}</button>`)
                  .join("")}</div>`
              : ""
          }
        </div>
        <div class="create-proj-preview" id="create-proj-preview">${escapeHtml(joinProjectPath(defaultParent, "my-agent-app"))}</div>
        <div class="create-proj-checks">
          <label data-pro-only><input type="checkbox" id="create-proj-git" checked /> 初始化 Git 仓库</label>
          <label><input type="checkbox" id="create-proj-readme" checked /> 生成 README.md</label>
          <label><input type="checkbox" id="create-proj-open-chat" checked /> 添加后打开新对话</label>
        </div>
        <div id="create-proj-error" style="font-size:12px;color:var(--danger);min-height:16px;"></div>
        <div class="hub-modal-foot">
          <button type="button" class="btn btn-sm" id="create-proj-cancel">取消</button>
          <button type="submit" class="btn btn-sm btn-primary" id="create-proj-submit">创建文件夹</button>
        </div>
      </form>
    `;

    document.body.appendChild(backdrop);

    const formEl = backdrop.querySelector("#create-proj-form");
    const nameInput = backdrop.querySelector("#create-proj-name");
    const parentInput = backdrop.querySelector("#create-proj-parent");
    const previewEl = backdrop.querySelector("#create-proj-preview");
    const errEl = backdrop.querySelector("#create-proj-error");
    const submitBtn = backdrop.querySelector("#create-proj-submit");

    const updatePreview = () => {
      const full = joinProjectPath(parentInput.value, nameInput.value || "my-agent-app");
      previewEl.textContent = full || "请输入父目录和文件夹名称";
    };

    const closeModal = () => {
      document.removeEventListener("keydown", onEsc, true);
      backdrop.remove();
    };
    const onEsc = (e) => {
      if (e.key === "Escape") {
        e.preventDefault();
        closeModal();
      }
    };
    document.addEventListener("keydown", onEsc, true);

    backdrop.querySelector("#create-proj-close")?.addEventListener("click", closeModal);
    backdrop.querySelector("#create-proj-cancel")?.addEventListener("click", closeModal);
    nameInput.addEventListener("input", updatePreview);
    parentInput.addEventListener("input", updatePreview);
    backdrop.querySelector("#create-proj-browse")?.addEventListener("click", async () => {
      const picked = await api.pickFolder(parentInput.value.trim() || defaultParent || null).catch(() => null);
      if (picked) {
        parentInput.value = picked;
        updatePreview();
      }
    });
    for (const pickBtn of backdrop.querySelectorAll("[data-parent-pick]")) {
      pickBtn.addEventListener("click", () => {
        parentInput.value = pickBtn.dataset.parentPick || "";
        updatePreview();
      });
    }

    function addFolder(path) {
      const shouldOpen = backdrop.querySelector("#create-proj-open-chat").checked;
      rememberDir(path);
      closeModal();
      renderSidebar();
      if (shouldOpen) openFolderChat(folderId(path));
    }

    backdrop.querySelector("#add-existing-folder").addEventListener("click", async () => {
      errEl.textContent = "";
      try {
        const path = await api.pickFolder(defaultParent || null);
        if (path && backdrop.isConnected) addFolder(path);
      } catch (err) {
        errEl.textContent = String(err?.message || err);
      }
    });

    formEl.addEventListener("submit", async (e) => {
      e.preventDefault();
      errEl.textContent = "";
      const name = nameInput.value.trim();
      const parentDir = parentInput.value.trim();
      const initGit = isProMode() && backdrop.querySelector("#create-proj-git").checked;
      const createReadme = backdrop.querySelector("#create-proj-readme")?.checked ?? true;

      submitBtn.disabled = true;
      submitBtn.textContent = "创建中...";
      try {
        const created = await api.createProject({ parentDir, name, initGit, createReadme });
        addFolder(created?.path || joinProjectPath(parentDir, name));
      } catch (err) {
        errEl.textContent = String(err?.message || err);
        submitBtn.disabled = false;
        submitBtn.textContent = "创建文件夹";
      }
    });

    setTimeout(() => nameInput.focus(), 10);
  }

  async function renderSubpanel(viewName) {
    resetNewChatView();
    if (viewName.startsWith("project:")) {
      disposeProjectHub();
      const pid = viewName.slice(8);
      const folder = projectFolders.find((f) => f.id === pid);
      if (!folder) {
        switchSubView("new_chat");
        return;
      }
      activeTitleEl.textContent = folder.name;
      subpanelPaneEl.scrollTop = 0;
      projectHubCtrl = renderProjectHub(subpanelPaneEl, {
        projectPath: folder.path,
        projectName: folder.name,
        topbarTabsHost: container.querySelector("#project-hub-topbar-slot"),
        openSession: (sid) => {
          if (sid) selectSession(sid);
        },
        openRoom: (rid) => {
          if (rid) openGalaxiaRoom(rid);
        },
        openProject,
        avatar: (t) => agentSvg(t, customAgentIconByType),
        markdown: renderSafeMarkdown,
        onExit: () => {
          switchSubView(store.herdr.selectedSessionId ? "chat" : "new_chat");
          renderSidebar();
        },
      });
      return;
    }
    if (isDeveloperView(viewName)) {
      subpanelPaneEl.replaceChildren(agentPane);
      subpanelPaneEl.scrollTop = 0;
      workspaceTools.show(viewName, workspaceProject);
      return;
    }
    if (viewName === "chief") {
      renderChiefWorkspace(subpanelPaneEl, {
        renderSafeMarkdown,
        agentSvg: (t) => agentSvg(t, customAgentIconByType),
        agentDisplayName: (t) => agentDisplayName(t, agentsCatalog),
        isSessionRunning: controls.active,
        openHerdrSession: (sid) => selectSession(sid),
        openGalaxiaRoom: (rid) => switchSubView(`galaxia:${rid}`),
        openPlugins: hooks.openPlugins,
        getProjectFolders: () => projectFolders,
        onStateChange: ({feedUpdated = false} = {}) => {
          renderOrchestratorSidebar();
          if (activeSubView === "chief" && !feedUpdated) {
            showChiefTitle();
            renderSubpanel("chief");
          }
        },
      });
      return;
    }

    if (viewName.startsWith("galaxia:")) {
      const roomId = viewName.slice(8);
      if (store.stella.swarm_rooms?.find(r => r.id === roomId)?.hive) {
        renderHive(subpanelPaneEl, roomById(roomId), {
          markdown: renderSafeMarkdown,
          avatar: type => agentSvg(type, customAgentIconByType),
          onUpdate: next => {
            if (next && roomById(roomId)) mergeHive(next);
            return roomById(roomId);
          },
        });
        if (store.herdr.selectedSessionId) {
          const header = subpanelPaneEl.querySelector(".hive-header");
          if (header && !header.querySelector("[data-exit-hive]")) {
            const backBtn = document.createElement("button");
            backBtn.type = "button";
            backBtn.className = "btn btn-sm";
            backBtn.dataset.exitHive = "1";
            backBtn.textContent = "返回对话";
            backBtn.addEventListener("click", () => switchSubView("chat"));
            header.appendChild(backBtn);
          }
        }
        return;
      }
      renderGalaxiaWorkspace(subpanelPaneEl, roomId, {
        onGalaxia: (goal, input) => launchHive(goal, input, viewName),
        renderSafeMarkdown,
        agentSvg: (t) => agentSvg(t, customAgentIconByType),
        getProjectFolders: () => projectFolders,
        getAgentModelOptions: (agentType) => catalogModelOptions(agentType),
        getAgentReasoningOptions,
        ensureAgentCatalog: (agentType) => ensureAgentCatalog(agentType),
        isAgentCatalogLoaded: (agentType) => isAgentCatalogLoaded(agentType),
        onRoomDeleted: (rid) => {
          if (activeSubView === `galaxia:${rid}`) {
            switchSubView("chief");
          }
        },
        onStateChange: () => {
          renderOrchestratorSidebar();
          if (activeSubView === viewName) {
            const rm = (store.stella.swarm_rooms || []).find((r) => r.id === roomId);
            if (!rm) {
              switchSubView("chief");
              return;
            }
            activeTitleEl.textContent = rm.title || "群聊";
            renderSubpanel(viewName);
          } else if (activeSubView === "chief") {
            renderSubpanel("chief");
          }
        },
      });
      return;
    }

    if (viewName === "new_chat") {
      const enabledAgents = getEnabledAgents();
      agentPickerSignature = currentAgentPickerSignature(enabledAgents);
      if (!selectedNewChatAgent || !enabledAgents.some((a) => a.agent_type === selectedNewChatAgent)) {
        const preferred = enabledAgents.find((a) => matchAgentGijinka(a.agent_type));
        selectedNewChatAgent = (preferred || enabledAgents[0])?.agent_type || null;
      }
      if (selectedNewChatFolderId == null) {
        selectedNewChatFolderId =
          resolveFolderForAgent(selectedNewChatAgent) ?? projectFolders[0]?.id ?? TEMP_CHAT_FOLDER_ID;
      }
      const isTempChat = selectedNewChatFolderId === TEMP_CHAT_FOLDER_ID;
      const curFolder = isTempChat
        ? null
        : projectFolders.find((f) => f.id === selectedNewChatFolderId) || null;
      syncNewChatHeaderAndNav();

      const renderPillButtonsHtml = (curAgent) =>
        enabledAgents.length
          ? enabledAgents
              .map((a) => {
                const isAct = a.agent_type === curAgent;
                const isLive = Boolean(a.liveGroup);
                const statusTip = a.builtin ? (a.available ? "Aureole · 模型网关" : "请先配置模型网关") : isLive
                  ? "终端已就绪"
                  : a.available
                    ? "发送时自动启动终端"
                    : a.magpieConnected
                      ? "Magpie 已接入 · 需本机 CLI 或在插件设置指定路径"
                      : "未检测到本地 CLI · 可在设置中关闭或配置路径";
                return `
                  <button class="agent-pill-btn ${isAct ? "is-active" : ""} ${!a.available && !isLive ? "is-uninstalled" : ""}" type="button" data-pick-agent="${escapeHtml(a.agent_type)}" aria-label="${escapeHtml(a.name)}" aria-pressed="${isAct}" title="${escapeHtml(`${a.name} · ${statusTip}`)}">
                    <span class="agent-pill-icon-wrap">
                      ${agentSvg(a.agent_type, customAgentIconByType)}
                      ${isLive ? `<span class="agent-pill-dot"></span>` : ""}
                    </span>
                    <span class="agent-pill-label">${escapeHtml(a.name)}</span>
                  </button>
                `;
              })
              .join("")
          : `<span class="account-note" style="padding:2px 10px;">当前无已启用 Agent</span>`;

      subpanelPaneEl.innerHTML = `
        <div class="new-chat-stage">
          <div class="new-chat-agent-head">
            <div class="new-chat-identity" aria-live="polite"></div>
            <div class="agent-pill-switcher" id="new-chat-agent-pills" role="group" aria-label="切换 Agent">${renderPillButtonsHtml(selectedNewChatAgent)}</div>
          </div>

          <form class="new-chat-box" id="new-chat-form">
            <div class="harness-composer-card" style="width:100%;">
              <textarea class="harness-textarea" name="prompt" id="new-chat-prompt" aria-label="消息" rows="3" placeholder="向 ${escapeHtml(agentDisplayName(selectedNewChatAgent, agentsCatalog))} 发送消息，输入 / 查看命令" ${enabledAgents.length ? "" : "disabled"}></textarea>
              <div class="harness-composer-foot" id="new-chat-composer-foot" data-fit="0">
                <div class="composer-foot-left">
                  <div class="model-picker-wrap" id="new-chat-model-picker"></div>
                  <div class="composer-agent-slot" id="new-chat-agent-composer-slot" hidden></div>
                </div>
                <div class="composer-foot-right">
                  <div class="composer-context-wrap" id="new-chat-context-ring"></div>
                  <div class="composer-telemetry-wrap" id="new-chat-telemetry-capsule"></div>
                  <button class="send-circle-btn" type="submit" title="发送消息" ${enabledAgents.length ? "" : "disabled"}>
                    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2">
                      <line x1="22" y1="2" x2="11" y2="13" />
                      <polygon points="22 2 15 22 11 13 2 9 22 2" />
                    </svg>
                  </button>
                </div>
              </div>
              <div class="new-chat-meta-row">
                <div class="new-chat-folder-select">
                  <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/></svg>
                  <div id="new-chat-folder-host"></div>
                </div>
                <span id="new-chat-branch"></span>
                <button type="button" class="meta-action-btn" data-pro-only id="new-chat-trees" title="管理 Git 工作树">工作树</button>
                <select class="new-chat-access" hidden></select>
                <button type="button" class="meta-action-btn ${isTempChat ? "is-active" : ""}" id="btn-new-chat-temp-toggle" title="切换临时聊天">临时聊天</button>
                <button type="button" class="meta-action-btn" id="btn-new-chat-create-project" title="选择已有文件夹或新建文件夹">+ 添加文件夹</button>
                <span id="new-chat-msg" role="status"></span>
              </div>
            </div>
          </form>
        </div>
      `;

      const form = subpanelPaneEl.querySelector("#new-chat-form");
      const promptEl = subpanelPaneEl.querySelector("#new-chat-prompt");
      // This form is rebuilt on navigation. A folder/agent change is an
      // explicit retargeting of the same new-chat draft, not a new session.
      promptEl.value = newChatDraft;
      promptEl.addEventListener("input", () => {
        newChatDraft = promptEl.value;
        maybeShowSlashMenu(promptEl);
        maybeShowMentionMenu(promptEl);
      });
      if (creatingChat) form.querySelector(".send-circle-btn").disabled = true;
      const pillsHost = subpanelPaneEl.querySelector("#new-chat-agent-pills");
      const newChatPickerHost = subpanelPaneEl.querySelector("#new-chat-model-picker");

      function renderSelectedAgent() {
        paintAccess(subpanelPaneEl.querySelector(".new-chat-access"), selectedNewChatAgent);
        paintComposerSlot(subpanelPaneEl.querySelector("#new-chat-agent-composer-slot"), selectedNewChatAgent);
        attachments.bind(promptEl, NEW_FILES, selectedNewChatAgent);
        const stageEl = subpanelPaneEl.querySelector(".new-chat-stage");
        const activeKey = catalogKey(selectedNewChatAgent) || "";
        if (stageEl) stageEl.dataset.activeAgent = activeKey;
        const agent = enabledAgents.find((a) => a.agent_type === selectedNewChatAgent);
        if (!agent) return;
        const identityEl = subpanelPaneEl.querySelector(".new-chat-identity");
        const ui = resolveAgentDef(activeKey)?.ui;
        identityEl.innerHTML = ui?.newChatIdentity?.({ name: escapeHtml(agent.name), subtitle: "", live: agent.liveGroup }) || `
            <strong>${escapeHtml(agent.name)}</strong>`;
      }

      function wireAgentPillClicks() {
        if (!pillsHost) return;
        for (const btn of pillsHost.querySelectorAll("[data-pick-agent]")) {
          btn.addEventListener("click", () => {
            selectNewChatAgent(btn.dataset.pickAgent);
            pillsHost.querySelector(".is-active")?.focus({ preventScroll: true });
          });
        }
      }

      function mountNewChatPicker() {
        if (!newChatPickerHost || !selectedNewChatAgent) return;
        const agentType = selectedNewChatAgent;
        const options = catalogModelOptions(agentType);
        const { model: effectiveModel, thinking: effectiveThinking, contextWindow: effectiveContextWindow } = deckSelection(agentType);
        draftHypernovaPicker = mountModelThinkingPopover(newChatPickerHost, {
          options,
          agent: agentType,
          currentModel: effectiveModel,
          currentThinking: effectiveThinking,
          currentContextWindow: effectiveContextWindow,
          hypernova: catalogKey(agentType) === "native" ? hypernova.draftPicker() : null,
          onChange: (model, think, { contextWindow = null } = {}) => {
            selectedDeckModelByAgent.set(agentType, model || null);
            selectedDeckThinkingByAgent.set(agentType, think || null);
            selectedDeckContextByAgent.set(agentType, contextWindow || null);
            renderTelemetryCapsule(subpanelPaneEl.querySelector("#new-chat-telemetry-capsule"), agentType, model);
          },
        });
        if (!isAgentCatalogLoaded(agentType)) {
          loadAgentCatalog(agentType).then(() => {
            if (!newChatPickerHost.isConnected || selectedNewChatAgent !== agentType) return;
            mountNewChatPicker();
            renderTelemetryCapsule(subpanelPaneEl.querySelector("#new-chat-telemetry-capsule"), agentType, deckSelection(agentType).model);
          });
        }
      }

      function selectNewChatAgent(nextAgentType) {
        if (!nextAgentType || nextAgentType === selectedNewChatAgent) return;
        selectedNewChatAgent = nextAgentType;
        renderSelectedAgent();
        pillsHost.innerHTML = renderPillButtonsHtml(nextAgentType);
        wireAgentPillClicks();
        promptEl.placeholder = `向 ${agentDisplayName(nextAgentType, agentsCatalog)} 发送消息，输入 / 查看命令`;
        mountNewChatPicker();
        renderTelemetryCapsule(subpanelPaneEl.querySelector("#new-chat-telemetry-capsule"), nextAgentType, deckSelection(nextAgentType).model);
      }

      renderSelectedAgent();
      wireAgentPillClicks();
      syncModelPicker = mountNewChatPicker;
      mountNewChatPicker();
      observeComposerFit(subpanelPaneEl.querySelector("#new-chat-composer-foot"));
      renderTelemetryCapsule(subpanelPaneEl.querySelector("#new-chat-telemetry-capsule"), selectedNewChatAgent, deckSelection(selectedNewChatAgent).model);
      const folderHost = subpanelPaneEl.querySelector("#new-chat-folder-host");
      const tempToggleBtn = subpanelPaneEl.querySelector("#btn-new-chat-temp-toggle");
      const createProjBtn = subpanelPaneEl.querySelector("#btn-new-chat-create-project");
      const branchEl = subpanelPaneEl.querySelector("#new-chat-branch");
      subpanelPaneEl.querySelector("#new-chat-trees").onclick = () => switchSubView("trees");

      function applyFolderSelectionUi(id, { persist = true } = {}) {
        selectedNewChatFolderId = id;
        syncProjectTools();
        if (persist && selectedNewChatAgent && id) {
          saveAgentFolderChoice(selectedNewChatAgent, id);
        }
        const folder = projectFolders.find((f) => f.id === id);
        const isTemp = id === TEMP_CHAT_FOLDER_ID;
        branchEl.textContent = isTemp ? "" : folder?.path || "请选择文件夹";
        branchEl.title = branchEl.textContent;
        subpanelPaneEl.querySelector(".new-chat-meta-row")?.classList.toggle("is-temp", isTemp);
        tempToggleBtn.classList.toggle("is-active", isTemp);
        tempToggleBtn.setAttribute("aria-pressed", String(isTemp));
        syncNewChatHeaderAndNav();
      }

      // History may arrive while the composer is already open. Update just the
      // directory picker, keeping the draft and the selected model intact.
      let folderPickerCtrl;
      let lastFolderId = curFolder?.id;
      syncFolderPicker = () => {
        const options = [
          { value: TEMP_CHAT_FOLDER_ID, label: "临时聊天" },
          ...projectFolders.map((f) => ({ value: f.id, label: f.name, sub: f.path })),
        ];
        if (!options.some((opt) => opt.value === selectedNewChatFolderId)) {
          options.unshift({ value: "", label: "请选择文件夹" });
          selectedNewChatFolderId = "";
        }
        folderPickerCtrl = mountPopoverSelect(folderHost, {
          value: selectedNewChatFolderId,
          options,
          compact: true,
          searchable: projectFolders.length > 5,
          dropDirection: "up",
          onChange: (id) => applyFolderSelectionUi(id, { persist: true }),
        });
        applyFolderSelectionUi(selectedNewChatFolderId, { persist: false });
      };
      syncFolderPicker();
      tempToggleBtn.addEventListener("click", () => {
        const isTemp = selectedNewChatFolderId === TEMP_CHAT_FOLDER_ID;
        if (!isTemp) lastFolderId = selectedNewChatFolderId;
        const previous = projectFolders.find((f) => f.id === lastFolderId) || projectFolders[0];
        const next = isTemp && previous ? previous.id : TEMP_CHAT_FOLDER_ID;
        folderPickerCtrl.setValue(next);
        applyFolderSelectionUi(next, { persist: true });
      });
      createProjBtn?.addEventListener("click", () => openAddFolderModal());

      promptEl.addEventListener("keydown", (e) => {
        if (e.isComposing || e.keyCode === 229 || e.repeat || mentionKey(promptEl, e) || slashKey(promptEl, e)) return;
        if (isSendKey(e)) {
          e.preventDefault();
          form.requestSubmit();
        }
      });

      form.addEventListener("submit", async (e) => {
        e.preventDefault();
        const bypassSlash = form.dataset.bypassSlash === "1";
        delete form.dataset.bypassSlash;
        if (!bypassSlash && executeSlash(promptEl)) return;
        const original = promptEl.value;
        const text = original.trim();
        const msgEl = form.querySelector("#new-chat-msg");
        const submitBtnEl = form.querySelector(".send-circle-btn");
        const files = attachments.snapshot(NEW_FILES);
        if (!files) return;
        if ((!text && !files.length) || !selectedNewChatAgent || creatingChat || submitBtnEl?.disabled) return;
        creatingChat = true;
        msgEl.style.color = "var(--ink-soft)";
        msgEl.textContent = "正在创建会话...";
        if (submitBtnEl) submitBtnEl.disabled = true;
        try {
          const agent = selectedNewChatAgent;
          const approvalMode = permissionFor(agent);
          const folderIdAtSubmit = selectedNewChatFolderId;
          const isTemp = selectedNewChatFolderId === TEMP_CHAT_FOLDER_ID;
          const folder = isTemp ? null : projectFolders.find((f) => f.id === selectedNewChatFolderId);
          // Do not block new-chat submission on slow CLI catalog probing; warm it in background.
          if (!isAgentCatalogLoaded(agent)) void loadAgentCatalog(agent);
          const { model, thinking } = deckSelection(agent);
          const hnDraft = catalogKey(agent) === "native" ? hypernova.draft() : null;
          if (hnDraft?.enabled && !model) throw new Error("Hypernova 需要先选择模型");
          const targetDir = await resolveTargetWorkingDir(isTemp, folder);
          const session = await api.herdrAgentCreate(agent, targetDir || null, Array.from(text.split(/\r?\n/)[0] || files[0]?.name || "").slice(0,60).join("") || null, model, thinking);
          if (!session?.id) throw new Error("创建会话失败");
          if (hnDraft?.enabled) {
            // First send must not race the configuration or silently fall
            // back to normal mode if configuration fails.
            try { await hypernova.configureNew(session.id,hnDraft); }
            catch (error) { registerChat(session); renderSidebar(); throw error; }
            hypernova.clearDraft();
          }
          if (folderIdAtSubmit) saveAgentFolderChoice(agent, folderIdAtSubmit);
          if (!isTemp && targetDir) rememberDir(targetDir);
          attachments.consume(NEW_FILES, files);
          const unchanged = newChatDraft === original;
          if (unchanged) {
            newChatDraft = "";
            const current = subpanelPaneEl.querySelector("#new-chat-prompt");
            if (current) current.value = "";
          }
          msgEl.textContent = "";
          registerChat(session);
          // Seed empty detail cache immediately so switching to the new chat renders synchronously without waiting for disk/transcript round-trips.
          if (!detailsBySessionId.has(session.id)) {
            detailsBySessionId.set(session.id, {
              ...session,
              messages: [],
              loaded: true,
            });
          }
          renderSidebar();
          // Start streaming immediately before awaiting secondary UI refreshes.
          const sendPromise = sendChatMessage(session.id, text, null, { files, approvalMode });
          // A slow create must not steal focus back from another conversation.
          if (unchanged && activeSubView === "new_chat" && form.isConnected &&
              selectedNewChatFolderId === folderIdAtSubmit && selectedNewChatAgent === agent) {
            void selectSession(session.id);
          }
          void sendPromise;
        } catch (err) {
          const currentMsg = subpanelPaneEl.querySelector("#new-chat-msg");
          if (currentMsg) {
            currentMsg.style.color = "var(--danger)";
            currentMsg.textContent = String(err?.message || err);
          }
        } finally {
          creatingChat = false;
          const current = subpanelPaneEl.querySelector("#new-chat-form .send-circle-btn");
          if (current) current.disabled = !getEnabledAgents().length;
        }
      });
      return;
    }

    subpanelPaneEl.innerHTML = `<div class="subpanel-inner"><div class="empty-state">未知视图</div></div>`;
  }

  // Terminal panes: prefer the agent's own transcript (Alma-style), fall back
  // to the rendered screen when no transcript file can be matched.
  // Addresses are routing labels. Keep detached drafts and their attachments
  // under the backend identity, even when the address is immediately reused.
  const parkedTerminals = new Map();
  let terminalSequence = 0;
  let activeWatch = null;
  let watchTransition = Promise.resolve();
  function currentTerminal(sid, instance) {
    return store.herdr.sessions.find(s => s.id === sid && s.instance_id === instance);
  }

  function updateTerminalRows(next) {
    const previous = store.herdr.sessions;
    const continuing = new Set();
    const counts = new Map();
    for (const s of next) counts.set(s.instance_id, (counts.get(s.instance_id) || 0) + 1);
    for (const old of previous) {
      const sid = old.id;
      const current = next.find(s => s.id === sid);
      if (current && old.instance_id && current.instance_id === old.instance_id && current.project === old.project && counts.get(old.instance_id) === 1) {
        continuing.add(sid);
        if (current.is_live !== old.is_live) {
          transcriptRefreshing.delete(sid);
          controls.clearTerminal(sid);
        }
        continue;
      }
      sendingTerminals.delete(sid);
      const key = "detached-terminal:" + (++terminalSequence);
      const value = composerSid === sid ? promptInput.value : drafts.get(sid);
      if (value) drafts.set(key, value);
      drafts.delete(sid);
      attachments.move(sid, key);
      const logs = store.herdr.logsBySession.get(sid);
      if (old.instance_id && (value || attachments.has(key) || logs?.length)) {
        parkedTerminals.set(old.instance_id, {key, logs, project: old.project});
      }
      store.herdr.logsBySession.delete(sid);
      detailsBySessionId.delete(sid);
      transcriptInfoBySessionId.delete(sid);
      transcriptRefreshing.delete(sid);
      controls.clearTerminal(sid);
      if (loadingDetailId === sid) loadingDetailId = null;
      if (composerSid === sid) bindComposer(null);
    }
    store.herdr.sessions = next;
    for (const s of next) {
      if (continuing.has(s.id) || !s.instance_id || counts.get(s.instance_id) !== 1) continue;
      const parked = parkedTerminals.get(s.instance_id);
      if (!parked || parked.project !== s.project) continue;
      if (drafts.has(parked.key)) drafts.set(s.id, drafts.get(parked.key));
      drafts.delete(parked.key);
      attachments.move(parked.key, s.id);
      if (parked.logs) store.herdr.logsBySession.set(s.id, parked.logs);
      parkedTerminals.delete(s.instance_id);
    }
    if (activeWatch && !currentTerminal(activeWatch.sid, activeWatch.instance)?.is_live) {
      const stale = activeWatch;
      activeWatch = null;
      subscribedSessionId = null;
      store.herdr.wsStatus = "idle";
      api.unsubscribeHerdrStream(stale.id).catch(() => {});
    }
  }

  function replaceTerminalScreen(sid, detail) {
    // The new screen already contains previous watch deltas. Preserve user
    // commands, transport warnings and upload confirmations as separate rows.
    const logs = store.herdr.logsBySession.get(sid);
    if (logs) store.herdr.logsBySession.set(sid, logs.filter(e => e.kind !== "assistant" || !e.raw?.watch_id));
    detailsBySessionId.set(sid, detail);
  }

  async function loadTerminalDetail(sessionId) {
    const session = store.herdr.sessions.find(s => s.id === sessionId);
    if (!session || !session.instance_id || transcriptRefreshing.has(sessionId)) return;
    const instance = session.instance_id;
    const request = {};
    transcriptRefreshing.set(sessionId, request);
    const current = () => transcriptRefreshing.get(sessionId) === request &&
      currentTerminal(sessionId, instance)?.is_live === session.is_live;
    try {
      const info = await api.getHerdrTranscript(sessionId, instance).catch(() => null);
      if (!current()) return;
      const wasTranscript = transcriptInfoBySessionId.get(sessionId)?.available;
      if (info?.available && info.detail) {
        transcriptInfoBySessionId.set(sessionId, info);
        detailsBySessionId.set(sessionId, info.detail);
        const row = currentTerminal(sessionId, instance);
        row.activity = info.activity || row.activity || "";
        if (info.detail.model) row.model = info.detail.model;
        return;
      }
      // A failed lookup cannot demote a previously valid transcript.
      if (!info && wasTranscript && session.is_live) return;
      transcriptInfoBySessionId.set(sessionId, info || {available:false});
      if (wasTranscript || !detailsBySessionId.has(sessionId) || (!session.is_live && !detailsBySessionId.get(sessionId)?.finalScreenRead)) {
        const detail = await api.getHerdrConversation(sessionId, instance);
        if (!current() || request.screenReceived || detail?.id !== sessionId) return;
        replaceTerminalScreen(sessionId, detail);
        if (!session.is_live) detail.finalScreenRead = true;
      }
    } catch (err) {
      if (current() && !detailsBySessionId.has(sessionId)) {
        appendLog(sessionId, {kind:"error", content:"加载会话记录失败：" + String(err?.message || err), timestamp_ms:Date.now()});
      }
    } finally {
      if (transcriptRefreshing.get(sessionId) === request) transcriptRefreshing.delete(sessionId);
    }
  }

  let resumeKey = lib.prefs.last;
  let registryReady = false;
  const changedHistory = new Map();
  const refreshingHistory = new Set();
  function detectHistoryChanges(next) {
    if (!historySessions.length) return;
    const latest = data => {
      const byKey = new Map();
      for (const h of data) {
        const key = conversationKey(h,"past:"+h.id);
        if (!byKey.has(key) || byKey.get(key).updated_at < h.updated_at) byKey.set(key,h);
      }
      return byKey;
    };
    const before = latest(historySessions);
    for (const [key,h] of latest(next)) {
      const old = before.get(key);
      if (!old || (old.path === h.path && old.updated_at === h.updated_at)) continue;
      const ids = ["past:"+old.id,"past:"+h.id];
      for (const s of store.herdr.agentSessions) if (conversationKey(s,s.id) === key) ids.push(s.id);
      for (const sid of ids) {
        if (detailsBySessionId.has(sid) || chatHistoryLoaded.has(sid) || loadingDetailId === sid) {
          changedHistory.set(sid,h);
        }
      }
    }
  }
  // Never replay a native transcript over turns held in the active queue or
  // log, or close an editor just because another app appended to the file.
  function canReplaceHistory(sid) {
    return !readingEarlier.has(sid) && !controls.active(sid) && !queues.has(sid) &&
      !store.herdr.logsBySession.get(sid)?.length && loadingDetailId !== sid &&
      !(feed?.sid === sid && chatPaneEl.querySelector(".msg-edit-input"));
  }
  async function updateChangedHistory(sid) {
    const source = changedHistory.get(sid);
    if (!source || refreshingHistory.has(sid) || !canReplaceHistory(sid)) return;
    const managed = sid.startsWith("chat-");
    const cache = managed ? chatHistoryDetailBySessionId : detailsBySessionId;
    const old = cache.get(sid);
    const limit = old?.page?.next_limit ? Math.max(400,old.page.next_limit-400) : Math.max(400,old?.turns?.length || 0);
    refreshingHistory.add(sid);
    try {
      const res = managed ? await api.getChatTranscript(sid,limit) : await api.getAgentSession(source.path,limit);
      if (source !== changedHistory.get(sid) || old !== cache.get(sid) || !canReplaceHistory(sid)) return;
      if (!res?.available || !res.detail) return;
      if (res.session_id && source.session_id && res.session_id !== source.session_id) return;
      changedHistory.delete(sid);
      readFailures.delete(sid);
      cache.set(sid,{...res.detail,page:res.page,historyPath:res.path || source.path});
      if (activeSubView === "chat" && store.herdr.selectedSessionId === sid) renderConversation();
    } catch { /* Retain the last good snapshot. Retry on the next scan. */ }
    finally { refreshingHistory.delete(sid); }
  }
  function visitSession(sid,automatic) {
    if (!automatic) resumeKey = "";
    const item = sessionFor(sid);
    if (!item) return;
    const key = conversationKey(item,sid);
    if (key === resumeKey) resumeKey = "";
    if (!automatic || !resumeKey && !lib.manualUnread.has(key)) lib.visit(key);
    library.visit(key);
  }
  function migrateSession(old,next) {
    if (!next) return;
    const from = old ? conversationKey(old,old.id) : next.id, to = conversationKey(next,next.id);
    if (from !== next.id || from === to) return;
    // If the previous process quit mid-turn, its saved preferences may
    // still refer to the panel ID after startup repaired the binding.
    if (!old && from !== resumeKey && !lib.prefs.recent.includes(from) && !lib.prefs.chats.includes(from) &&
        !lib.owners.has(from) && !lib.archived.has(from) && !lib.unread.has(from) && !titleAlias(from)) return;
    lib.migrate(from,to);
    library.migrate(from,to);
    if (resumeKey === from) resumeKey = to;
    const alias = titleAlias(from);
    if (alias) {
      if (!titleAlias(to)) localStorage.setItem("herdr.title."+to,alias);
      localStorage.removeItem("herdr.title."+from);
      titleCache.delete(from);
      titleCache.delete(to);
    }
  }
  // Update the stable chat in place. Queues, drafts, approvals and stream
  // events still belong to its panel ID throughout the first turn.
  function bindNativeSession(sid, nativeId) {
    if (!sid?.startsWith("chat-") || !nativeId || nativeId.startsWith("hub-")) return false;
    const current = store.herdr.agentSessions.find(s => s.id === sid);
    if (!current || current.agent_session_id && !current.agent_session_id.startsWith("hub-")) return false;
    migrateSession(current, {...current, agent_session_id:nativeId});
    current.agent_session_id = nativeId;
    sessionRevision++; // Ignore older registry reads still in flight.
    return true;
  }
  function readWhenVisible() {
    const row = libraryRows().find(r => reading(r) && r.unread && !lib.manualUnread.has(r.key));
    if (row) {lib.mark(row.key,false);lib.save();scheduleSidebar();}
  }
  window.addEventListener("focus",readWhenVisible);
  document.addEventListener("visibilitychange",readWhenVisible);

  function syncRightPanelsForSession(sid) {
    const cleanSid = String(sid || "").trim();
    const termSession = store.herdr.sessions.find((s) => s.id === cleanSid);
    const cwd = projectForChanges(cleanSid) || termSession?.project || "";
    const sessionObj = sessionFor(cleanSid);
    const title = sessionObj ? conversationTitle(sessionObj, cleanSid) : activeTitleEl?.textContent || cleanSid;
    syncSessionLumenIfOpen(container.querySelector("#lumen-session-btn"), cleanSid, cwd, title);
    if (isGalaxiaPluginActive()) galaxia?.sync();
  }

  async function selectSession(sessionId,automatic=false) {
    if (sessionId?.startsWith("past:")) return selectPastSession(sessionId,automatic);
    store.herdr.selectedSessionId = sessionId;
    visitSession(sessionId,automatic);
    switchSubView("chat");
    if (!automatic) projectLayout.showMain();
    renderSidebar();
    syncRightPanelsForSession(sessionId);
    if (String(sessionId || "").startsWith("chat-")) {
      if (!chatHistoryLoaded.has(sessionId) && !(store.herdr.logsBySession.get(sessionId) || []).length) {
        chatHistoryLoaded.add(sessionId);
        return api
          .getChatTranscript(sessionId)
          .then((res) => {
            if (res?.available && res.detail) {
              chatHistoryDetailBySessionId.set(sessionId, {...res.detail, page: res.page});
            } else {
              const saved = store.herdr.agentSessions.find(s => s.id === sessionId)?.agent_session_id;
              if (saved && !saved.startsWith("hub-")) readFailures.add(sessionId);
            }
          })
          .catch(() => readFailures.add(sessionId))
          .finally(() => {
            if (store.herdr.selectedSessionId === sessionId) renderConversation();
          });
      }
      return updateChangedHistory(sessionId);
    }
    const session = store.herdr.sessions.find((s) => s.id === sessionId);
    if (session && !detailsBySessionId.has(sessionId)) {
      loadingDetailId = sessionId;
      renderConversation();
      try {
        await loadTerminalDetail(sessionId);
      } finally {
        if (loadingDetailId === sessionId) loadingDetailId = null;
        if (store.herdr.selectedSessionId === sessionId) renderConversation();
      }
    }

    if (session?.is_live && currentTerminal(sessionId, session.instance_id)?.is_live) await watchTerminal(sessionId);
  }

  async function watchTerminal(sessionId) {
    const row = store.herdr.sessions.find(s => s.id === sessionId);
    if (!row?.is_live || !row.instance_id || store.herdr.selectedSessionId !== sessionId ||
        (subscribedSessionId === sessionId && activeWatch?.instance === row.instance_id)) return;
    const watch = {sid:sessionId, instance:row.instance_id, id:Array.from(crypto.getRandomValues(new Uint32Array(4))).join('-')};
    activeWatch = watch;
    subscribedSessionId = sessionId;
    store.herdr.wsStatus = "connecting";
    wsTagEl.textContent = "STREAM: connecting";
    renderConversation();
    try {
      // Serialize starts so an older delayed invoke cannot replace a newer
      // stream in the backend. Superseded starts never reach the transport.
      watchTransition = watchTransition.catch(() => {}).then(() => {
        if (activeWatch === watch) return api.subscribeHerdrStream(sessionId, watch.instance, watch.id);
      });
      await watchTransition;
    } catch (err) {
      if (activeWatch !== watch) return;
      activeWatch = null;
      subscribedSessionId = null;
      store.herdr.wsStatus = "error";
      wsTagEl.textContent = "STREAM: error";
      appendLog(sessionId, {kind:"error", content:String(err?.message || err), timestamp_ms:Date.now()});
      renderConversation();
    }
  }

  async function selectPastSession(sessionId,automatic=false) {
    store.herdr.selectedSessionId = sessionId;
    visitSession(sessionId,automatic);
    switchSubView("chat");
    if (!automatic) projectLayout.showMain();
    renderSidebar();
    syncRightPanelsForSession(sessionId);
    if (detailsBySessionId.has(sessionId)) return updateChangedHistory(sessionId);
    const entry = historySessions.find((h) => `past:${h.id}` === sessionId);
    if (!entry) return;
    loadingDetailId = sessionId;
    renderConversation();
    try {
      const res = await api.getAgentSession(entry.path);
      if (res?.available && res.detail) {
        detailsBySessionId.set(sessionId, {...res.detail, page: res.page,historyPath:entry.path});
      }
    } catch (err) {
      console.error("load past session failed", err);
    } finally {
      if (loadingDetailId === sessionId) loadingDetailId = null;
      if (store.herdr.selectedSessionId === sessionId) renderConversation();
    }
  }

  function removePendingEntry(sid, pending) {
    const list = store.herdr.logsBySession.get(sid);
    if (!list) return;
    const idx = list.indexOf(pending);
    if (idx >= 0) list.splice(idx, 1);
  }

  // One in-flight turn per conversation, including non-streaming adapters.
  async function sendChatMessage(sid, text, editedEntry = null, { onAccepted, selection, approvalMode, planAcceptance, files = editedEntry?.files || [], routeAttempted = [] } = {}) {
    if (controls.active(sid) || activeStreams.has(sid) || (!text.trim() && !files.length)) return false;
    if (!text.trim()) text = "请查看附件。";
    const past = sid.startsWith("past:");
    const session = past ? historySessions.find((h) => `past:${h.id}` === sid)
      : store.herdr.agentSessions.find((s) => s.id === sid);
    if (!session || (past && !detailsBySessionId.has(sid))) return;
    onAccepted?.();
    const logs = store.herdr.logsBySession.get(sid) || [];
    // Retry a failed prompt in place, without stacking identical errors.
    const retrying = editedEntry && editedEntry === logs.at(-2) &&
      logs.at(-1)?.retryPrompt === editedEntry && text === editedEntry.content && files === editedEntry.files;
    const prompt = retrying ? editedEntry : { kind: "prompt", content: text, files, timestamp_ms: Date.now() };
    const pending = { kind: "assistant", content: "", speed: "", thinking: "", tools: [], parts: [], _pending: true, timestamp_ms: Date.now() };
    if (projectForChanges(sid)) resetTrailIntents();
    const stream = { entry: pending, cwd: session.cwd, staging: files.length > 0 };
    activeStreams.set(sid, stream);
    scheduleSidebar();
    controls.badges();
    if (retrying) logs.pop();
    else appendLog(sid, prompt);
    appendLog(sid, pending);
    if (store.herdr.selectedSessionId === sid && activeSubView === "chat") renderConversation();
    let resolvedModel = session.model || "", failover = null, dispatched = false;
    try {
      const state = past ? { id: sid, agent: session.agent, model: detailsBySessionId.get(sid)?.model || session.model } : session;
      if (!isAgentCatalogLoaded(session.agent)) await loadAgentCatalog(session.agent);
      const { model, thinking, contextWindow } = selection || composerSelection(state);
      resolvedModel = model || resolvedModel;
      const extra = files.length ? [await stageFiles(files, session.agent, false, () => stream.cancelled)] : [];
      approvalMode ??= permissionFor(session.agent);
      const effectiveApproval = approvalMode !== "inherit" ? approvalMode : null;
      if (effectiveApproval) {
        if (!extra.length) extra.push(null);
        extra.push(effectiveApproval);
      }
      stream.staging = false;
      if (stream.cancelled) throw new Error("本轮已停止。附件准备已取消，未向代理发送消息。");
      if (files.length) controls.paint();
      dispatched = true;
      const res = past ? await api.continueAgentSession(session.path, text, model, thinking, ...extra)
        : planAcceptance ? await api.herdrAgentSend(sid, text, model, thinking, null, approvalMode, planAcceptance, contextWindow)
          : await api.herdrAgentSend(sid, text, model, thinking, extra[0] || null, effectiveApproval, null, contextWindow);
      if (res?.mode === "approval-denied" && queues.has(sid)) paused.add(sid);
      const reply = String(res?.reply ?? "");
      if (!reply.trim()) throw new Error("没有收到回复，请检查模型和连接后重试。");
      removePendingEntry(sid, pending);
      // Commit a replacement only after success. Never truncate later turns.
      const index = logs.indexOf(editedEntry);
      if (index >= 0 && editedEntry.kind === "prompt" && logs[index + 2] === prompt &&
          ["assistant", "error"].includes(logs[index + 1]?.kind)) logs.splice(index, 2);
      const meta = {
        agent: session.agent || "",
        model: res.actual_model || model,
        thinking: res.actual_thinking || thinking,
        thinking_text: res.thinking_text || pending.thinking,
        cost: res.cost_usd,
        tools: pending.tools.length ? pending.tools : (res.tools || []).filter(Boolean),
        tokens: res.tokens_out,
        contextUsage: res.context_usage,
        tps: res.tok_per_sec,
      };
      const diskFiles = res.trail_files || pending.trailFiles;
      if (diskFiles?.length) {
        meta.trailFiles = diskFiles;
        meta.trailCwd = session.cwd;
      }
      if (store.activeView === "herdr" && projectForChanges(sid)) {
        const tools = withTrailFiles(meta.tools, diskFiles, session.cwd);
        updateTurnChanges(session.cwd, extractTurnChanges(tools, session.cwd), { autoFollow: !stream.view?.changesShown });
      }
      meta.parts = finishParts(pending, reply, meta);
      const content = meta.parts.filter(p => p.kind === "text").map(p => p.text).join("\n\n");
      const completedAt = Date.now();
      appendLog(sid, { kind: "assistant", content, raw: { agent_meta: meta }, timestamp_ms: completedAt });
      historyLoadedAt = 0;
      let predictionTarget = session;
      if (past) {
        session.updated_at = completedAt;
      } else {
        sessionRevision++;
        const current = store.herdr.agentSessions.find((s) => s.id === sid) || session;
        current.updated_ms = completedAt;
        current.model = model;
        current.thinking = thinking;
        if (res.agent_session_id) {
          migrateSession(current,{...current,agent_session_id:res.agent_session_id});
          current.agent_session_id = res.agent_session_id;
        }
        if (res.title && res.title !== current.title) {
          current.title = res.title;
          if (sid === store.herdr.selectedSessionId && activeTitleEl) {
            activeTitleEl.textContent = res.title;
          }
          renderList();
        }
        predictionTarget = current;
      }
      if (res?.mode !== "approval-denied") {
        queueMicrotask(() => {
          void requestComposerPrediction(sid, predictionTarget, meta);
        });
      }
      return true;
    } catch (err) {
      if (dispatched && !past && !planAcceptance && !stream.cancelled) {
        const routing=getService("chat-routing");
        failover=routing?.next?.({key:conversationKey(session,sid),agent:session.agent,model:resolvedModel,
          error:String(err?.message||err),attempted:routeAttempted}) || null;
      }
      if (queues.has(sid)) paused.add(sid);
      removePendingEntry(sid, pending);
      appendLog(sid, {
        kind: "error", content: String(err?.message || err), retryPrompt: planAcceptance ? undefined : prompt, timestamp_ms: Date.now(),
        agent: session.agent || "", model: resolvedModel,
        partial: pending.content || "",
        parts: pending.parts.filter(p => p.kind !== "tool" || pending.tools[p.index].phase === "end"),
        trailFiles: pending.trailFiles, trailCwd: session.cwd,
        finishedTools: pending.tools.map(t => t.phase === "end" ? t : null),
      });
      return false;
    } finally {
      activeStreams.delete(sid);
      if(failover){
        try {
          const next=await switchConversation(sid,failover.route,true);
          getService("chat-routing")?.bind?.(conversationKey(next,next.id),failover.groupId);
          return await sendChatMessage(next.id,text,null,{selection:{model:failover.route.model,thinking:failover.route.thinking},
            files,routeAttempted:failover.attempted});
        } catch(e) {
          appendLog(sid,{kind:"error",content:String(e?.message||e),timestamp_ms:Date.now()});
        }
      }
      queueMicrotask(() => drainQueue(sid));
      controls.badges();
      sidebarSig = "";
      notifyStore("herdr");
      renderSidebar();
      if (store.herdr.selectedSessionId === sid && activeSubView === "chat") renderConversation();
    }
  }

  function sessionFor(sid) {
    if (sid?.startsWith("past:")) {
      const h = historySessions.find(h => "past:" + h.id === sid);
      return h && {...h, id:sid, model:detailsBySessionId.get(sid)?.model || h.model};
    }
    return store.herdr.agentSessions.find(s => s.id === sid);
  }

  function canSteer(sid) {
    const agent = sessionFor(sid)?.agent;
    const run = controls.run(sid);
    if (catalogKey(agent) === "native" && sid && String(sid).startsWith("chat-")) {
      const hasActiveRun = Boolean(run && !run.stopping);
      const hasQuestions = pendingUserInputs.some(p => p.session_id === sid);
      return hasActiveRun || hasQuestions;
    }
    if (!run || run.stopping) return false;
    return agentSupportsSteer(agent, currentCapabilities(agent));
  }

  const composerSlotState = new WeakMap();
  function paintComposerSlot(slotEl, agent) {
    if (!slotEl) return;
    const key = catalogKey(agent) || "";
    const mountFn = key ? resolveAgentDef(key)?.ui?.mountComposerControl : null;
    const prev = composerSlotState.get(slotEl);
    if (typeof mountFn !== "function") {
      if (prev) {
        try { prev.cleanup?.(); } catch {}
        composerSlotState.delete(slotEl);
      }
      if (slotEl.childElementCount) slotEl.innerHTML = "";
      slotEl.hidden = true;
      return;
    }
    if (prev && prev.key === key && prev.mountFn === mountFn && slotEl.childElementCount > 0) {
      slotEl.hidden = false;
      return;
    }
    if (prev) {
      try { prev.cleanup?.(); } catch {}
    }
    slotEl.innerHTML = "";
    slotEl.hidden = false;
    const inner = document.createElement("div");
    slotEl.appendChild(inner);
    let cleanup = null;
    try {
      cleanup = mountFn(inner, {
        agent,
        agentKey: key,
        mountPopoverSelect,
        invokePlugin: (pluginId, command, params = {}) => api.pluginInvoke(pluginId, command, params),
      });
    } catch (err) {
      console.warn("Plugin composer slot failed", key, err);
      slotEl.innerHTML = "";
      slotEl.hidden = true;
      composerSlotState.delete(slotEl);
      return;
    }
    composerSlotState.set(slotEl, {
      key,
      mountFn,
      cleanup: typeof cleanup === "function" ? cleanup : null,
    });
  }

  function paintAccess(access, agent) {
    renderAccess(access, agentServiceKey(agent), currentCapabilities(agent));
  }
  function permissionFor(agent) {
    return agentPermissionFor(agent, currentCapabilities(agent));
  }
  window.addEventListener("chat-access-changed", () => controls.paint());
  function updateAction({sid, busy, live, run, staging, stopping, chat, past}) {
    const files = attachments.has(sid);
    const text = promptInput.value.trim();
    const stop = !text && !files && (run || live || staging);
    const direct = !!text && !files && !text.startsWith("/") && canSteer(sid);
    const preferSteer = direct && chatDisplay.busy === "steer";
    paintAccess(container.querySelector("#chat-permissions"), (chat || past)?.agent);
    paintComposerSlot(container.querySelector("#chat-agent-composer-slot"), (chat || past)?.agent);
    const freshAccess = subpanelPaneEl.querySelector(".new-chat-access");
    if (freshAccess) paintAccess(freshAccess, selectedNewChatAgent);
    paintComposerSlot(subpanelPaneEl.querySelector("#new-chat-agent-composer-slot"), selectedNewChatAgent);
    const action = stop ? "stop" : preferSteer ? "steer" : busy || queues.has(sid) ? "queue" : "send";
    const title = stop ? live ? "中断终端" : staging ? "取消发送" : "停止本轮"
      : action === "steer" ? "插话" : action === "queue" ? "加入队列" : live && files ? "上传到终端，不发送文字" : "发送消息";
    if (sendBtn.dataset.action !== action) {
      sendBtn.dataset.action = action;
      sendBtn.innerHTML = stop ? '<span class="stop-square"></span>' : action === "queue" ?
        '<svg width="17" height="17" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="2"><path d="M2 4h16M2 10h9M2 16h7M15 10v8m-4-4h8"/></svg>' : sendIcon;
    }
    if (sendBtn.title !== title || sendBtn.getAttribute("aria-label") !== title) {
      sendBtn.title = title;
      sendBtn.setAttribute("aria-label", title);
    }
    sendBtn.disabled = !sid || steering.has(sid) || (stop ? stopping || sendingTerminals.has(sid) :
      (!live && !chat && !past) || sendingTerminals.has(sid) || (busy && !text && !files) ||
      (!!past && !detailsBySessionId.has(sid)));
    const ready = canSteer(sid);
    steerBtn.hidden = true;
    if (sid === composerSid && queues.has(sid) && queueBox.dataset.steer !== String(ready)) paintQueue();
    steerBtn.disabled = !direct || steering.has(sid);
  }

  function paintQueue() {
    const sid = composerSid;
    const list = queues.get(sid);
    queueBox.dataset.steer = String(canSteer(sid));
    queueBox.hidden = !list?.length;
    queueBox.replaceChildren();
    if (!list?.length) return;
    const button = (parent, label, fn) => {
      const b = document.createElement("button");
      b.type = "button";
      b.className = "btn btn-sm";
      b.textContent = label;
      b.onclick = fn;
      b.disabled = steering.has(sid);
      parent.append(b);
    };
    if (paused.has(sid) && !controls.active(sid)) button(queueBox, "继续发送队列", () => {
      paused.delete(sid);
      drainQueue(sid);
    });
    list.forEach((item, i) => {
      const row = document.createElement("div");
      const label = document.createElement("span");
      label.title = [item.text, ...item.files.map(f => f.name)].filter(Boolean).join(" · ");
      label.textContent = `排队 ${i+1}　${label.title}`;
      row.append(label);
      button(row, "取回", () => {
        if (item.files.length && attachments.has(sid)) {
          return controls.setNotice(sid, "输入框中已有附件，请先发送或移除后再取回带附件的排队消息");
        }
        const hadDraft = Boolean(((sid === store.herdr.selectedSessionId && activeSubView === "chat" && composerSid === sid) ? promptInput.value : drafts.get(sid))?.trim());
        removeQueued(sid, item);
        if (item.files.length) attachments.restore(sid, item.files);
        restoreUnsentDraft(sid, item.text, hadDraft ? { notice: "已取回排队消息，并放在当前草稿前" } : undefined);
        promptInput.focus();
      });
      if (canSteer(sid) && !item.files.length) button(row, "插话", () => steer(item));
      queueBox.append(row);
    });
  }

  function removeQueued(sid, item) {
    const list = queues.get(sid)?.filter(q => q !== item);
    if (list?.length) queues.set(sid, list);
    else { queues.delete(sid); paused.delete(sid); }
    if (composerSid === sid) { paintQueue(); controls.paint(); }
  }

  function drainQueue(sid) {
    const item = queues.get(sid)?.[0];
    if (!item || paused.has(sid) || controls.active(sid) || steering.has(sid)) return;
    if (!sessionFor(sid)) { paused.add(sid); return; }
    void sendChatMessage(sid, item.text, null, {files:item.files, selection:item.selection, approvalMode:item.approvalMode,
      onAccepted: () => removeQueued(sid, item)});
  }

  async function steer(item = null, override) {
    const sid = composerSid;
    const draft = promptInput.value;
    const text = item?.text ?? override ?? draft.trim();
    if (!canSteer(sid) || steering.has(sid) || !text || (!item && attachments.has(sid))) {
      controls.setNotice(sid, "当前仅支持在运行中的代理对话里插入纯文本");
      return;
    }
    steering.add(sid);
    controls.paint();
    paintQueue();
    try {
      if (catalogKey(sessionFor(sid)?.agent) === "native") {
        await api.aureoleAddNote(sid, text);
        controls.setNotice(sid, `已插话补充：${text}`);
      } else {
        await api.steerHerdrTurn(sid, controls.run(sid).run_id, text);
      }
      if (item) removeQueued(sid, item);
      else if (drafts.get(sid) === draft) setDraft(sid, "");
    } catch (err) {
      if (item) paused.add(sid);
      controls.setNotice(sid, String(err?.message || err));
    } finally {
      steering.delete(sid);
      paintQueue();
      controls.paint();
      drainQueue(sid);
    }
  }
  steerBtn.onclick = () => chatDisplay.busy === "steer" ? handleSendPrompt(true) : steer();
  promptInput.closest(".harness-composer-card").addEventListener("attachment-change", () => controls.paint());

  async function handleSendPrompt(literal = false) {
    const sid = store.herdr.selectedSessionId;
    const original = promptInput.value;
    const text = original.trim();
    if (!sid || sid !== composerSid || sendingTerminals.has(sid)) return;
    clearComposerPrediction(sid, true);
    const files = attachments.snapshot(sid);
    if (!files || (!text && !files.length)) return;
    if (!literal && executeSlash(promptInput)) return;
    if (steering.has(sid)) return;

    if (!String(sid).startsWith("chat-") && !String(sid).startsWith("past:")) {
      const termSession = store.herdr.sessions.find((s) => s.id === sid);
      if (!termSession || !termSession.is_live || !termSession.instance_id) {
        appendLog(sid, {
          kind: "error",
          content: "历史终端只读，无法发送",
          timestamp_ms: Date.now(),
        });
        renderConversation();
        return;
      }
      const ticket = {};
      const ownsSend = () => sendingTerminals.get(sid) === ticket && currentTerminal(sid, termSession.instance_id);
      if (files.length) {
        // terminal.put returns an on-machine path, never a chat turn. Do not
        // paste paths or press Enter, even when the text draft is nonempty.
        sendingTerminals.set(sid, ticket);
        renderConversation();
        try {
          const ids = await stageFiles(files, termSession.agent, true);
          for (const [i, id] of ids.entries()) {
            if (!ownsSend()?.is_live) return;
            const result = await api.putAttachment(sid, id, termSession.instance_id);
            if (!ownsSend()) return;
            if (!result?.path || result.bytes !== files[i].size) throw new Error("终端未确认附件上传成功。");
            appendLog(sid, {
              kind: "prompt", content: "已上传到终端，未输入命令：\n" + result.path,
              files: [files[i]], terminalPath: result.path, timestamp_ms: Date.now(),
            });
            attachments.consume(sid, [files[i]]);
          }
        } catch (err) {
          if (!ownsSend()) return;
          appendLog(sid, { kind: "error", content: "附件上传中断：" + String(err?.message || err), timestamp_ms: Date.now() });
        } finally {
          if (sendingTerminals.get(sid) === ticket) sendingTerminals.delete(sid);
          if (store.herdr.selectedSessionId === sid && activeSubView === "chat") renderConversation();
        }
        return;
      }
      if (sid !== store.herdr.selectedSessionId || composerSid !== sid || sendingTerminals.has(sid) ||
          original !== promptInput.value || !store.herdr.sessions.some(s=>s.id===sid && s.is_live && s.instance_id===termSession.instance_id)) return;
      sendingTerminals.set(sid, ticket);
      setDraft(sid, "");
      appendLog(sid, { kind: "prompt", content: text, timestamp_ms: Date.now() });
      renderConversation();
      try {
        await api.sendHerdrPrompt(sid, text, false, null, termSession.instance_id);
      } catch (err) {
        // A lost acknowledgement can follow a successful command. Leave it
        // in the log, never in the next Enter key's send path.
        if (!ownsSend()) return;
        const current = composerSid === sid ? promptInput.value : drafts.get(sid);
        const rejected = err?.attempted===false;
        if (rejected && !current) setDraft(sid, original);
        const notice = rejected ? (current ? "命令未发出，已保留新草稿" : "命令未发出，已放回输入框") :
          "命令送达未确认，可能已执行。请先核对终端输出，未自动重发";
        controls.setNotice(sid, notice);
        appendLog(sid, {
          kind: "error",
          content: notice+"："+String(err?.message || err),
          timestamp_ms: Date.now(),
        });
      } finally {
        if (sendingTerminals.get(sid) === ticket) sendingTerminals.delete(sid);
        if (store.herdr.selectedSessionId === sid && activeSubView === "chat") {
          renderConversation();
          if (!promptInput.value) promptInput.focus();
        }
      }
      return;
    }

    if (controls.active(sid) || queues.has(sid)) {
      const session = sessionFor(sid);
      if (!session) return;
      if (!literal && !text.startsWith("/") && chatDisplay.busy === "steer" && !files.length && canSteer(sid)) return steer();
      const list = queues.get(sid) || [];
      list.push({text, files, selection:composerSelection(session), approvalMode:permissionFor(session.agent)});
      queues.set(sid, list);
      attachments.consume(sid, files);
      setDraft(sid, "");
      paintQueue();
      drainQueue(sid);
      return;
    }
    await sendChatMessage(sid, text, null, { files, onAccepted: () => {
      attachments.consume(sid, files);
      setDraft(sid, "");
    }});
    if (store.herdr.selectedSessionId === sid && activeSubView === "chat" && !promptInput.value) promptInput.focus();
  }

  navListEl.addEventListener("click", (e) => {
    const btn = e.target.closest(".harness-nav-item[data-subview]");
    if (!btn) return;
    if (btn.dataset.subview === "new_swarm") openCreateGalaxiaDialog();
    else openCurrentFolderChat();
  });

  liveConnsStripEl.addEventListener("click", (e) => {
    const chip = e.target.closest(".live-conn-chip[data-sid]");
    if (!chip) return;
    const targetSid = chip.dataset.sid || "";
    if (targetSid.startsWith("galaxia:")) openGalaxiaRoom(targetSid.slice(8));
    else selectSession(targetSid);
  });

  sessionListEl.addEventListener("click", (e) => {
    if (e.target.closest("[data-galaxia-del], [data-galaxia-room]")) {
      handleGalaxiaRowClick(e);
      return;
    }
    const menu = e.target.closest("[data-chat-menu],[data-folder-menu],[data-section-menu]");
    if (menu) {
      const target = menu.parentElement.querySelector(".conv-row,.folder-open-btn,.folder-toggle");
      openSidebarContextMenu(e,target);
      return;
    }
    const openProjBtn = e.target.closest("[data-open-project]");
    if (openProjBtn) {
      const pid = openProjBtn.dataset.openProject || "";
      if (pid) {
        switchSubView(`project:${pid}`);
        renderSidebar();
      }
      return;
    }
    const expand = e.target.closest("[data-expand-group]");
    if (expand) {
      const id = expand.dataset.expandGroup;
      const y = sessionListEl.scrollTop;
      if (expandedGroups.has(id)) expandedGroups.delete(id);
      else expandedGroups.add(id);
      sidebarSig = "";
      renderSidebar();
      sessionListEl.scrollTop = y;
      return;
    }
    const tempNewBtn = e.target.closest("[data-new-temp-chat]");
    if (tempNewBtn) {
      e.stopPropagation();
      openFolderChat(TEMP_CHAT_FOLDER_ID);
      return;
    }
    const newBtn = e.target.closest("[data-new-in-folder]");
    if (newBtn) {
      e.stopPropagation();
      openFolderChat(newBtn.dataset.newInFolder);
      return;
    }
    const folderHead = e.target.closest("[data-toggle-folder]");
    if (folderHead) {
      const group = folderHead.closest(".folder-group");
      setFoldersCollapsed([group], !group.classList.contains("is-collapsed"));
      return;
    }
    const row = e.target.closest(".conv-row[data-sid],.conv-row[data-past]");
    if (row) {
      const sid = row.dataset.sid || row.dataset.past;
      const showMembers = e.target.closest("[data-chat-members]");
      if (showMembers && galaxia?.isOpen() && activeSubView==="chat" && store.herdr.selectedSessionId===sid) {
        galaxia?.close();
        return;
      }
      selectSession(sid);
      if (showMembers) {
        const session=sessionFor(sid);
        galaxia?.open(session ? "native:"+conversationKey(session,sid) : null,"members");
      }
      return;
    }
    const termRow = e.target.closest(".conv-row[data-term]");
    if (termRow) {
      // Every pane opens as a chat; the native console is in the context menu.
      selectSession(termRow.dataset.term);
    }
  });

  function openFolderChat(id) {
    resumeKey = "";
    selectedNewChatFolderId = id;
    if (activeSubView === "new_chat" && syncFolderPicker) {
      syncFolderPicker();
    } else {
      switchSubView("new_chat");
      renderSidebar();
    }
    projectLayout.showMain();
    subpanelPaneEl.querySelector("#new-chat-prompt")?.focus();
  }

  function openCurrentFolderChat() {
    const sid = store.herdr.selectedSessionId;
    const current = activeSubView === "chat" ? (
      store.herdr.agentSessions.find((s) => s.id === sid)?.cwd ||
      historySessions.find((s) => `past:${s.id}` === sid)?.cwd ||
      store.herdr.sessions.find((s) => s.id === sid)?.project
    ) : null;
    const currentId = folderId(current);
    if (current && !currentId) return openFolderChat(TEMP_CHAT_FOLDER_ID);
    const preferredForAgent = resolveFolderForAgent(selectedNewChatAgent);
    if (!currentId && preferredForAgent === TEMP_CHAT_FOLDER_ID) {
      return openFolderChat(TEMP_CHAT_FOLDER_ID);
    }
    const folder = projectFolders.find((f) => f.id === currentId)
      || projectFolders.find((f) => f.id === preferredForAgent)
      || projectFolders.find((f) => f.id === selectedNewChatFolderId)
      || projectFolders[0];
    openFolderChat(folder?.id ?? TEMP_CHAT_FOLDER_ID);
  }

  container.querySelector("#btn-folder-new-chat").addEventListener("click", openCurrentFolderChat);
  addFolderBtn.addEventListener("click", () => openAddFolderModal());

  document.addEventListener("click", (e) => {
    for (const p of container.querySelectorAll(".model-popover:not(.popover-select-menu):not(#herdr-slash-menu):not(#herdr-mention-menu), .telemetry-popover, .context-popover")) {
      p.classList.add("is-hidden");
      p.parentElement?.querySelector("[data-mtp-trigger], [data-ctx-trigger]")?.setAttribute("aria-expanded", "false");
    }
    dismissOutside(e.target);
  });

  async function renameConversation({sid,key},next) {
    const session = sessionFor(sid);
    if (!session) return;
    try {
      if (!sid.startsWith("past:")) {
        await api.herdrAgentRename(sid,next);
        session.title = next;
        const live = sessionFor(sid);
        if (live) live.title = next;
        sessionRevision++;
      }
      const current = conversationKey(sessionFor(sid) || session,sid);
      localStorage.setItem("herdr.title." + current,next);
      titleCache.set(current,next);
      if (key !== current) titleCache.delete(key);
      refreshLibrary();
      if (store.herdr.selectedSessionId === sid) renderConversation();
    } catch (err) { library.notify("重命名失败：" + String(err?.message || err)); }
  }

  async function removeConversation({sid,key}) {
    const row = libraryRows().find(r => r.sid === sid && r.key === key);
    if (!row || row.busy || row.draft || row.attention) return;
    try {
      if (sid.startsWith("past:")) {
        if (!(await showConfirmDialog({
          title: "删除对话记录",
          message: "将删除代理保存的对话记录，确定继续吗？",
          confirmLabel: "删除记录",
          danger: true,
        }))) return;
        await api.herdrAgentHistoryDelete(row.session.path);
        historySessions = historySessions.filter(h => "past:" + h.id !== sid);
        store.herdr.historySessions = historySessions;
        historyRequest++;
        historyLoadedAt = 0;
        detailsBySessionId.delete(sid);
      } else {
        if (row.session?.agent === "native" && !(await showConfirmDialog({
          title: "删除原生对话记录",
          message: "Aureole 对话由 Astrism 本地保存，删除此会话将删除其记录。确定继续吗？",
          confirmLabel: "删除记录",
          danger: true,
        }))) return;
        await api.herdrAgentDelete(sid);
        sessionRevision++;
        store.herdr.agentSessions = store.herdr.agentSessions.filter(s => s.id !== sid);
        chatHistoryDetailBySessionId.delete(sid);
      }
      if (!conversations().some(r => r.key === key)) {
        lib.forget(key);
        titleCache.delete(key);
        localStorage.removeItem("herdr.title." + key);
      }
      setDraft(sid,"");
      attachments.restore(sid,[]);
      store.herdr.logsBySession.delete(sid);
      if (store.herdr.selectedSessionId === sid) {
        store.herdr.selectedSessionId = null;
        renderConversation();
      }
      refreshLibrary();
    } catch (err) { library.notify("操作失败：" + String(err?.message || err)); }
  }

  function openSidebarContextMenu(event, targetEl) {
    const convRow = targetEl.closest(".conv-row[data-sid], .conv-row[data-term], .conv-row[data-past]");
    if (convRow) {
      event.preventDefault();
      const chatSid = convRow.dataset.sid || null;
      const termSid = convRow.dataset.term || null;
      const pastId = convRow.dataset.past || null;
      const sid = chatSid || pastId;
      if (sid) {
        const row = libraryRows().find(r => r.sid === sid);
        if (row) library.popup(convRow,row.session.title,library.chatItems(row),event);
        return;
      }
      const termSession = store.herdr.sessions.find((s) => s.id === termSid);
      if (!termSession) return;
      const termItems = [
        {
          label: "复制终端 ID",
          onSelect: () => navigator.clipboard?.writeText(termSession.id).catch(() => {}),
        },
      ];
      if (termSession.is_live && isProMode()) {
        termItems.push({
          label: "在终端打开",
          onSelect: () => api.openHerdrNative(termSession.id).catch(() => {}),
        });
      } else if (!termSession.is_live) {
        termItems.push({
          label: "查看历史输出",
          onSelect: () => selectSession(termSession.id),
        });
      }
      ctxMenu.open({
        anchor: ctxMenu.anchorFromEvent(event, convRow),
        header: termSession.title,
        highlightEl: convRow,
        items: [
          ...termItems,
          { separator: true },
          {
            label: "清空本地事件",
            danger: true,
            onSelect: () => {
              store.herdr.logsBySession.set(termSession.id, []);
              if (store.herdr.selectedSessionId === termSession.id) renderConversation();
            },
          },
        ],
      });
      return;
    }

    const folderHead = targetEl.closest("[data-open-project],[data-toggle-folder]");
    if (folderHead) {
      const fidRaw = folderHead.dataset.openProject || folderHead.dataset.toggleFolder;
      if (library.sectionMenu(fidRaw,folderHead,event)) {
        event.preventDefault();
        return;
      }
      if (fidRaw === "temp-chat") return;
      const folder = projectFolders.find((f) => f.id === fidRaw);
      if (!folder) return;
      event.preventDefault();
      ctxMenu.open({
        anchor: ctxMenu.anchorFromEvent(event, folderHead),
        header: folder.name,
        highlightEl: folderHead,
        items: [
          ...library.folderItems(folder),
          {
            label: "在此文件夹新建对话",
            onSelect: () => openFolderChat(folder.id),
          },
          ...(isProMode() ? [
            { label: "Iris 功能地图", onSelect: () => openLogic(folder.path) },
            { label: "Git · Commit / Push / 开 PR", onSelect: () => openGit(folder.path) },
          ] : []),
          {
            label: "浏览项目文件",
            onSelect: () => openProjectFiles(folder.path),
          },
          {
            label: "复制文件夹路径",
            onSelect: () => navigator.clipboard?.writeText(folder.path || "").catch(() => {}),
          },
          {separator:true},
          {
            label: "从面板删除文件夹",
            danger:true,
            onSelect: async () => {
              const rows = conversations().filter(row => folderId(row.session.cwd) === folder.id);
              const inFolder = libraryRows().filter(row => row.folder === folder.id);
              if (inFolder.some(row => row.attention || row.busy)) {
                await showAlertDialog({
                  title: "无法删除文件夹",
                  message: "请先处理此文件夹中的待审批或运行中的任务。",
                });
                return;
              }
              const note = inFolder.some(row => row.draft) ? "未发送的草稿只在本次运行中保留。" : "";
              if (!(await showConfirmDialog({
                title: "从面板删除文件夹",
                message: "从面板移除 " + folder.path + " 及其会话入口？磁盘文件和对话记录会保留，重新添加文件夹即可恢复。" + note,
                confirmLabel: "移除",
                danger: true,
              }))) return;
              removedFolders.add(folder.id);
              recentDirs = recentDirs.filter(path => folderId(path) !== folder.id);
              collapsedFolders.delete(folder.id);
              expandedGroups.delete(folder.id);
              persistFolders();
              if (selectedNewChatFolderId === folder.id) selectedNewChatFolderId = TEMP_CHAT_FOLDER_ID;
              if (activeSubView === `project:${folder.id}`) {
                switchSubView("new_chat");
              } else if (rows.some(row => row.sid === store.herdr.selectedSessionId)) {
                store.herdr.selectedSessionId = null;
                if (activeSubView === "chat") switchSubView("new_chat");
              }
              renderSidebar();
              syncNewChatHeaderAndNav();
            },
          },
        ],
      });
    }
  }

  sessionListEl.addEventListener("contextmenu", (e) => openSidebarContextMenu(e, e.target));
  sessionListEl.addEventListener("keydown", (e) => {
    if (e.shiftKey && e.key === "F10") {
      openSidebarContextMenu(e, e.target);
    }
  });

  async function handleGoalCommand(arg, input, sid) {
    const targetSid = sid || composerSid;
    const trimmed = String(arg || "").trim();
    if (!targetSid || !String(targetSid).startsWith("chat-")) {
      controls.setNotice(targetSid, "请先在 Aureole 会话中使用 /goal");
      return;
    }
    const sess = sessionFor(targetSid);
    if (catalogKey(sess?.agent) !== "native") {
      controls.setNotice(targetSid, "/goal 当前仅支持 Aureole 原生会话");
      return;
    }
    if (!trimmed) {
      fillSlash(input, "/goal ");
      return;
    }
    const nextGoal = /^(clear|reset|清除|清空)$/i.test(trimmed) ? "" : trimmed;
    await aureole.setGoal(targetSid, nextGoal);
  }

  async function handlePlanCommand(arg, input, sid) {
    const targetSid = sid || composerSid;
    const trimmed = String(arg || "").trim();
    if (!targetSid || !String(targetSid).startsWith("chat-")) {
      controls.setNotice(targetSid, "请先在 Aureole 会话中使用 /plan");
      return;
    }
    const sess = sessionFor(targetSid);
    if (catalogKey(sess?.agent) !== "native") {
      controls.setNotice(targetSid, "/plan 规划模式当前仅支持 Aureole 原生会话");
      return;
    }
    const current = aureole.state(targetSid);
    if (/^(off|exit|default|退出|关闭)$/i.test(trimmed)) {
      await aureole.setMode(targetSid, "default");
      return;
    }
    if (!trimmed && current?.collaboration_mode === "plan") {
      await aureole.setMode(targetSid, "default");
      return;
    }
    const next = await aureole.setMode(targetSid, "plan");
    if (next?.collaboration_mode !== "plan") return;
    const promptText = trimmed || "";
    if (promptText && !controls.active(targetSid) && !activeStreams.has(targetSid)) {
      await sendChatMessage(targetSid, promptText);
    }
  }

  const { closeSlashMenu, closeMentionMenu, fillSlash, maybeShowSlashMenu, executeSlash, slashKey, maybeShowMentionMenu, mentionKey, dismissOutside, refreshSuggestions } = installComposerSuggestions({
    pluginHost: hooks.pluginHost,
    container, subpanelPaneEl, promptInput, selectedLocalProject,
    detailsBySessionId, chatHistoryDetailBySessionId, activeStreams, queues,
    controls, setDraft, library, sessionFor, canSteer, steer, handleSendPrompt,
    openCurrentFolderChat, launchHive, handleGoalCommand, handlePlanCommand,
    state: {
      get agentsCatalog() { return agentsCatalog; },
      get selectedNewChatAgent() { return selectedNewChatAgent; },
      get composerSid() { return composerSid; },
      set newChatDraft(value) { newChatDraft = value; },
    },
  });
  promptInput.addEventListener("input", () => {
    if (promptInput.value) clearComposerPrediction(composerSid, true);
    else renderComposerPrediction(composerSid);
    controls.paint();
    setDraft(composerSid, promptInput.value);
    maybeShowSlashMenu(promptInput);
    maybeShowMentionMenu(promptInput);
  });
  promptInput.addEventListener("keydown", (e) => {
    if (e.isComposing || e.keyCode === 229 || e.repeat || mentionKey(promptInput, e) || slashKey(promptInput, e)) return;
    if (e.key === "Tab" && e.shiftKey && !e.altKey && !e.ctrlKey && !e.metaKey) {
      const targetSid = composerSid || store.herdr.selectedSessionId;
      const sess = targetSid && sessionFor(targetSid);
      if (targetSid && String(targetSid).startsWith("chat-") && catalogKey(sess?.agent) === "native") {
        e.preventDefault();
        const inPlan = aureole.state(targetSid)?.collaboration_mode === "plan";
        aureole.setMode(targetSid, inPlan ? "default" : "plan");
        return;
      }
    }
    if (e.key === "Tab" && !e.altKey && !e.ctrlKey && !e.shiftKey && !e.metaKey && !promptInput.value && !predictionGhostEl?.hidden) {
      if (acceptComposerPrediction()) {
        e.preventDefault();
        return;
      }
    }
    if (e.key === "ArrowUp" && !e.altKey && !e.ctrlKey && !e.shiftKey && !e.metaKey &&
        !promptInput.value && sessionFor(composerSid)) {
      const detail = (composerSid.startsWith("past:") ? detailsBySessionId : chatHistoryDetailBySessionId).get(composerSid);
      const last = visibleMessages(composerSid,detail).findLast(m => m.role === "user");
      if (last) {e.preventDefault();fillSlash(promptInput,last.text);return;}
    }
    if (e.key === "Escape" && !e.shiftKey && !controls.active(composerSid) && !predictionGhostEl?.hidden && !e.defaultPrevented) {
      e.preventDefault();
      clearComposerPrediction(composerSid, true);
      return;
    }
    if (e.key === "Escape" && !e.shiftKey && controls.active(composerSid) && !e.defaultPrevented) {
      e.preventDefault();
      controls.stop();
      return;
    }
    if (isSendKey(e) || (e.key === "Enter" && e.altKey && !e.shiftKey)) {
      e.preventDefault();
      if (e.altKey) steer();
      else handleSendPrompt();
    }
  });

  sendBtn.addEventListener("click", () => sendBtn.dataset.action === "stop" ? controls.stop() : handleSendPrompt());

  const { upsertStreamTool, streamRender } = createStreamRenderer({
    chatPaneEl, latestPlanFromEntry, paintPinnedPlan, activeStreams,
    projectForChanges, makeIrisHydrateOptions, nearBottom, renderConversation,
    paintStatus: controls.paintStatus,
    state: {
      get activeSubView() { return activeSubView; },
      get feed() { return feed; },
    },
  });

  api.listen("remote-turn-finished", async ({payload}) => {
    const sid = payload?.session_id;
    if (!sid || !canReplaceHistory(sid)) return;
    historyLoadedAt = 0;
    await refresh();
    if (sid === store.herdr.selectedSessionId) {
      // Reload the authoritative transcript instead of fabricating a local turn.
      changedHistory.set(sid,{session_id:sessionFor(sid)?.agent_session_id});
      void updateChangedHistory(sid);
    }
  });
  api.listen("herdr-session-bound", ({payload}) => {
    if (bindNativeSession(payload?.session_id,payload?.agent_session_id)) {
      galaxia?.sync();
      renderSidebar();
      notifyStore("herdr");
    }
  });

  const sameRoot = (a, b) => String(a || "").replaceAll("/", "\\").toLowerCase() === String(b || "").replaceAll("/", "\\").toLowerCase();
  function trailContext(data) {
    if (!data || !getService("trail") || store.activeView !== "herdr") return;
    const sid = resolveUiRenderSessionId(data.session_id) || (data.cwd && store.herdr.selectedSessionId);
    const cwd = projectForChanges(sid);
    if (!cwd || (data.cwd && !sameRoot(data.cwd, cwd))) return;
    const path = changeRelativePath(cwd, data.path);
    if (!path) return;
    const detail = { ...data, cwd, path };
    window.dispatchEvent(new CustomEvent("trail:highlight", { detail }));
    return { detail, sid };
  }
  window.addEventListener("trail:intent", ({ detail }) => {
    const ctx = trailContext(detail);
    if (ctx) void handleTrailIntent(ctx.detail, () =>
      store.activeView === "herdr" && projectForChanges(ctx.sid) === ctx.detail.cwd);
  });
  window.addEventListener("trail:files", ({ detail }) => {
    if (!getService("trail") || !Array.isArray(detail?.files)) return;
    const sid = resolveUiRenderSessionId(detail.session_id);
    const stream = activeStreams.get(sid);
    if (!stream || !sameRoot(stream.cwd, detail.cwd)) return;
    stream.entry.trailFiles = detail.files;
    const latest = detail.files.at(-1);
    if (latest) trailContext({ ...detail, path: latest.path, reason: latest.note });
    streamRender(sid);
  });

  api.listen("herdr-log", ({ payload }) => {
    if (!payload || !payload.session_id) return;
    const sidStr = String(payload.session_id);
    if (sidStr.startsWith("chat-") || sidStr.startsWith("past:")) {
      // Streaming turn: delta/progress events fill the pending row in place.
      const stream = activeStreams.get(sidStr);
      if (!stream) return;
      const {entry} = stream;
      const {kind, raw} = payload;
      if ((kind === "assistant" || kind === "thinking") && (raw?.delta || raw?.complete)) {
        const type = kind === "assistant" ? "text" : kind;
        const id = raw.itemId;
        let part = entry.parts.at(-1);
        if (id && (part?.kind !== type || part.id !== id)) part = entry.parts.find(p => p.kind === type && p.id === id);
        if (!part || part.kind !== type || part.id !== id) {
          part = {kind:type, id, text:""};
          if (type === "thinking" && raw?.beforeText && entry.parts.at(-1)?.kind === "text") {
            entry.parts.splice(entry.parts.length - 1, 0, part);
          } else {
            entry.parts.push(part);
          }
        }
        const text = String(payload.content || "");
        const field = type === "text" ? "content" : "thinking";
        if (raw.complete) {
          part.text = text;
          part.complete = true;
          entry[field] = entry.parts.filter(p => p.kind === type).map(p => p.text).join("");
        } else {
          part.text += text;
          entry[field] += text;
        }
        streamRender(sidStr);
        return;
      }
      if (kind === "steer" || kind === "plan") {
        const plan = kind === "plan" && entry.parts.find(p => p.kind === "plan");
        if (plan) plan.steps = raw?.plan;
        else entry.parts.push(kind === "plan" ? {kind, steps:raw?.plan} : {kind, text:payload.content});
        streamRender(sidStr);
        return;
      }
      if (payload.kind === "tool") {
        upsertStreamTool(stream.entry, payload);
        streamRender(sidStr);
        return;
      }
      if (payload.kind === "progress") {
        stream.entry.speed = String(payload.content || "");
        streamRender(sidStr);
        return;
      }
      // kind "error" is appended by sendChatMessage's catch; ignore here.
      return;
    }
    const row = currentTerminal(sidStr, payload.raw?.instance_id);
    if (!row?.is_live || !activeWatch || activeWatch.sid !== sidStr ||
        activeWatch.instance !== row.instance_id || payload.raw?.watch_id !== activeWatch.id) return;
    if (payload.kind === "screen") {
      const request = transcriptRefreshing.get(sidStr);
      if (request) request.screenReceived = true;
      if (!transcriptInfoBySessionId.get(sidStr)?.available) {
        replaceTerminalScreen(sidStr, {id:sidStr, total_turns:1, turns:[{
          id:"screen-"+activeWatch.id, role:"assistant", timestamp:row.updated_at,
          blocks:[{block_type:"text", text:payload.content || "（终端暂无输出）"}],
        }]});
        if (sidStr === store.herdr.selectedSessionId) renderConversation();
      }
      return;
    }
    if (payload.session_id === subscribedSessionId) {
      if (payload.kind === "connected") store.herdr.wsStatus = "live";
      else if (payload.kind === "error") store.herdr.wsStatus = "error";
      else if (payload.kind === "disconnected") store.herdr.wsStatus = "reconnecting";
    }

    appendLog(payload.session_id, payload);
    if (payload.session_id === store.herdr.selectedSessionId && ["connected", "error", "disconnected"].includes(payload.kind)) renderConversation();
    streamRender(payload.session_id);
  });

  api.listen("herdr-status", ({ payload }) => {
    if (!payload) return;
    // This event only describes events.subscribe, never the RPC connection.
    const error = payload.online ? "" : String(payload.error || "实时通知连接中断");
    if (store.herdr.eventsError === error) return;
    store.herdr.eventsError = error;
    renderConnectionStatus();
  });

  api.listen("herdr-activity", ({ payload }) => {
    if (!payload?.terminal) return;
    const session = store.herdr.sessions.find((s) => s.id === payload.terminal);
    if (!session?.instance_id || session.instance_id !== payload.instance_id || !payload.activity) return;
    session.activity = String(payload.activity);
    renderSidebar();
    if (store.herdr.selectedSessionId === session.id) renderConversation();
  });

  let refreshSequence = 0;
  let sessionRevision = 0;
  let appliedConnection = 0;
  let pendingRefreshes = 0;
  let historyRequest = 0;

  function connectionError(result, fallback) {
    return String(result.reason?.message || result.reason || fallback);
  }

  async function checkConnection(sequence) {
    const [heartbeat, terminals] = await Promise.allSettled([
      api.herdrStatus(),
      api.listHerdrTerminals(true),
    ]);
    // A slow older poll may finish after a manual retry or a visibility change.
    if (sequence < appliedConnection) return;
    appliedConnection = sequence;
    const state = store.herdr;
    const listOK = terminals.status === "fulfilled" && Array.isArray(terminals.value);
    const heartbeatOK = heartbeat.status === "fulfilled" && heartbeat.value?.online === true;
    state.terminalError = listOK ? "" : connectionError(terminals, "终端列表无效");
    state.heartbeatError = heartbeatOK ? "" : connectionError(heartbeat, "服务心跳未响应");
    if (listOK || heartbeatOK) {
      state.online = true;
      state.failedChecks = 0;
      state.error = "";
    } else if (++state.failedChecks >= 2) {
      state.online = false;
      state.error = [...new Set([state.heartbeatError, state.terminalError])].join("；");
    }
    renderConnectionStatus();
    notifyStore("herdr");
    // A successful empty list is meaningful. A failed request has no snapshot.
    return listOK ? terminals.value : null;
  }

  async function refresh({ automatic = false } = {}) {
    if (automatic && pendingRefreshes) return;
    pendingRefreshes++;
    try {
      await refreshWorkspace(++refreshSequence);
    } finally {
      pendingRefreshes--;
    }
  }

  function preferredSession(selId, selValid) {
    const canResume = resumeKey && activeSubView === "chat" && !drafts.size && !activeStreams.size && !attachments.has(selId);
    if (selValid && !canResume) return null;
    const available = libraryRows().filter(r => !r.archived);
    const saved = canResume && available.find(r => r.key === resumeKey);
    if (saved || selValid) return saved?.sid;
    const visible = new Set(available.map(r => r.sid));
    return store.herdr.agentSessions.find(s => visible.has(s.id))?.id ||
      store.herdr.sessions.find(s => !isShellSession(s))?.id || null;
  }

  function applyChatRows(rows, revision) {
    if (revision !== sessionRevision || !Array.isArray(rows)) return;
    const previous = new Map(store.herdr.agentSessions.map(s => [s.id,s]));
    store.herdr.agentSessions = rows.map(s => {
      const old = previous.get(s.id);
      // A delayed snapshot cannot undo a native binding received from a live event.
      if (old && old.agent === s.agent && old.created_ms === s.created_ms &&
          old.agent_session_id && !old.agent_session_id.startsWith("hub-") &&
          (!s.agent_session_id || s.agent_session_id.startsWith("hub-"))) {
        return {...s, agent_session_id:old.agent_session_id};
      }
      migrateSession(old,s);
      return s;
    });
  }

  async function refreshAgents(sequence) {
    const rows = await api.listAgents();
    if (sequence !== refreshSequence || !Array.isArray(rows)) return;
    agentsCatalog = rows;
    store.herdr.agents = rows;
    // A new chat opened during startup can become usable while Herdr is still connecting.
    if (activeSubView === "new_chat" && subpanelPaneEl.querySelector("#new-chat-prompt")?.disabled && getEnabledAgents().length) {
      renderSubpanel("new_chat");
    }
  }

  async function refreshWorkspace(sequence) {
    const revision = sessionRevision;
    const first = !registryReady;
    const chats = api.herdrAgentList(first).catch(() => null);
    let opening;
    if (first) {
      // Give the selected transcript priority over the directory walk and CLI probes.
      const rows = await chats;
      if (sequence !== refreshSequence) return;
      applyChatRows(rows, revision);
      registryReady = true;
      const sid = activeSubView === "chat" && !store.herdr.selectedSessionId && preferredSession(null, false);
      if (sid) opening = selectSession(sid, true);
      else renderSidebar();
    }
    refreshSuggestions();
    // History scan runs aside so a slow directory walk never stalls the poll.
    if (Date.now() - historyLoadedAt > 15000) {
      historyLoadedAt = Date.now();
      const scan = ++historyRequest;
      api
        .listAgentSessions()
        .then((rows) => {
          if (scan !== historyRequest || !Array.isArray(rows)) return;
          // A scan may beat delivery of the live binding event.
          for (const h of rows) if (h.managed_id) bindNativeSession(h.managed_id,h.session_id);
          detectHistoryChanges(rows);
          historySessions = rows;
          store.herdr.historySessions = rows;
          indexMembers(rows);
          renderSidebar();
          if (resumeKey && registryReady && activeSubView === "chat" && !drafts.size && !activeStreams.size &&
              !attachments.has(store.herdr.selectedSessionId)) {
            const saved = libraryRows().find(r => r.key === resumeKey && !r.archived);
            if (saved) selectSession(saved.sid,true);
          }
          if (activeSubView === "chat") updateChangedHistory(store.herdr.selectedSessionId);
          notifyStore("herdr");
        })
        .catch(() => {
          if (scan === historyRequest) historyLoadedAt = 0;
        });
    }
    const [sessionsRes, stellaRes, activityRes, chatRes] = await Promise.allSettled([
      checkConnection(sequence),
      api.stellaLoadState(),
      api.scanHerdrActivity(),
      chats,
      refreshAgents(sequence),
      opening,
    ]);
    if (sequence < appliedConnection) return;
    if (!first && sequence === refreshSequence) applyChatRows(chatRes.value, revision);
    if (stellaRes.status === "fulfilled" && stellaRes.value) applyStellaSnapshot(stellaRes.value);
    const freshTerminals = sessionsRes.status === "fulfilled" && Array.isArray(sessionsRes.value);
    if (freshTerminals) updateTerminalRows(sessionsRes.value);
    if (freshTerminals && activityRes.status === "fulfilled" && Array.isArray(activityRes.value)) {
      const activityById = new Map(activityRes.value.map((row) => [row.terminal, row]));
      for (const session of store.herdr.sessions) {
        const row = activityById.get(session.id);
        if (!session.instance_id || row?.instance_id !== session.instance_id) continue;
        session.activity = row?.activity || "";
        if (row?.agent) session.agent = row.agent;
        if (row?.model) session.model = row.model;
      }
    }

    const hasOpenSubPopover = Boolean(
      subpanelPaneEl.querySelector(
        ".popover-select-menu:not(.is-hidden), .model-popover:not(.is-hidden), .telemetry-popover:not(.is-hidden), .context-popover:not(.is-hidden)"
      )
    );
    const isTypingInSub = Boolean(
      document.activeElement && subpanelPaneEl.contains(document.activeElement) &&
      document.activeElement.matches("input, textarea")
    );
    const refreshNewChatPicker = activeSubView === "new_chat" && !hasOpenSubPopover && !isTypingInSub &&
      !subpanelPaneEl.querySelector("#new-chat-prompt")?.value &&
      agentPickerSignature !== currentAgentPickerSignature(getEnabledAgents());
    const isOrchMounted =
      (activeSubView === "chief" || activeSubView.startsWith("galaxia:")) &&
      Boolean(subpanelPaneEl.querySelector(".orch-shell"));

    const selId = store.herdr.selectedSessionId;
    const selIsChat = String(selId || "").startsWith("chat-");
    const selIsPast = String(selId || "").startsWith("past:");
    const selValid =
      selId &&
      (selIsChat
        ? store.herdr.agentSessions.some((s) => s.id === selId)
        : selIsPast
        ? historySessions.some((h) => `past:${h.id}` === selId)
        : store.herdr.sessions.some((s) => s.id === selId));
    const firstChoice = preferredSession(selId, selValid);
    if (firstChoice) {
      if (activeSubView === "chat") {
        await selectSession(firstChoice,true);
      } else {
        store.herdr.selectedSessionId = firstChoice;
        renderSidebar();
        if (refreshNewChatPicker) {
          renderSubpanel(activeSubView);
        } else if (
          (activeSubView === "chief" || activeSubView.startsWith("galaxia:")) &&
          !isOrchMounted
        ) {
          renderSubpanel(activeSubView);
        }
      }
    } else {
      renderSidebar();
      if (activeSubView === "chat") renderConversation();
      else if (refreshNewChatPicker) {
        renderSubpanel(activeSubView);
      } else if (
        (activeSubView === "chief" || activeSubView.startsWith("galaxia:")) &&
        !isOrchMounted
      ) {
        renderSubpanel(activeSubView);
      }
    }
    if (activeSubView.startsWith("galaxia:") && (roomById(activeSubView.slice(8))?.hive || galaxiaCalls(store.stella.swarm_rooms,activeSubView).length)) {
      subpanelPaneEl.__orchPaintSwarmFeed?.(true);
    }
    if (activeSubView === "chief" && isGalaxiaPluginActive()) {
      galaxia?.sync();
      subpanelPaneEl.__stellaStarmapCtrl?.syncActivity();
    }
    // Keep the open pane's transcript current without blocking the poll.
    if (freshTerminals && selValid && !selIsChat && !selIsPast) {
      if (activeSubView === "chat" && store.herdr.sessions.some((s) => s.id === selId && s.is_live)) {
        watchTerminal(selId);
      }
      loadTerminalDetail(selId).then(() => {
        if (store.herdr.selectedSessionId === selId && activeSubView === "chat") {
          renderConversation();
        }
      });
    }
    notifyStore("herdr");
  }

  refreshBtn.addEventListener("click", () => {
    historyLoadedAt = 0;
    AGENT_CATALOG_CACHE.clear();
    agentPickerSignature = "";
    chatPickerSig = "";
    if (activeSubView === "new_chat") syncModelPicker?.();
    if (activeSubView === "chat") renderConversation();
    refresh();
  });
  retryBtn.addEventListener("click", refresh);

  function showChiefTitle() {
    const name = store.stella.chief_name || "Stella";
    const src = chiefAvatarUrl(store.stella.chief_avatar);
    let button = activeTitleEl.querySelector(".chief-title-button");
    if (!button) {
      button = document.createElement("button");
      button.type = "button";
      button.className = "chief-title-button";
      button.addEventListener("click", () => chiefEditBtn?.click());
      const img = new Image();
      img.className = "chief-title-avatar";
      button.append(img);
      activeTitleEl.replaceChildren(button);
    }
    button.dataset.name = name;
    button.title = button.dataset.name + " · 修改名称与头像";
    const img = button.firstElementChild;
    img.alt = button.dataset.name;
    if (img.getAttribute("src") !== src) img.src = src;
  }

  function openChief(source = chiefAvatarEl) {
    const from = source?.getBoundingClientRect();
    if (activeSubView !== "chief") {
      switchSubView("chief");
      renderSidebar();
    }
    if (subpanelPaneEl.querySelector("#stella-starmap-host:not([hidden])")) {
      subpanelPaneEl.__toggleChiefStarmap?.();
    }
    flyStellaAvatar(from, activeTitleEl.querySelector(".chief-title-avatar"));
    subpanelPaneEl.querySelector("#chief-input")?.focus({preventScroll: true});
  }

  container.addEventListener("stella-open-chat", e => openChief(e.target));

  function openGalaxiaRoom(roomId) {
    if (!roomId) return;
    switchSubView(`galaxia:${roomId}`);
    renderSidebar();
  }

  chiefCardEl?.addEventListener("click", (e) => {
    if (e.target.closest("#hub-chief-edit-btn")) return;
    openChief();
  });

  chiefEditBtn?.addEventListener("click", (e) => {
    e.stopPropagation();
    openProfileModal({
      onSaved: () => {
        renderOrchestratorSidebar();
        if (activeSubView === "chief") {
          showChiefTitle();
          renderSubpanel("chief");
        }
        notifyStore("stella");
      },
    });
  });

  function roomById(id) { return store.stella.swarm_rooms?.find(r => r.id === id); }
  function mergeHive(room) {
    const old = roomById(room.id);
    if (!old) store.stella.swarm_rooms.unshift(room);
    else if (
      Number(room.updated_at_ms || 0) >= Number(old.updated_at_ms || 0) ||
      (room.messages || []).length >= (old.messages || []).length
    ) {
      Object.assign(old, room);
    }
    renderOrchestratorSidebar();
  }
  const hiveLaunching = new Set();
  function defaultLeadAgent(origin) {
    const session = origin && origin !== "chief" && !origin.startsWith("galaxia:") ? sessionFor(origin) : null;
    const enabled = getEnabledAgents();
    const match = session?.agent && enabled.find(a => a.agent_type === session.agent || a.agent_type === catalogKey(session.agent));
    return match?.agent_type || selectedNewChatAgent || enabled[0]?.agent_type || session?.agent || "";
  }
  function defaultHiveDir(origin) {
    const group = origin?.startsWith("galaxia:");
    if (group) return roomById(origin.slice(8))?.project_dir || projectFolders[0]?.path || "";
    const session = origin && origin !== "chief" ? sessionFor(origin) : null;
    return session?.cwd || selectedLocalProject() || projectFolders[0]?.path || "";
  }
  async function runAutonomousLaunch({ goal, cwd, leadAgent, origin, input, original }) {
    const cleanGoal = String(goal || "").trim();
    const cleanCwd = String(cwd || "").trim();
    if (!cleanGoal) throw new Error("请输入任务目标。");
    if (!cleanCwd) throw new Error("请先选择项目目录。");
    const group = origin?.startsWith("galaxia:");
    const fresh = !origin;
    const launchKey = origin || "new_chat";
    if (hiveLaunching.has(launchKey)) return null;
    hiveLaunching.add(launchKey);
    const chosenLead = leadAgent || defaultLeadAgent(origin);
    const session = !fresh && !group && origin !== "chief" ? sessionFor(origin) : null;
    let created;
    try {
      let resolvedOrigin = origin || null;
      if (fresh) {
        const { model, thinking } = deckSelection(chosenLead);
        created = await api.herdrAgentCreate(chosenLead, cleanCwd, cleanGoal.slice(0, 60), model, thinking);
        if (!created?.id) throw new Error("无法创建对话");
        rememberDir(cleanCwd);
        registerChat(created);
        resolvedOrigin = created.id;
      }
      const deck = deckSelection(chosenLead);
      const sourceTitle = group
        ? (roomById(origin.slice(8))?.title || "群聊")
        : session
          ? conversationTitle(session, origin)
          : cleanGoal.slice(0, 48);
      const room = await startAutonomousHive({
        goal: cleanGoal,
        cwd: cleanCwd,
        leadAgent: chosenLead || undefined,
        leadModel: deck?.model || session?.model || undefined,
        leadThinking: deck?.thinking || session?.thinking || undefined,
        sourceSession: resolvedOrigin || undefined,
        sourceTitle: sourceTitle || undefined,
      });
      if (!room?.hive) throw new Error("未确认自主协作结果，请刷新当前对话。");
      if (room.hive.origin == null && resolvedOrigin) room.hive.origin = resolvedOrigin;
      if (input && fresh && newChatDraft === original) {
        newChatDraft = "";
        if (input.isConnected) input.value = "";
      } else if (input && group && input.value === original) {
        input.value = "";
        input.dispatchEvent(new Event("input"));
      } else if (input && !fresh && !group && drafts.get(origin) === original) {
        setDraft(origin, "");
      }
      mergeHive(room);
      if (fresh && (!input || (input.isConnected && activeSubView === "new_chat" && !newChatDraft))) {
        selectSession(created.id);
      } else if (group && activeSubView === origin) {
        subpanelPaneEl.__orchPaintSwarmFeed?.();
      } else {
        renderConversation();
      }
      galaxia?.open(room.id, "board");
      return room;
    } finally {
      hiveLaunching.delete(launchKey);
    }
  }
  function notifyHiveLaunch(origin, input, message) {
    if (!origin) {
      const msgEl = subpanelPaneEl.querySelector("#new-chat-msg");
      if (msgEl) {
        msgEl.style.color = "var(--danger)";
        msgEl.textContent = message;
      } else {
        library.notify(message);
      }
      return;
    }
    if (origin.startsWith("galaxia:")) {
      if (input?.setCustomValidity) {
        input.setCustomValidity(message);
        input.reportValidity?.();
      } else {
        library.notify(message);
      }
      return;
    }
    controls.setNotice(origin, message);
  }
  function launchHive(initial, input, origin) {
    if (!isGalaxiaPluginActive() || !canUseGalaxiaSlash()) {
      notifyHiveLaunch(origin, input, "Galaxia 插件已停用或未启用 /galaxia 命令，请在插件面板中开启。");
      return;
    }
    const original = input?.value;
    const cleanGoal = String(initial || "").trim();
    const group = origin?.startsWith("galaxia:");
    const fresh = !origin;
    const sid = fresh ? NEW_FILES : origin;
    if (input && !group && attachments.has(sid)) {
      return attachments.warn(sid, "Galaxia 协作不接收聊天附件，请先移除或发到单人对话。");
    }
    const directory = defaultHiveDir(origin);
    const leadAgent = defaultLeadAgent(origin);
    if (!cleanGoal) {
      notifyHiveLaunch(origin, input, "请输入 /galaxia <目标> 以发起协作。");
      return;
    }
    if (!directory) {
      notifyHiveLaunch(origin, input, "请先选择项目目录后再发起协作。");
      return;
    }
    runAutonomousLaunch({ goal: cleanGoal, cwd: directory, leadAgent, origin, input, original }).catch((e) => {
      notifyHiveLaunch(origin, input, String(e?.message || e));
    });
  }

  const featureNavigation = async (action,d,id)=>{
    const cwd=d.scope.cwd;
    if(action==="stella"&&store.stella.brainTurnId)throw Error("Stella 正在回复，请在这轮结束后再添加功能。");
    if(action==="room"&&!d.rooms.some(r=>r.id===id&&d.links.rooms.includes(id)))throw Error("此群聊已不在项目内");
    if(action==="session"&&!d.sessions.some(r=>r.id===id&&d.links.sessions.includes(id)))throw Error("会话已不在项目内");
    let created=null;
    if(action==="aster"){
      created=await api.herdrAgentCreate("native",cwd,"Iris · "+d.title,null,null);
      if(!created?.id)throw Error("Aureole 会话未创建");
      registerChat(created);
      try{await api.irisFeatureCatalog(cwd,"link",{...refOf(d),kind:"session",target:created.id});}
      catch(e){throw Error("Aureole 空会话已创建，但功能未关联："+String(e?.message||e));}
      setDraft(created.id,"请用 iris_project_features 查看本会话关联的功能「"+d.title+"」，说明其实现依据。");
    }
    document.querySelector("dialog.iris-arch-dialog")?.close();closeProjectFiles();
    if(created)return openById(created.id,true);
    if(action==="git")return openGit(cwd);
    if(action==="session")return openById(id,true);
    if(action==="create")return openCreateGalaxiaDialog(d);
    if(action==="stella"){stageFeature("stella",d);openChief();const input=subpanelPaneEl.querySelector("#chief-input");if(input)mountFeatureChip("stella",input);return;}
    if(action==="room"){stageFeature("room:"+id,d);openGalaxiaRoom(id);}
  };
  watchPluginModule("iris", "iris-feature-context", mod => { mod.registerFeatureNavigation(featureNavigation); return () => mod.registerFeatureNavigation(null); });
  function openCreateGalaxiaDialog(feature=null) {
    openNewGalaxiaModal({
      agentSvgFn: (t) => agentSvg(t, customAgentIconByType),
      projectFolders: feature?.scope ? [{path:feature.scope.cwd}] : projectFolders,
      getAgentModelOptions: (agentType) => catalogModelOptions(agentType),
      ensureAgentCatalog: (agentType) => ensureAgentCatalog(agentType),
      isAgentCatalogLoaded: (agentType) => isAgentCatalogLoaded(agentType),
      onCreated: async (roomId) => {
        if(feature?.scope&&roomId){
          try{const d=await api.irisFeatureCatalog(feature.scope.cwd,"link",{...refOf(feature),kind:"room",target:roomId});stageFeature("room:"+roomId,d);}
          catch(e){await showAlertDialog({title:"已创建群聊，但功能未关联",message:String(e?.message||e)});return;}
        }
        sidebarSig = "";
        renderSidebar();
        if (roomId) openGalaxiaRoom(roomId);
      },
    });
  }

  newGalaxiaBtn?.addEventListener("click", openCreateGalaxiaDialog);

  async function handleGalaxiaRowClick(e) {
    const delBtn = e.target.closest("[data-galaxia-del]");
    if (delBtn) {
      e.stopPropagation();
      const rid = delBtn.dataset.galaxiaDel;
      const room = roomById(rid);
      if (room?.hive && hiveBusy(room)) return;
      const { deleteGalaxiaRoom } = getPluginModule("stella", "stella-shared") || {};
      if (!deleteGalaxiaRoom) return openPlugin("stella");
      const deleted = await deleteGalaxiaRoom(rid, {
        title: room?.title || "",
        isHive: Boolean(room?.hive),
        showConfirmDialog,
        paneEl: subpanelPaneEl,
      }).catch(() => false);
      if (!deleted) return;
      sidebarSig = "";
      if (activeSubView === `galaxia:${rid}`) {
        switchSubView(getService("stella") ? "chief" : "chat");
      }
      renderSidebar();
      notifyStore("stella");
      return;
    }
    const row = e.target.closest("[data-galaxia-room]");
    if (row) openGalaxiaRoom(row.dataset.galaxiaRoom);
  }

  galaxiaListEl?.addEventListener("click", handleGalaxiaRowClick);

  api.listen("stella-brain-delta", ({ payload }) => {
    if (!store.stella.thinking || !payload || payload.turn_id !== store.stella.brainTurnId) return;
    if (payload.reset) {
      store.stella.streamingText = "";
    } else if (typeof payload.accumulated === "string") {
      store.stella.streamingText = payload.accumulated;
    } else if (typeof payload.delta === "string") {
      store.stella.streamingText += payload.delta;
    }
    if (activeSubView === "chief") subpanelPaneEl.__orchStreamChief?.();
  });

  api.listen("stella-brain-thinking", ({ payload }) => {
    if (!store.stella.thinking || !payload || payload.turn_id !== store.stella.brainTurnId) return;
    if (typeof payload.accumulated === "string") {
      store.stella.streamingThinking = payload.accumulated;
    } else if (typeof payload.delta === "string") {
      store.stella.streamingThinking = (store.stella.streamingThinking || "") + payload.delta;
    }
    if (activeSubView === "chief") subpanelPaneEl.__orchStreamChief?.();
  });

  api.listen("stella-brain-mode", ({ payload }) => {
    if (!store.stella.thinking || !payload || payload.turn_id !== store.stella.brainTurnId) return;
    if (typeof payload.mode === "string" && payload.mode) {
      store.stella.streamingMode = payload.mode;
      if (activeSubView === "chief") subpanelPaneEl.__orchStreamChief?.();
    }
  });

  api.listen("stella-brain-tool", ({ payload }) => {
    if (!store.stella.thinking || !payload || payload.turn_id !== store.stella.brainTurnId) return;
    const list = Array.isArray(store.stella.streamingTools) ? [...store.stella.streamingTools] : [];
    const id = String(payload.id || "");
    const item = {
      id,
      name: String(payload.name || ""),
      label: String(payload.label || payload.name || "只读工具"),
      summary: String(payload.summary || ""),
      status: String(payload.status || "running"),
      detail: payload.detail ? String(payload.detail) : "",
      ref_id: payload.ref_id ? String(payload.ref_id) : "",
    };
    const idx = id ? list.findIndex((t) => t.id === id) : -1;
    if (idx >= 0) list[idx] = item;
    else list.push(item);
    store.stella.streamingTools = list;
    if (activeSubView === "chief") {
      subpanelPaneEl.__orchStreamChief?.();
      subpanelPaneEl.__orchPaintDrawer?.();
    }
  });

  api.listen("galaxia-delta", ({ payload }) => {
    if (!payload || !payload.room_id || (!payload.member_id && !payload.agent_type)) return;
    const rid = payload.room_id;
    const key = payload.member_id || payload.agent_type;
    if (!store.stella.galaxiaStreaming) store.stella.galaxiaStreaming = {};
    if (!store.stella.galaxiaStreaming[rid]) store.stella.galaxiaStreaming[rid] = {};
    if (payload.done) {
      delete store.stella.galaxiaStreaming[rid][key];
    } else if (typeof payload.accumulated === "string") {
      store.stella.galaxiaStreaming[rid][key] = payload.accumulated;
    } else if (typeof payload.delta === "string") {
      store.stella.galaxiaStreaming[rid][key] = (store.stella.galaxiaStreaming[rid][key] || "") + payload.delta;
    }
    if (activeSubView === `galaxia:${rid}`) subpanelPaneEl.__orchPaintSwarmFeed?.schedule?.();
  });

  function upsertDelegateFeed(payload) {
    if (!Array.isArray(store.stella.delegateFeed)) store.stella.delegateFeed = [];
    const feed = store.stella.delegateFeed;
    const sessionId = String(payload.session_id || "");
    const agent = String(payload.agent || "");
    const key = `${sessionId}::${agent}`;
    const phase = payload.phase === "end" ? "end" : payload.phase === "update" ? "update" : "start";
    let row = feed.find((x) => x.key === key);
    if (!row) {
      row = {
        key,
        session_id: sessionId,
        agent,
        task: String(payload.task || ""),
        text: "",
        phase: "start",
        updated_ms: Date.now(),
      };
      feed.unshift(row);
    }
    if (payload.task) row.task = String(payload.task);
    row.phase = phase;
    const text = typeof payload.text === "string" ? payload.text : "";
    if (phase === "start") {
      row.text = "";
    } else if (phase === "end") {
      row.text = text || row.text;
    } else if (text) {
      // Sub-agent conversation-so-far: replace when the backend resends an
      // accumulated transcript, append when it only streams the new part.
      row.text = row.text && text.startsWith(row.text.slice(0, 400)) ? text : `${row.text}${row.text ? "\n" : ""}${text}`;
    }
    row.updated_ms = Date.now();
    const idx = feed.indexOf(row);
    if (idx > 0) {
      feed.splice(idx, 1);
      feed.unshift(row);
    }
    if (feed.length > 20) feed.length = 20;
  }

  api.listen("hub-delegate", ({ payload }) => {
    if (!payload || !payload.agent) return;
    upsertDelegateFeed(payload);
    // Only Galaxia's delegation card consumes these excerpts. Other Stella
    // subscribers (including the starmap) have no changed data to paint.
    if (activeSubView.startsWith("galaxia:")) subpanelPaneEl.__orchPaintSwarmFeed?.schedule?.({delegates: true});
  });

  function uiWidgetPart(payload, content) {
    return {
      kind: "ui_widget",
      id: String(payload.widget_id || `ui-${Date.now()}`),
      title: String(payload.title || "").trim(),
      tier: String(payload.tier || (payload.html ? "boost" : "light")).toLowerCase(),
      content,
      spec: payload.spec ?? null,
      markup: typeof payload.markup === "string" ? payload.markup : "",
      html: typeof payload.html === "string" ? payload.html : "",
      timestamp_ms: Number(payload.timestamp_ms) || Date.now(),
    };
  }

  api.listen("hub-ui-render", ({ payload }) => {
    if (!payload) return;
    const content = buildUiRenderBlock(payload);
    if (!content) return;
    const sid = resolveUiRenderSessionId(payload.session_id);
    if (!sid) return;
    if (persistedUiWidgetsBySession.has(sid)) {
      const list = persistedUiWidgetsBySession.get(sid);
      const wid = String(payload.widget_id || "");
      if (wid) {
        const idx = list.findIndex((item) => String(item?.widget_id || "") === wid);
        if (idx >= 0) list[idx] = payload;
        else list.push(payload);
      }
    }
    const widgetPart = uiWidgetPart(payload, content);
    const stream = activeStreams.get(sid);
    if (stream?.entry) {
      const next = upsertUiWidgetPart(stream.entry.parts, widgetPart);
      if (next === stream.entry.parts) return;
      stream.entry.parts = next;
      if (store.herdr.selectedSessionId === sid && activeSubView === "chat") {
        streamRender(sid);
      }
      return;
    }
    let logs = store.herdr.logsBySession.get(sid);
    if (!logs) {
      logs = [];
      store.herdr.logsBySession.set(sid, logs);
    }
    let targetIdx = -1;
    for (let i = logs.length - 1; i >= 0; i--) {
      const entry = logs[i];
      if (!entry._pending && (entry.kind === "assistant" || entry.kind === "message")) {
        targetIdx = i;
        break;
      }
    }
    if (targetIdx >= 0) {
      const prevEntry = logs[targetIdx];
      const prevMeta = prevEntry.raw?.agent_meta || { tools: [] };
      const baseParts = Array.isArray(prevMeta.parts)
        ? prevMeta.parts
        : [
            ...(prevMeta.thinking_text ? [{ kind: "thinking", text: prevMeta.thinking_text }] : []),
            ...(prevMeta.tools || []).map((_, index) => ({ kind: "tool", index })),
            ...(prevEntry.content ? [{ kind: "text", text: prevEntry.content }] : []),
          ];
      const nextParts = upsertUiWidgetPart(baseParts, widgetPart);
      if (nextParts === baseParts) return;
      // Clone entry reference so renderFeed prefix diff updates this message in place.
      logs[targetIdx] = {
        ...prevEntry,
        raw: { ...(prevEntry.raw || {}), agent_meta: { ...prevMeta, parts: nextParts } },
        timestamp_ms: prevEntry.timestamp_ms || widgetPart.timestamp_ms,
      };
    } else {
      appendLog(sid, {
        kind: "assistant",
        content: "",
        raw: { agent_meta: { tools: [], parts: [widgetPart] } },
        timestamp_ms: widgetPart.timestamp_ms,
      });
    }
    if (store.herdr.selectedSessionId === sid && activeSubView === "chat") {
      renderConversation();
    }
  });

  let stellaFrame = null;
  function paintStellaSnapshot() {
    stellaFrame = null;
    galaxia?.sync();
    // Stella subscribers include the sidebar, project hub and open starmaps.
    notifyStore("stella");
    if (!store.stella.thinking) renderOrchestratorSidebar();
    if (activeSubView === "chat") renderConversation();
    if (!store.stella.thinking && (activeSubView === "chief" || activeSubView.startsWith("galaxia:"))) {
      const hasOpenPopover = Boolean(
        subpanelPaneEl.querySelector(".popover-select-menu:not(.is-hidden)")
      );
      const editingInSub = Boolean(
        document.activeElement &&
        subpanelPaneEl.contains(document.activeElement) &&
        document.activeElement.matches("input, textarea")
      );
      if (hasOpenPopover || editingInSub) {
        if (typeof subpanelPaneEl.__orchPaintSwarmFeed === "function" && activeSubView.startsWith("galaxia:")) {
          subpanelPaneEl.__orchPaintSwarmFeed();
        } else if (typeof subpanelPaneEl.__orchPaintFeed === "function" && activeSubView === "chief") {
          subpanelPaneEl.__orchPaintFeed();
        }
      } else {
        renderSubpanel(activeSubView);
      }
    }
  }

  api.listen("hub-stella-updated", ({ payload }) => {
    if (!payload) return;
    // Merge every packet in order. In particular, a later stale hive must
    // not displace newer steps just because both arrived in one frame.
    if (!store.stella.thinking) {
      applyStellaSnapshot(payload, {syncPanel: false});
    } else if (Array.isArray(payload.swarm_rooms)) {
      mergeHiveRoomsSnapshot(payload.swarm_rooms);
    }
    if (stellaFrame === null) stellaFrame = requestAnimationFrame(paintStellaSnapshot);
  });

  function messageRow(root) {
    return feed?.rows.find((row) => row.el === root);
  }

  const copyFeedback = new WeakMap();
  async function copyMessage(btn, text) {
    const state = copyFeedback.get(btn) || { title: btn.title };
    copyFeedback.set(btn, state);
    const ok = await copyTextToClipboard(text);
    if (!btn.isConnected) return;
    clearTimeout(state.timer);
    btn.dataset.feedback = ok ? "done" : "failed";
    btn.title = ok ? "已复制" : "复制失败";
    btn.setAttribute("aria-label", btn.title);
    btn.innerHTML = messageIcon(btn.dataset.feedback);
    state.timer = setTimeout(() => {
      delete btn.dataset.feedback;
      btn.title = state.title;
      btn.setAttribute("aria-label", btn.title);
      btn.innerHTML = messageIcon("copy");
    }, 1400);
  }

  const editingFiles = new WeakMap();
  function cancelEditUserMessage(root) {
    editingFiles.delete(root);
    root.querySelector(".msg-editor")?.remove();
    root.classList.remove("is-editing");
    root.querySelector("[data-msg-edit]")?.focus({ preventScroll: true });
  }

  function beginEditUserMessage(root) {
    if (!root || root.classList.contains("is-editing") || controls.active(feed.sid)) return;
    const previous = chatPaneEl.querySelector(".turn-user.is-editing");
    if (previous) cancelEditUserMessage(previous);
    const row = messageRow(root);
    const parsed = row.turn ? parseUserAttachments(turnText(row.turn)) : null;
    const original = parsed?.text ?? row.entry.content;
    const files = [...(parsed?.files || row.entry?.files || [])];
    editingFiles.set(root, files);
    const latest = row.entry && row.entry === feed.rows.findLast((r) => r.entry?.kind === "prompt")?.entry;
    root.classList.add("is-editing");
    root.insertAdjacentHTML("beforeend", `<div class="msg-editor">
      <textarea class="msg-edit-input" rows="1" aria-label="编辑消息"></textarea>
      <div class="msg-edit-actions">
        <span>${chatDisplay.sendKey === "enter" ? "Enter" : "Ctrl + Enter"} 发送 · Esc 取消</span>
        <button type="button" data-msg-edit-cancel>取消</button>
        <button type="button" data-msg-edit-save>${latest ? "重新发送" : "作为新消息发送"}</button>
      </div>
    </div>`);
    const ta = root.querySelector(".msg-edit-input");
    const save = root.querySelector("[data-msg-edit-save]");
    const resize = () => {
      ta.style.height = "auto";
      ta.style.height = ta.scrollHeight + "px";
      save.disabled = !ta.value.trim() && !files.length;
    };
    mountEditFiles(root.querySelector(".msg-editor"), files, resize);
    ta.value = original;
    resize();
    ta.addEventListener("input", resize);
    ta.addEventListener("keydown", (event) => {
      if (event.isComposing) return;
      if (event.key === "Escape") {
        event.preventDefault();
        cancelEditUserMessage(root);
      } else if (isSendKey(event)) {
        event.preventDefault();
        save.click();
      }
    });
    ta.focus({ preventScroll: true });
    ta.setSelectionRange(original.length, original.length);
    root.scrollIntoView({ block: "nearest" });
  }

  function openLogic(cwd) {
    if (!isProMode() || !cwd) return;
    closeGitReview();
    openArchModal(cwd, { onOpenFile: (file,line) => void openCodePreview(cwd,file,{line}) });
  }
  function openGit(cwd) {
    if (!isProMode() || !cwd) return;
    const sid = store.herdr.selectedSessionId;
    if (projectForChanges(sid) === cwd && sessionFor(sid)) return reviewConversation(sid);
    closeLumenPopover({restoreFocus:false});
    openGitReview({host:container.querySelector(".harness-workspace"),cwd,dock:true,recipients:projectRecipients(cwd)});
  }
  const sameReviewPath=(a,b)=>{
    a=localFilePath(a);b=localFilePath(b);
    return Boolean(a&&b&&(/^[a-z]:|^\\/i.test(a)?a.toLowerCase()===b.toLowerCase():a===b));
  };
  function projectAgentTarget(sid,project="",isCurrent=null) {
    const cwd=project||projectForChanges(sid), session=sessionFor(sid);
    if (!cwd || !session || !sameReviewPath(session.cwd,cwd)) return null;
    const same=()=>sameReviewPath(sessionFor(sid)?.cwd,cwd) && (project
      ? (isCurrent?.() ?? selectedLocalProject()===cwd) && libraryRows().some(r=>r.sid===sid && !r.archived)
      : projectForChanges(sid)===cwd);
    const valid=()=>same() && !controls.active(sid) && !activeStreams.has(sid) &&
      (!sid.startsWith("past:") || detailsBySessionId.has(sid));
    return {
      id:sid,cwd,label:`${conversationTitle(session,sid)} · ${session.agent} · ${sid}`,same,valid,
      send:async text=>{
        if(!valid()) throw Error("原会话不可用，未发送");
        // The normal composer attaches messages to the supplied session.
        // Wait for its actual send result; a failed turn must retain review notes.
        const sent=await sendChatMessage(sid,text);
        if(sent!==true)throw Error("Agent 调用未成功；批注已保留，请查看原对话");
      }
    };
  }
  function projectRecipients(cwd,isCurrent=()=>selectedLocalProject()===cwd) {
    return {
      label:cwd, same:isCurrent,
      choices:(root=cwd)=>libraryRows().filter(r=>!r.archived && r.sid.startsWith("chat-") && [cwd,root].some(path=>sameReviewPath(path,r.session.cwd)))
        .map(r=>projectAgentTarget(r.sid,r.session.cwd,isCurrent)).filter(Boolean),
      draft:text=>{
        if (newChatDraft || attachments.has(NEW_FILES)) throw Error("新对话已有草稿或附件，请先处理后再填入。");
        openFolderChat(folderId(cwd));
        const box=subpanelPaneEl.querySelector("#new-chat-prompt");
        if (selectedLocalProject()!==cwd || !box || box.value) throw Error("未能打开此项目的空白对话。");
        fillSlash(box,text);
      },
    };
  }
  function reviewConversation(sid, initialFile="", initialDiff="") {
    if (!isProMode()) return;
    const cwd=projectForChanges(sid),target=projectAgentTarget(sid);
    if (!target) return;
    closeLumenPopover({restoreFocus:false});
    openGitReview({host:container.querySelector(".harness-workspace"),cwd,initialFile,initialDiff,dock:true,target,recipients:projectRecipients(cwd,target.same)});
  }
  function localLinkTarget(path) {
    const cwd = activeSubView.startsWith("galaxia:") ? roomById(activeSubView.slice(8))?.project_dir : selectedLocalProject() || (activeSubView === "chat" ? sessionFor(store.herdr.selectedSessionId)?.cwd : null);
    return { cwd, relative: changeRelativePath(cwd,path), absolute: absoluteFilePath(cwd,path) };
  }
  async function openLocalLink(path,target=localLinkTarget(path)) {
    try {
      if(target.relative && target.cwd) await openProjectFiles(target.cwd,target.relative);
      else if(target.absolute) await showAttachmentPreview({name:target.absolute.replaceAll("\\","/").split("/").pop(),path:target.absolute,external:true,size:0});
      else controls?.setNotice?.("找不到文件所在的项目目录。可右键复制路径。" );
    } catch(err) { controls?.setNotice?.(String(err?.message||err)); }
  }
  container.addEventListener("contextmenu", e => {
    const link=e.target.closest(".md-local-link[data-local-path]");
    if(!link)return;
    const path=link.dataset.localPath||"",target=localLinkTarget(path);
    if(target.absolute)openFileContextMenu(e,target.absolute,()=>openLocalLink(path,target));
  });
  container.addEventListener("click", e => {
    const link=e.target.closest(".md-local-link[data-local-path]");
    if (!link) return; e.preventDefault(); e.stopPropagation();
    if(link.dataset.localPath)void openLocalLink(link.dataset.localPath);
  },true);
  chatPaneEl.addEventListener("click", async (e) => {
    const review=e.target.closest("[data-git-review]");
    if(review){
      const sid=feed?.sid, cwd=projectForChanges(sid), card=review.closest(".herdr-file-change");
      const path=card?.querySelector("[data-copy-change]")?.dataset.copyChange;
      const rel=changeRelativePath(cwd,path);
      if(!rel){controls.setNotice(sid,"该变更文件不属于当前工作目录，未打开其他文件。");return}
      const rec=getChangeRecordForCard(card?.dataset.reviewKey,cwd);
      reviewConversation(sid,rel,rec?.diffs?.join("\n")||"");return;
    }
    const earlier = e.target.closest("[data-load-earlier]");
    if (earlier) { await loadEarlier(earlier); return; }
    const copyChange = e.target.closest("[data-copy-change]");
    const openChange = e.target.closest("[data-open-change]");
    if (copyChange || openChange) {
      const btn = copyChange || openChange;
      const path = btn.closest(".herdr-file-change")?.querySelector("[data-copy-change]")?.dataset.copyChange;
      if (!path || btn.disabled) return;
      const sid = feed?.sid;
      const cwd = projectForChanges(sid);
      const relative = changeRelativePath(cwd, path);
      const label = btn.textContent;
      btn.disabled = true;
      try {
        if (copyChange) btn.textContent = await copyTextToClipboard(path) ? "已复制" : "复制失败";
        else if (relative) {
          const cardEl = btn.closest(".herdr-file-change[data-review-key]");
          const rec = cardEl ? getChangeRecordForCard(cardEl.dataset.reviewKey, cwd) : null;
          if (rec) mergeTurnChange(cwd, rec);
          if (projectForChanges(sid) === cwd && btn.isConnected) await openProjectFiles(cwd, relative);
        }
      } catch { btn.textContent = "无法预览"; }
      finally { setTimeout(() => { btn.disabled = false; btn.textContent = label; }, 1400); }
      return;
    }
    const codeBtn = e.target.closest("[data-copy-code]");
    if (codeBtn) {
      e.__astrismCodeCopied = true;
      await copyMessage(codeBtn, codeBtn.closest(".md-code-block")?.querySelector("pre code")?.textContent);
      return;
    }
    const root = e.target.closest(".turn-user, .turn-assistant, .msg-error");
    if (!root) return;
    const row = messageRow(root);
    if (!row) return;
    const copyBtn = e.target.closest("[data-msg-copy]");
    if (copyBtn) {
      const paused = root.classList.contains("turn-paused");
      const raw = row.turn ? turnText(row.turn) : paused
        ? (row.entry?.parts?.filter(p => p?.kind === "text").map(p => p.text).join("\n\n") || row.entry?.partial || "")
        : row.entry?.content;
      const assistant = paused || row.turn?.role === "assistant" || ["assistant","message"].includes(row.entry?.kind);
      const text = row.turn?.role === "user" ? parseUserAttachments(raw).text : assistant ? assistantContent(raw).text : raw;
      await copyMessage(copyBtn, text);
    } else if (e.target.closest("[data-msg-edit]")) {
      beginEditUserMessage(root);
    } else if (e.target.closest("[data-msg-edit-cancel]")) {
      cancelEditUserMessage(root);
    } else if (e.target.closest("[data-msg-edit-save]") && !controls.active(feed.sid)) {
      const text = root.querySelector(".msg-edit-input").value.trim();
      const files = editingFiles.get(root) || [];
      if (!text && !files.length) return;
      await sendChatMessage(feed.sid, text, row.entry, { files, onAccepted: () => cancelEditUserMessage(root) });
    } else if (e.target.closest("[data-msg-retry]")) {
      const prompt = row.entry.retryPrompt;
      await sendChatMessage(feed.sid, prompt.content, prompt);
    }
  });

  function switchToNewChat(agentType = null) {
    if (agentType) {
      const enabled = getEnabledAgents();
      const found = enabled.find((a) => String(a.agent_type || "").toLowerCase().includes(String(agentType).toLowerCase()));
      if (found) selectedNewChatAgent = found.agent_type;
    }
    switchSubView("new_chat");
    renderSidebar();
  }

  function galaxiaScope() {
    const sid=activeSubView==="chat" && store.herdr.selectedSessionId;
    const session=sid && sessionFor(sid);
    const term=sid && !session && store.herdr.sessions.find(t=>t.id===sid);
    const info=term && transcriptInfoBySessionId.get(sid);
    const room=activeSubView.startsWith("galaxia:") && roomById(activeSubView.slice(8));
    const origin=room || activeSubView==="chief" ? activeSubView : term ? "terminal:"+sid : sid || null;
    const key=session ? conversationKey(session,sid) :
      info?.session_id ? catalogKey(term.agent)+":"+info.session_id : sid;
    const title=session ? conversationTitle(session,sid) :
      room?.title || term?.title || (activeSubView==="new_chat" ? "新对话" : activeTitleEl.textContent || "Galaxia");
    const sources=new Map();
    function add(owner,name,cwd) {
      if (memberGroups.has(owner)) sources.set(owner,{key:owner,title:name,cwd});
    }
    if (key) add(key,title,session?.cwd || term?.project);
    if (room) for (const m of room.members || []) {
      if (m.agent_session_id) add(catalogKey(m.agent_type)+":"+m.agent_session_id,m.display_name,room.project_dir);
    }
    const calls=origin ? galaxiaCalls(store.stella.swarm_rooms,origin) : [];
    const total=[...sources.keys()].reduce((n,k)=>n+memberCounts.get(k),room?.members?.length || 0)
      +calls.reduce((n,r)=>n+(r.members?.length || 0),0);
    const agent = session?.agent || term?.agent || "";
    return {
      owner:origin || activeSubView,title,total,origin,agent,cwd:session?.cwd || term?.project || "",canQuote:!!session || !!room && !room.hive,
      runs:()=>[
        ...(room ? [room.hive ? room : groupRun(room)] : []),
        ...Array.from(sources.values(),source=>nativeRun(source,memberGroups.get(source.key),
          agent=>agentDisplayName(agent,agentsCatalog))),
        ...calls,
      ],
    };
  }

  watchPluginModule("galaxia", "galaxia-panel", mod => {
    galaxia=mod.installGalaxiaPanel(container,{
    isSessionRunning: controls.active,
    scope:galaxiaScope, avatar:type=>agentSvg(type,customAgentIconByType),
    markdown:renderSafeMarkdown, stamp:formatSessionStamp, showBody:showTimelineBody,
    transcript(turns) {
      const bodies=[];
      const html=turns.map((turn,i)=>{
        const prev=i>0 && turns[i-1]?.role==="user" ? turnText(turns[i-1]) : "";
        return renderTurnHtml(turn,bodies,false,{afterSkillCommand:isSkillCommandText(prev)});
      }).join("");
      const fragment=timelineFragment(html,bodies);
      hydrateIris(fragment, makeIrisHydrateOptions(galaxiaScope()?.key || ""));
      fragment.querySelectorAll(".msg-actions").forEach(el=>el.remove());
      return fragment;
    },
    quote:quoteReference,
    openStarmap(roomId) {
      const targetId = roomId || (store.stella.swarm_rooms || []).find((r) => r.hive)?.id || (store.stella.swarm_rooms || [])[0]?.id;
      galaxia?.close({ restore: false });
      if (targetId) openGalaxiaRoom(targetId);
      else openChief();
    },
    copyCode:btn=>copyMessage(btn,btn.closest(".md-code-block")?.querySelector("pre code")?.textContent),
    refresh:()=>{historyLoadedAt=0;return refresh();},
    hasPlan:()=>hasActivePlan(store.herdr.selectedSessionId),
    onOverviewPlanMount:(slotEl)=>paintOverviewPlan(slotEl, store.herdr.selectedSessionId),
    update(room) {
      mergeHive(room);
      if (activeSubView==="chat") renderConversation();
      else if (activeSubView.startsWith("galaxia:")) subpanelPaneEl.__orchPaintSwarmFeed?.();
    },
  });
    return () => { galaxia?.dispose?.(); galaxia=null; };
  });

  container.querySelector("#lumen-session-btn")?.addEventListener("click", (e) => {
    const btn = e.currentTarget;
    const sid = store.herdr.selectedSessionId || "";
    if (!sid || activeSubView !== "chat") return;
    const termSession = store.herdr.sessions.find((s) => s.id === sid);
    const cwd = projectForChanges(sid) || termSession?.project || "";
    const sessionTitle = activeTitleEl?.textContent || sid;
    void openSessionLumenPopover(btn, sid, cwd, sessionTitle);
  });

  syncGalaxiaPluginUi();

  function openProject(path,{workspace=false}={}) {
    rememberDir(path);
    renderSidebar();
    if (workspace && isProMode()) switchSubView("project:"+folderId(path));
    else openFolderChat(folderId(path));
  }
  return { refresh, openGalaxiaPanel:()=>{ if (isGalaxiaPluginActive()) galaxia?.open(); }, openNewGalaxiaRoom:()=>{ if (isSwarmRoomsPluginActive()) openCreateGalaxiaDialog(); }, selectSession:openById, switchToNewChat, openChief, openGalaxiaRoom, openProject, addProjectFolder:path=>{ rememberDir(path); renderSidebar(); }, renderConversation, quickEntries:library.quickEntries };
}
