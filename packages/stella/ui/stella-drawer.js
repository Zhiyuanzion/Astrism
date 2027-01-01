import {
  downloads,
  mirageService,
  STEP_STATUS_MAP,
  KIND_LABELS,
  formatAge,
  applyStellaStateSnapshot,
  docsSnapshotGate,
  getAgentSelectOptions,
  normalizeAgentKey,
} from "./stella-shared.js";
import { api } from "astrism/scripts/api.js";
import { renderMemoryCloudSvg } from "./memory-cloud.js";
import { mountPopoverSelect } from "astrism/scripts/popover-select.js";
import { escapeHtml, store } from "astrism/scripts/store.js";

// Document edits are session-local and keyed by filename. Only an explicit
// save writes to disk; redraws and switching tabs must not discard drafts.
const DOC_KEYS = {
  "SOUL.md": "soul_md",
  "AGENTS.md": "agents_md",
  "USER.md": "user_md",
  "MEMORY.md": "memory_md",
};

function getDocumentEditor(uiState) {
  return uiState.documentEditor ??= {
    drafts: new Map(),
    pending: new Set(),
    tips: new Map(),
  };
}

function savedDocumentText(name) {
  return String((store.stella.docs || {})[DOC_KEYS[name]] ?? "");
}

function documentText(uiState, name) {
  const editor = getDocumentEditor(uiState);
  return editor.drafts.has(name)
    ? editor.drafts.get(name)
    : savedDocumentText(name);
}

function documentStatus(uiState, name) {
  const editor = getDocumentEditor(uiState);
  if (editor.pending.has(name)) return `正在保存 ${name}…`;
  return editor.tips.get(name) || (editor.drafts.has(name) ? "有未保存的修改" : "自动注入总控与群聊提示词");
}

const DREAMING_CATEGORY_LABELS = {
  profile: "画像",
  preference: "偏好",
  constraint: "约束",
  project: "项目",
  timeline: "时间线",
  fact: "事实",
};

function getDreamingTakeoverContext() {
  const svc = mirageService();
  const takingOver = Boolean(svc && svc.isTakingOverStella?.());
  if (!takingOver) {
    return {
      takingOver: false,
      svc: null,
      snap: null,
      memories: store.stella.memories || [],
    };
  }
  const snap = svc.getSnapshot?.() || null;
  const items = Array.isArray(snap?.items) ? snap.items : [];
  const memories = items
    .filter((it) => it.temporal_state !== "expired")
    .map((it) => ({
      id: it.id,
      tag: DREAMING_CATEGORY_LABELS[it.category] || it.category || "事实",
      content: it.content,
      pinned: Boolean(it.pinned),
      created_at_ms: it.updated_at_ms || it.created_at_ms || 0,
      scope: it.scope || "global",
      fromDreaming: true,
    }));
  return { takingOver: true, svc, snap, memories };
}

function openMemoryCloudModal() {
  const existing = document.getElementById("hub-cloud-modal");
  if (existing) existing.remove();
  const backdrop = document.createElement("div");
  backdrop.id = "hub-cloud-modal";
  backdrop.className = "hub-modal-backdrop";
  backdrop.innerHTML = `
    <div class="hub-modal" style="width:min(760px, 92vw);max-width:92vw;">
      <div class="hub-modal-head">
        <h4>长期记忆关联云图</h4>
        <button class="icon-mini-btn" type="button" id="cloud-modal-close">✕</button>
      </div>
      <div class="mem-cloud-modal-stage" id="cloud-modal-stage"></div>
      <div class="account-note" id="cloud-modal-preview">请选择记忆</div>
    </div>
  `;
  document.body.appendChild(backdrop);

  const stage = backdrop.querySelector("#cloud-modal-stage");
  const preview = backdrop.querySelector("#cloud-modal-preview");
  let selTag = "";
  let selId = "";

  function paint() {
    const { memories } = getDreamingTakeoverContext();
    stage.innerHTML = renderMemoryCloudSvg(memories, {
      selectedTag: selTag,
      selectedId: selId,
      width: 680,
      height: 360,
    });
  }
  paint();

  stage.addEventListener("click", (e) => {
    const tagNode = e.target.closest("[data-cloud-tag]");
    if (tagNode) {
      selTag = selTag === tagNode.dataset.cloudTag ? "" : tagNode.dataset.cloudTag;
      selId = "";
      preview.textContent = selTag ? `已聚焦标签：${selTag}` : "显示全部记忆节点";
      paint();
      return;
    }
    const memNode = e.target.closest("[data-cloud-mem]");
    if (memNode) {
      const { memories } = getDreamingTakeoverContext();
      const m = memories.find((x) => x.id === memNode.dataset.cloudMem);
      selId = m?.id || "";
      if (m) {
        preview.textContent = `[${m.tag}] ${m.pinned ? "(置顶) " : ""}${m.content}`;
      }
      paint();
    }
  });

  backdrop.querySelector("#cloud-modal-close").addEventListener("click", () => backdrop.remove());
}

const SELF_ACTION_TOOLS = new Set([
  "create_agent_session",
  "send_to_session",
  "run_command",
  "hashline_write",
  "manage_memory",
]);

const SCHED_INTERVAL_PRESETS = [
  { minutes: 15, label: "15m" },
  { minutes: 30, label: "30m" },
  { minutes: 60, label: "1h" },
  { minutes: 360, label: "6h" },
  { minutes: 1440, label: "24h" },
];

function cleanSnippet(text, max = 72) {
  const clean = String(text || "")
    .replace(/```[\s\S]*?```/g, " ")
    .replace(/[#>*`_~\[\]]/g, " ")
    .replace(/\s+/g, " ")
    .trim();
  if (!clean) return "";
  return clean.length > max ? `${clean.slice(0, max - 1)}…` : clean;
}

function extractTraceSessionId(trace) {
  if (trace?.ref_id) return String(trace.ref_id).trim();
  if (trace?.name === "send_to_session" || trace?.name === "create_agent_session") {
    const raw = `${trace.summary || ""} ${trace.detail || ""}`;
    const m = raw.match(/\b((?:chat|nexus|sched)-[A-Za-z0-9_-]{6,})\b/);
    if (m) return m[1];
  }
  return "";
}

function formatIntervalLabel(minutes) {
  const mins = Math.max(1, Number(minutes) || 60);
  if (mins >= 1440 && mins % 1440 === 0) return `每 ${mins / 1440} 天`;
  if (mins >= 60 && mins % 60 === 0) return `每 ${mins / 60} 小时`;
  return `每 ${mins} 分钟`;
}

function formatNextRunText(nextRunMs) {
  const ts = Number(nextRunMs) || 0;
  if (!ts) return "";
  const diff = ts - Date.now();
  if (diff <= 60_000) return "即将执行";
  if (diff < 3_600_000) return `${Math.ceil(diff / 60_000)} 分钟后`;
  if (diff < 86_400_000) return `${Math.round(diff / 3_600_000)} 小时后`;
  return `${Math.round(diff / 86_400_000)} 天后`;
}

function collectActivityItems({ agentDisplayName } = {}) {
  const items = [];
  const linkedRoomIds = new Set();

  // 1. Live streaming tool calls (Stella currently executing)
  const liveTools = store.stella.thinking && Array.isArray(store.stella.streamingTools)
    ? store.stella.streamingTools
    : [];
  if (liveTools.length) {
    const latest = liveTools[liveTools.length - 1];
    const runningCount = liveTools.filter((t) => t.status === "running").length;
    items.push({
      id: "live-turn",
      source: "self",
      badge: "自主执行",
      inProgress: true,
      status: "live",
      title: latest.label || latest.name || "执行工具中",
      subtitle: cleanSnippet(latest.summary || latest.detail || `正在执行 ${runningCount || liveTools.length} 项操作`),
      count: liveTools.length,
      timestamp: Date.now(),
      traces: liveTools,
    });
  }

  // 2. Dispatched missions (plans confirmed & dispatched)
  for (const mis of store.stella.missions || []) {
    const steps = Array.isArray(mis.steps) ? mis.steps : [];
    for (const st of steps) {
      if (st.kind === "swarm" && st.ref_id) linkedRoomIds.add(st.ref_id);
    }
    const inProgress =
      mis.status === "active" ||
      steps.some((st) => st.status === "pending" || st.status === "dispatched");
    const hasErr = mis.status === "partial_failed" || steps.some((st) => st.status === "failed");
    const activeStep = steps.find((st) => st.status === "dispatched" || st.status === "pending");
    const failedStep = steps.find((st) => st.status === "failed");
    const doneCount = steps.filter((st) => st.status === "done").length;
    const subtitle = activeStep
      ? `进行中：${activeStep.title || KIND_LABELS[activeStep.kind] || activeStep.kind}`
      : failedStep
      ? `失败：${failedStep.error || failedStep.title || "步骤异常"}`
      : steps.length
      ? `${doneCount}/${steps.length} 步已完成`
      : "已派发执行";

    items.push({
      id: `mis-${mis.id}`,
      source: "dispatched",
      badge: "已派发",
      inProgress,
      status: inProgress ? "live" : hasErr ? "err" : "done",
      title: mis.goal || "调度任务",
      subtitle: cleanSnippet(subtitle),
      count: steps.length,
      timestamp: mis.updated_at_ms || mis.created_at_ms || 0,
      steps,
    });
  }

  // 3. Galaxia rooms not already represented by a dispatched mission step
  for (const room of store.stella.swarm_rooms || []) {
    if (!room?.id || linkedRoomIds.has(room.id)) continue;
    const members = Array.isArray(room.members) ? room.members : [];
    const inProgress =
      ["planning", "running", "working"].includes(room.hive?.status) ||
      members.some((m) => m.status === "working");
    const lastMsg = Array.isArray(room.messages) && room.messages.length
      ? room.messages[room.messages.length - 1]
      : null;
    items.push({
      id: `room-${room.id}`,
      source: "dispatched",
      badge: "群聊协作",
      inProgress,
      status: inProgress ? "live" : room.hive?.status === "failed" ? "err" : "done",
      title: room.title || "Galaxia 协作群聊",
      subtitle: cleanSnippet(room.goal || lastMsg?.content || `${members.length} 名成员`),
      count: members.length || null,
      timestamp: room.updated_at_ms || room.created_at_ms || 0,
      jump: { kind: "galaxia", id: room.id, title: "进入群聊" },
    });
  }

  // 4. Stella's own Work-mode tool executions from conversation history
  for (const msg of store.stella.messages || []) {
    if (msg.role !== "nexus") continue;
    const traces = Array.isArray(msg.tool_traces) ? msg.tool_traces : [];
    if (!traces.length) continue;
    const hasAgentDispatch = traces.some(
      (t) => t.name === "create_agent_session" || t.name === "send_to_session"
    );
    const primary = traces.find((t) => SELF_ACTION_TOOLS.has(t.name)) || traces[0];
    const hasErr = traces.some((t) => t.status === "error");
    const singleRef = traces.length === 1 ? extractTraceSessionId(primary) : "";
    const titleSummary = primary.summary ? cleanSnippet(primary.summary, 28) : "";
    const title = titleSummary
      ? `${primary.label || primary.name} · ${titleSummary}`
      : primary.label || primary.name || "自主执行";
    const subtitle = cleanSnippet(msg.content || primary.detail || primary.summary || "");

    items.push({
      id: `self-${msg.id}`,
      source: "self",
      badge: hasAgentDispatch ? "自主派发" : "自主执行",
      inProgress: false,
      status: hasErr ? "err" : "done",
      title,
      subtitle,
      count: traces.length > 1 ? traces.length : null,
      timestamp: msg.timestamp_ms || 0,
      traces,
      jump: singleRef ? { kind: "session", id: singleRef, title: "打开会话" } : null,
    });
  }

  // 5. Scheduled runs (currently running or previously executed)
  for (const s of store.stella.schedules || []) {
    const running = s.last_status === "运行中";
    if (!running && !s.last_run_ms) continue;
    const targetLabel =
      s.kind === "agent" && typeof agentDisplayName === "function"
        ? agentDisplayName(s.target)
        : s.target;
    const hasErr = String(s.last_status || "").includes("失败");
    items.push({
      id: `sched-${s.id}`,
      source: "self",
      badge: "定时触发",
      inProgress: running,
      status: running ? "live" : hasErr ? "err" : "done",
      title: s.name || "定时任务",
      subtitle: cleanSnippet(`${targetLabel} · ${s.last_status || "已执行"}`),
      count: null,
      timestamp: running ? Date.now() : s.last_run_ms || 0,
      scheduleId: s.id,
      payloadPreview: s.payload || "",
    });
  }

  items.sort((a, b) => {
    if (a.inProgress !== b.inProgress) return a.inProgress ? -1 : 1;
    return (b.timestamp || 0) - (a.timestamp || 0);
  });

  return items;
}

function renderStatusDotHtml(status) {
  if (status === "live") {
    return `<span class="stella-act-dot is-live" aria-label="进行中"></span>`;
  }
  if (status === "err") {
    return `<span class="stella-act-dot is-err" aria-label="失败"></span>`;
  }
  return `<span class="stella-act-dot is-done" aria-label="已完成"></span>`;
}

function renderActivityDetailHtml(item) {
  if (Array.isArray(item.steps) && item.steps.length) {
    return `
      <div class="stella-act-detail">
        ${item.steps
          .map((st) => {
            const badge = STEP_STATUS_MAP[st.status] || STEP_STATUS_MAP.pending;
            const jumpBtn =
              st.kind === "agent" && st.ref_id
                ? `<button class="icon-mini-btn" type="button" data-orch-jump-session="${escapeHtml(st.ref_id)}" title="打开会话">↗</button>`
                : st.kind === "swarm" && st.ref_id
                ? `<button class="icon-mini-btn" type="button" data-orch-jump-galaxia="${escapeHtml(st.ref_id)}" title="进入群聊">↗</button>`
                : st.kind === "aria2" && st.status === "done"
                ? `<button class="icon-mini-btn" type="button" data-orch-jump-aria2 title="查看下载">↗</button>`
                : "";
            return `
              <div class="stella-act-subrow">
                <span class="stella-act-subname" title="${escapeHtml(st.title || "")}">${escapeHtml(st.title || KIND_LABELS[st.kind] || st.kind)}</span>
                <div class="stella-act-submeta">
                  <span class="stella-pill-state ${badge.cls}">${escapeHtml(badge.text)}</span>
                  ${jumpBtn}
                </div>
              </div>
              ${st.error ? `<div class="stella-act-suberr">${escapeHtml(st.error)}</div>` : ""}
            `;
          })
          .join("")}
      </div>
    `;
  }

  if (Array.isArray(item.traces) && item.traces.length) {
    return `
      <div class="stella-act-detail">
        ${item.traces
          .map((t) => {
            const cls = t.status === "running" ? "is-live" : t.status === "error" ? "is-err" : "is-done";
            const sid = extractTraceSessionId(t);
            return `
              <div class="stella-act-subrow">
                <span class="stella-act-subdot ${cls}"></span>
                <span class="stella-act-subname" title="${escapeHtml(t.summary || t.detail || "")}">
                  <strong>${escapeHtml(t.label || t.name || "工具")}</strong>
                  ${t.summary ? `<span class="stella-act-subtext">${escapeHtml(cleanSnippet(t.summary, 42))}</span>` : ""}
                </span>
                ${
                  sid
                    ? `<button class="icon-mini-btn" type="button" data-orch-jump-session="${escapeHtml(sid)}" title="打开会话">↗</button>`
                    : ""
                }
              </div>
              ${t.status === "error" && t.detail ? `<div class="stella-act-suberr">${escapeHtml(cleanSnippet(t.detail, 90))}</div>` : ""}
            `;
          })
          .join("")}
      </div>
    `;
  }

  if (item.payloadPreview) {
    return `<div class="stella-act-detail"><div class="stella-act-payload">${escapeHtml(item.payloadPreview)}</div></div>`;
  }

  return "";
}

function renderActivityRowHtml(item, expandedSet) {
  const hasDetail = Boolean(
    (item.steps && item.steps.length) ||
    (item.traces && item.traces.length) ||
    item.payloadPreview
  );
  const isExpanded = hasDetail && expandedSet.has(item.id);
  const jumpHtml = item.jump
    ? item.jump.kind === "galaxia"
      ? `<button class="stella-act-jump" type="button" data-orch-jump-galaxia="${escapeHtml(item.jump.id)}" title="${escapeHtml(item.jump.title)}">↗</button>`
      : `<button class="stella-act-jump" type="button" data-orch-jump-session="${escapeHtml(item.jump.id)}" title="${escapeHtml(item.jump.title)}">↗</button>`
    : "";

  return `
    <div class="stella-act-item ${isExpanded ? "is-open" : ""} ${item.inProgress ? "is-live" : ""}" data-act-item="${escapeHtml(item.id)}">
      <div class="stella-act-row ${hasDetail ? "is-expandable" : ""}" ${hasDetail ? `data-act-toggle="${escapeHtml(item.id)}"` : ""}>
        ${renderStatusDotHtml(item.status)}
        <div class="stella-act-main">
          <div class="stella-act-top">
            <span class="stella-act-title" title="${escapeHtml(item.title)}">${escapeHtml(item.title)}</span>
            ${item.count ? `<span class="stella-act-count">· ${item.count}</span>` : ""}
          </div>
          ${item.subtitle ? `<div class="stella-act-sub">${escapeHtml(item.subtitle)}</div>` : ""}
        </div>
        <div class="stella-act-right">
          <span class="stella-act-badge is-${item.source}">${escapeHtml(item.badge)}</span>
          ${item.timestamp ? `<span class="stella-act-age">${escapeHtml(item.inProgress ? "进行中" : formatAge(item.timestamp))}</span>` : ""}
          ${jumpHtml}
          ${hasDetail ? `<span class="stella-act-chev" aria-hidden="true">›</span>` : ""}
        </div>
      </div>
      ${isExpanded ? renderActivityDetailHtml(item) : ""}
    </div>
  `;
}

export function renderDrawerBodyHtml(tab, uiState, { agentDisplayName } = {}) {
  if (tab === "missions") {
    const allItems = collectActivityItems({ agentDisplayName });
    const filter = uiState.activityFilter || "all";
    const query = String(uiState.activityQuery || "").trim().toLowerCase();
    const expandedSet = uiState.activityExpanded instanceof Set ? uiState.activityExpanded : (uiState.activityExpanded = new Set());

    const dispatchedCount = allItems.filter((i) => i.source === "dispatched").length;
    const selfCount = allItems.filter((i) => i.source === "self").length;

    const filtered = allItems.filter((item) => {
      if (filter !== "all" && item.source !== filter) return false;
      if (query) {
        const hay = `${item.title} ${item.subtitle} ${item.badge}`.toLowerCase();
        if (!hay.includes(query)) return false;
      }
      return true;
    });

    const liveItems = filtered.filter((i) => i.inProgress);
    const recentItems = filtered.filter((i) => !i.inProgress);

    return `
      <div class="stella-panel-head">
        <div class="stella-panel-title-wrap">
          <span class="stella-panel-title">动态</span>
          ${liveItems.length ? `<span class="stella-panel-live-pill">${liveItems.length} 进行中</span>` : ""}
        </div>
        <div class="stella-panel-actions">
          <button class="stella-icon-btn ${uiState.activitySearchOpen || query ? "is-active" : ""}" type="button" data-act-search-toggle title="搜索动态" aria-label="搜索动态">
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="7"/><path d="M20 20l-3.5-3.5"/></svg>
          </button>
        </div>
      </div>

      ${
        uiState.activitySearchOpen || query
          ? `<div class="stella-panel-search">
              <input class="input stella-panel-search-input" id="orch-act-search" type="search" placeholder="筛选标题、工具或结果..." value="${escapeHtml(uiState.activityQuery || "")}" />
            </div>`
          : ""
      }

      <div class="stella-filter-pills" role="tablist" aria-label="动态筛选">
        ${[
          ["all", "全部", allItems.length],
          ["dispatched", "已派发", dispatchedCount],
          ["self", "自主执行", selfCount],
        ]
          .map(
            ([val, label, cnt]) =>
              `<button class="stella-filter-pill ${filter === val ? "is-active" : ""}" type="button" data-act-filter="${val}">${label}${cnt ? `<span>${cnt}</span>` : ""}</button>`
          )
          .join("")}
      </div>

      ${
        !filtered.length
          ? `<div class="stella-quiet-empty">${query || filter !== "all" ? "暂无匹配动态" : "暂无动态"}</div>`
          : `
            ${
              liveItems.length
                ? `<div class="stella-act-section">
                    <div class="stella-act-section-label">进行中</div>
                    <div class="stella-act-list">${liveItems.map((it) => renderActivityRowHtml(it, expandedSet)).join("")}</div>
                  </div>`
                : ""
            }
            ${
              recentItems.length
                ? `<div class="stella-act-section">
                    ${liveItems.length ? `<div class="stella-act-section-label">近期记录</div>` : ""}
                    <div class="stella-act-list">${recentItems.map((it) => renderActivityRowHtml(it, expandedSet)).join("")}</div>
                  </div>`
                : ""
            }
          `
      }
    `;
  }

  if (tab === "cloud") {
    const { takingOver, snap, memories } = getDreamingTakeoverContext();
    const dreamApplied =
      snap?.stats?.applied_agent_count ?? (snap?.agents_catalog || []).filter((a) => a.enabled).length;
    const dreamTotal = snap?.stats?.total_agent_count ?? (snap?.agents_catalog || []).length;
    const filtered = uiState.cloudTag
      ? memories.filter((m) => (m.tag || "未分类") === uiState.cloudTag)
      : memories;
    const selectedMem = uiState.cloudMemId
      ? memories.find((m) => m.id === uiState.cloudMemId)
      : null;

    return `
      ${
        takingOver
          ? `<div class="mrg-orch-notice" data-orch-dreaming-banner>
              <span class="mrg-orch-notice-text">已由 <strong>Mirage</strong> 接管 · ${dreamApplied}/${dreamTotal} 目标</span>
              <span class="mrg-orch-notice-actions">
                <button class="btn btn-sm" type="button" data-orch-dream-now>整理</button>
                <button class="btn btn-sm" type="button" data-orch-dream-open>工作台 ↗</button>
              </span>
            </div>`
          : ""
      }
      <div class="mem-cloud-wrap">
        <div class="mem-cloud-head">
          <span>知识关联云图</span>
          <div style="display:flex;gap:5px;align-items:center;">
            ${
              uiState.cloudTag
                ? `<button class="btn btn-sm" type="button" data-orch-cloud-clear-tag>全部</button>`
                : ""
            }
            <button class="btn btn-sm" type="button" data-orch-cloud-expand>放大云图</button>
            ${
              memories.length
                ? `<button class="btn btn-sm btn-danger" type="button" data-orch-mem-clear-all title="清空全部长期记忆并同步 MEMORY.md">清空记忆</button>`
                : ""
            }
          </div>
        </div>
        <div class="mem-cloud-canvas" data-orch-cloud-stage>
          ${renderMemoryCloudSvg(memories, {
            selectedTag: uiState.cloudTag,
            selectedId: uiState.cloudMemId,
            width: 300,
            height: 196,
          })}
        </div>
        ${
          selectedMem
            ? `<div class="mem-cloud-selected"><strong>[${escapeHtml(selectedMem.tag)}]</strong> ${escapeHtml(selectedMem.content)}</div>`
            : ""
        }
      </div>

      <form class="stella-mini-form" data-orch-form="memory">
        <div style="display:flex;gap:6px;">
          <input class="input" name="tag" placeholder="${takingOver ? "分类：偏好 / 约束 / 项目 / 事实" : "标签，如：架构 / 偏好"}" required />
          <label class="toggle-check" style="flex-shrink:0;">
            <input type="checkbox" name="pinned" checked />
            <span>置顶</span>
          </label>
        </div>
        <textarea class="input" name="content" rows="2" placeholder="${takingOver ? "直接写入 Mirage 跨 Agent 记忆..." : "写入长期记忆..."}" required></textarea>
        <button class="btn btn-sm btn-primary" type="submit">写入记忆节点</button>
      </form>

      <div class="stella-drawer-list">
        ${
          filtered.length
            ? filtered
                .map(
                  (m) => `
                <div class="stella-drawer-card ${m.pinned ? "is-pinned" : ""}">
                  <div class="stella-drawer-card-head">
                    <div style="display:flex;align-items:center;gap:4px;">
                      <span class="tag">${escapeHtml(m.tag || "记忆")}</span>
                      ${
                        m.fromDreaming
                          ? `<span class="tag">${m.scope === "global" ? "统一" : escapeHtml(m.scope)}</span>`
                          : ""
                      }
                    </div>
                    <span class="account-note">${escapeHtml(formatAge(m.created_at_ms))}</span>
                  </div>
                  <div class="stella-mem-text">${escapeHtml(m.content)}</div>
                  <div style="display:flex;gap:6px;margin-top:6px;">
                    <button class="btn btn-sm ${m.pinned ? "btn-primary" : ""}" type="button" data-orch-mem-pin="${escapeHtml(m.id)}">${
                    m.pinned ? "已置顶" : "置顶"
                  }</button>
                    <button class="btn btn-sm btn-danger" type="button" data-orch-mem-del="${escapeHtml(m.id)}">删除</button>
                  </div>
                </div>
              `
                )
                .join("")
            : `<div class="empty-state">暂无匹配记忆</div>`
        }
      </div>
    `;
  }

  if (tab === "docs") {
    const docs = store.stella.docs || {};
    const activeDoc = uiState.activeDoc || "SOUL.md";
    const editor = getDocumentEditor(uiState);
    const docContent = documentText(uiState, activeDoc);
    return `
      <div class="doc-editor-wrap">
        <div class="doc-editor-tabs">
          ${Object.keys(DOC_KEYS)
            .map(
              (name) =>
                `<button class="tab-btn ${activeDoc === name ? "is-active" : ""}" type="button" data-orch-doc-tab="${name}">${name}</button>`
            )
            .join("")}
        </div>
        <div class="account-note" style="font-family:var(--font-mono);word-break:break-all;">${escapeHtml(
          docs.docs_dir || "本地 Markdown 身份与规则档案"
        )}</div>
        ${activeDoc !== "MEMORY.md" && docs.default_profile_revision ? `<div class="account-note">${(docs.differing_defaults || []).includes(activeDoc) ? `当前档案与内置默认 v${escapeHtml(String(docs.default_profile_revision))} 不同；保留原内容，不自动覆盖。` : `内置默认 v${escapeHtml(String(docs.default_profile_revision))}`}</div>` : ""}
        <textarea class="input input-mono doc-textarea" id="orch-doc-textarea" data-orch-doc-name="${activeDoc}" rows="13">
${escapeHtml(docContent)}</textarea>
        <div style="display:flex;align-items:center;justify-content:space-between;gap:8px;">
          <span class="account-note" id="orch-doc-tip">${escapeHtml(documentStatus(uiState, activeDoc))}</span>
          <button class="btn btn-sm btn-primary" type="button" data-orch-doc-save="${activeDoc}"${editor.pending.has(activeDoc) ? " disabled" : ""}>保存 ${activeDoc}</button>
        </div>
      </div>
    `;
  }

  if (tab === "schedules") {
    const schedules = Array.isArray(store.stella.schedules) ? store.stella.schedules : [];
    const activeSchedules = schedules.filter((s) => s.enabled);
    const pausedSchedules = schedules.filter((s) => !s.enabled);
    const editing = uiState.schedEditingId
      ? schedules.find((s) => s.id === uiState.schedEditingId) || null
      : null;
    const composerOpen = Boolean(uiState.schedComposerOpen || editing);
    const formKind = uiState.schedKindValue || editing?.kind || "agent";
    const formInterval = Math.max(1, Number(editing?.interval_minutes) || 60);

    const renderSchedCard = (s) => {
      const isRunning = s.last_status === "运行中";
      const hasErr = String(s.last_status || "").includes("失败");
      const dotCls = isRunning ? "is-live" : hasErr ? "is-err" : s.enabled ? "is-done" : "is-muted";
      const targetLabel =
        s.kind === "agent" && typeof agentDisplayName === "function"
          ? agentDisplayName(s.target)
          : s.target;
      const nextText = s.enabled && !isRunning ? formatNextRunText(s.next_run_ms) : "";
      const metaParts = [
        targetLabel,
        s.last_status || (s.enabled ? "等待执行" : "已暂停"),
        nextText,
      ].filter(Boolean);
      const ariaDisabled = s.kind === "aria2" && !downloads();

      return `
        <div class="stella-sched-item ${s.enabled ? "" : "is-paused"} ${isRunning ? "is-live" : ""}">
          <div class="stella-sched-top">
            <div class="stella-sched-title-row">
              <span class="stella-act-dot ${dotCls}"></span>
              <span class="stella-sched-name" title="${escapeHtml(s.name)}">${escapeHtml(s.name)}</span>
              <span class="stella-sched-freq">${escapeHtml(formatIntervalLabel(s.interval_minutes))}</span>
            </div>
            <button
              class="stella-switch ${s.enabled ? "is-on" : ""}"
              type="button"
              role="switch"
              aria-checked="${s.enabled ? "true" : "false"}"
              title="${s.enabled ? "暂停定时任务" : "开启定时任务"}"
              data-orch-sched-toggle="${escapeHtml(s.id)}"
              data-on="${s.enabled ? "1" : "0"}"
            ><span class="stella-switch-thumb"></span></button>
          </div>
          <div class="stella-sched-meta">${escapeHtml(metaParts.join(" · "))}</div>
          ${s.payload ? `<div class="stella-sched-payload">${escapeHtml(s.payload)}</div>` : ""}
          <div class="stella-sched-actions">
            <button class="stella-ghost-btn" type="button" data-orch-sched-run="${escapeHtml(s.id)}" ${ariaDisabled || isRunning ? "disabled" : ""}>${
              ariaDisabled ? "下载插件已停用" : isRunning ? "运行中…" : "立即运行"
            }</button>
            <button class="stella-ghost-btn" type="button" data-orch-sched-edit="${escapeHtml(s.id)}">编辑</button>
            <button class="stella-ghost-btn is-danger" type="button" data-orch-sched-del="${escapeHtml(s.id)}">删除</button>
          </div>
        </div>
      `;
    };

    return `
      <div class="stella-panel-head">
        <div class="stella-panel-title-wrap">
          <span class="stella-panel-title">定时</span>
          ${activeSchedules.length ? `<span class="stella-panel-count">${activeSchedules.length} 运行中</span>` : ""}
        </div>
        <div class="stella-panel-actions">
          <button class="stella-icon-btn ${composerOpen ? "is-active" : ""}" type="button" data-orch-sched-new title="${composerOpen ? "收起表单" : "新建定时任务"}" aria-label="新建定时任务">
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round"><path d="M12 5v14M5 12h14"/></svg>
          </button>
        </div>
      </div>

      ${
        composerOpen
          ? `<form class="stella-sched-form" data-orch-form="schedule">
              <div class="stella-sched-form-head">
                <span>${editing ? "编辑定时任务" : "新建定时任务"}</span>
                <button class="stella-icon-btn" type="button" data-orch-sched-cancel title="关闭">✕</button>
              </div>
              <input class="input" name="name" value="${escapeHtml(editing?.name || "")}" placeholder="任务名称，如：每日额度巡检" required />
              <div class="stella-sched-grid">
                <div id="orch-sched-kind-host"></div>
                ${
                  formKind === "agent"
                    ? `<div id="orch-sched-target-host"></div>`
                    : `<input class="input input-mono" name="target" value="${escapeHtml(editing?.target || "")}" placeholder="下载 URL" required />`
                }
              </div>
              <div class="stella-sched-interval-row">
                <div class="stella-sched-presets">
                  ${SCHED_INTERVAL_PRESETS.map(
                    (p) =>
                      `<button class="stella-preset-chip ${formInterval === p.minutes ? "is-active" : ""}" type="button" data-sched-preset="${p.minutes}">${p.label}</button>`
                  ).join("")}
                </div>
                <label class="stella-sched-min-wrap">
                  <input class="input input-mono" id="orch-sched-interval" name="interval" type="number" min="1" value="${formInterval}" />
                  <span>分</span>
                </label>
              </div>
              <textarea class="input" name="payload" rows="2" placeholder="${formKind === "aria2" ? "下载备注或说明..." : "定时派发给 Agent 的执行指令..."}" required>${escapeHtml(editing?.payload || "")}</textarea>
              <div class="stella-sched-form-foot">
                <button class="btn btn-sm" type="button" data-orch-sched-cancel>取消</button>
                <button class="btn btn-sm btn-primary" type="submit">${editing ? "保存修改" : "创建定时"}</button>
              </div>
            </form>`
          : ""
      }

      ${
        !schedules.length && !composerOpen
          ? `<div class="stella-quiet-empty">
              <div>暂无定时任务</div>
              <button class="btn btn-sm" type="button" data-orch-sched-new style="margin-top:8px;">+ 新建定时任务</button>
            </div>`
          : `
            ${
              activeSchedules.length
                ? `<div class="stella-act-section">
                    ${pausedSchedules.length ? `<div class="stella-act-section-label">运行中</div>` : ""}
                    <div class="stella-sched-list">${activeSchedules.map(renderSchedCard).join("")}</div>
                  </div>`
                : ""
            }
            ${
              pausedSchedules.length
                ? `<div class="stella-act-section">
                    <div class="stella-act-section-label">已暂停</div>
                    <div class="stella-sched-list">${pausedSchedules.map(renderSchedCard).join("")}</div>
                  </div>`
                : ""
            }
          `
      }
    `;
  }

  return "";
}

export function wireDrawerInteractions(
  drawerBodyEl,
  uiState,
  rerenderDrawer,
  { openHerdrSession, openGalaxiaRoom, agentSvg, agentDisplayName } = {}
) {
  const actSearchInput = drawerBodyEl.querySelector("#orch-act-search");
  if (actSearchInput) {
    actSearchInput.addEventListener("input", () => {
      uiState.activityQuery = actSearchInput.value;
      const pos = actSearchInput.selectionStart ?? actSearchInput.value.length;
      rerenderDrawer();
      const next = drawerBodyEl.querySelector("#orch-act-search");
      if (next) {
        next.focus();
        next.setSelectionRange(pos, pos);
      }
    });
  }

  const schedKindHost = drawerBodyEl.querySelector("#orch-sched-kind-host");
  if (schedKindHost) {
    uiState.schedKindValue = (downloads() && uiState.schedKindValue) || "agent";
    mountPopoverSelect(schedKindHost, {
      value: uiState.schedKindValue,
      dropDirection: "down",
      compact: true,
      options: [
        { value: "agent", label: "派给 Agent" },
        ...(downloads() ? [{ value: "aria2", label: downloads().name + " 下载" }] : []),
      ],
      onChange: (val) => {
        uiState.schedKindValue = val;
        rerenderDrawer();
      },
    });
  }

  const schedTargetHost = drawerBodyEl.querySelector("#orch-sched-target-host");
  if (schedTargetHost) {
    const agentOpts = getAgentSelectOptions(agentSvg, agentDisplayName);
    const current = normalizeAgentKey(uiState.schedTargetValue || store.stella.brain_agent || "antigravity");
    const effective = agentOpts.some((o) => o.value === current)
      ? current
      : agentOpts[0]?.value || current;
    uiState.schedTargetValue = effective;
    mountPopoverSelect(schedTargetHost, {
      value: effective,
      dropDirection: "down",
      compact: true,
      options: agentOpts,
      onChange: (val) => {
        uiState.schedTargetValue = val;
      },
    });
  }

  const intervalInput = drawerBodyEl.querySelector("#orch-sched-interval");
  if (intervalInput) {
    intervalInput.addEventListener("input", () => {
      const val = Number(intervalInput.value);
      for (const chip of drawerBodyEl.querySelectorAll("[data-sched-preset]")) {
        chip.classList.toggle("is-active", Number(chip.dataset.schedPreset) === val);
      }
    });
  }

  const textarea = drawerBodyEl.querySelector("#orch-doc-textarea");
  if (textarea) {
    const name = textarea.dataset.orchDocName;
    // Setting value explicitly preserves leading newlines and exact Unicode
    // text independently of HTML textarea parsing.
    textarea.value = documentText(uiState, name);
    textarea.addEventListener("input", () => {
      const editor = getDocumentEditor(uiState);
      // While a write is pending, the old saved text may no longer be the
      // eventual saved version. Preserve the user's latest intent until it settles.
      if (!editor.pending.has(name) && textarea.value === savedDocumentText(name)) {
        editor.drafts.delete(name);
      } else {
        editor.drafts.set(name, textarea.value);
      }
      editor.tips.delete(name);
      const tip = drawerBodyEl.querySelector("#orch-doc-tip");
      if (tip) tip.textContent = documentStatus(uiState, name);
    });
  }

  drawerBodyEl.onclick = async (e) => {
    if (e.target.closest("[data-orch-dream-now]")) {
      await mirageService()?.dreamNow?.({ force: true, prefer_llm: true });
      await docsSnapshotGate.read().catch(() => {});
      rerenderDrawer();
      return;
    }
    if (e.target.closest("[data-orch-dream-agents]")) {
      mirageService()?.openAgents?.();
      return;
    }
    if (e.target.closest("[data-orch-dream-open]")) {
      mirageService()?.open?.();
      return;
    }
    const cloudExpand = e.target.closest("[data-orch-cloud-expand]");
    if (cloudExpand) {
      openMemoryCloudModal();
      return;
    }
    const cloudClear = e.target.closest("[data-orch-cloud-clear-tag]");
    if (cloudClear) {
      uiState.cloudTag = "";
      uiState.cloudMemId = "";
      rerenderDrawer();
      return;
    }
    const cloudTagEl = e.target.closest("[data-cloud-tag]");
    if (cloudTagEl) {
      uiState.cloudTag = uiState.cloudTag === cloudTagEl.dataset.cloudTag ? "" : cloudTagEl.dataset.cloudTag;
      uiState.cloudMemId = "";
      rerenderDrawer();
      return;
    }
    const cloudMemEl = e.target.closest("[data-cloud-mem]");
    if (cloudMemEl) {
      uiState.cloudMemId = uiState.cloudMemId === cloudMemEl.dataset.cloudMem ? "" : cloudMemEl.dataset.cloudMem;
      rerenderDrawer();
      return;
    }

    const docTab = e.target.closest("[data-orch-doc-tab]");
    if (docTab) {
      const nextDoc = docTab.dataset.orchDocTab;
      if (!Object.hasOwn(DOC_KEYS, nextDoc) || nextDoc === (uiState.activeDoc || "SOUL.md")) return;
      uiState.activeDoc = nextDoc;
      rerenderDrawer();
      return;
    }

    const docSave = e.target.closest("[data-orch-doc-save]");
    if (docSave) {
      const docName = docSave.dataset.orchDocSave;
      const field = drawerBodyEl.querySelector("#orch-doc-textarea");
      const editor = getDocumentEditor(uiState);
      if (!Object.hasOwn(DOC_KEYS, docName) || editor.pending.has(docName) ||
          field?.dataset.orchDocName !== docName) return;
      const content = field.value;
      editor.drafts.set(docName, content);
      editor.pending.add(docName);
      editor.tips.delete(docName);
      docSave.disabled = true;
      const initialTip = drawerBodyEl.querySelector("#orch-doc-tip");
      if (initialTip) initialTip.textContent = documentStatus(uiState, docName);
      try {
        const { accepted } = await docsSnapshotGate.write(docName, content);
        if (!accepted) throw new Error("Document save not accepted");
        if (editor.drafts.get(docName) === content ||
            editor.drafts.get(docName) === savedDocumentText(docName)) {
          editor.drafts.delete(docName);
          editor.tips.set(docName, `已保存 ${docName}`);
        } else {
          editor.tips.set(docName, "已保存之前的版本，仍有未保存的修改");
        }
      } catch (err) {
        // A failed write leaves the saved version unchanged. If the user
        // reverted to that version while waiting, it is no longer a draft.
        if (editor.drafts.get(docName) === savedDocumentText(docName)) {
          editor.drafts.delete(docName);
        }
        editor.tips.set(docName, `保存失败: ${String(err?.message || err)}`);
      } finally {
        editor.pending.delete(docName);
        // The user may have switched tabs or continued typing during await.
        // Refresh the live field only if its draft is resolved. This also
        // reflects a normalized backend return without erasing a newer edit.
        const current = drawerBodyEl.querySelector("#orch-doc-textarea");
        if (current?.dataset.orchDocName === docName) {
          if (!editor.drafts.has(docName) && current.value !== savedDocumentText(docName)) {
            current.value = savedDocumentText(docName);
          }
          const tip = drawerBodyEl.querySelector("#orch-doc-tip");
          if (tip) tip.textContent = documentStatus(uiState, docName);
          const button = drawerBodyEl.querySelector("[data-orch-doc-save]");
          if (button) button.disabled = false;
        }
        // A background read may have been suppressed during this write.
        // Refresh after the final queued write; dirty drafts survive redraw.
        if (!docsSnapshotGate.pendingWrites) {
          const refreshed = await docsSnapshotGate.read().catch(() => null);
          if (refreshed?.accepted) rerenderDrawer();
        }
      }
      return;
    }

    const actSearchToggle = e.target.closest("[data-act-search-toggle]");
    if (actSearchToggle) {
      uiState.activitySearchOpen = !uiState.activitySearchOpen;
      if (!uiState.activitySearchOpen) uiState.activityQuery = "";
      rerenderDrawer();
      if (uiState.activitySearchOpen) drawerBodyEl.querySelector("#orch-act-search")?.focus();
      return;
    }

    const actFilter = e.target.closest("[data-act-filter]");
    if (actFilter) {
      uiState.activityFilter = actFilter.dataset.actFilter || "all";
      rerenderDrawer();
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
      downloads()?.open?.();
      return;
    }

    const actToggle = e.target.closest("[data-act-toggle]");
    if (actToggle) {
      const id = actToggle.dataset.actToggle;
      const set = uiState.activityExpanded instanceof Set
        ? uiState.activityExpanded
        : (uiState.activityExpanded = new Set());
      if (set.has(id)) set.delete(id);
      else set.add(id);
      rerenderDrawer();
      return;
    }

    if (e.target.closest("[data-orch-sched-new]")) {
      const willOpen = !(uiState.schedComposerOpen || uiState.schedEditingId);
      uiState.schedEditingId = null;
      uiState.schedComposerOpen = willOpen;
      if (willOpen) {
        uiState.schedKindValue = "agent";
        uiState.schedTargetValue = store.stella.brain_agent || "antigravity";
      }
      rerenderDrawer();
      return;
    }

    if (e.target.closest("[data-orch-sched-cancel]")) {
      uiState.schedComposerOpen = false;
      uiState.schedEditingId = null;
      rerenderDrawer();
      return;
    }

    const schedPreset = e.target.closest("[data-sched-preset]");
    if (schedPreset) {
      const mins = Number(schedPreset.dataset.schedPreset) || 60;
      const inp = drawerBodyEl.querySelector("#orch-sched-interval");
      if (inp) inp.value = String(mins);
      for (const chip of drawerBodyEl.querySelectorAll("[data-sched-preset]")) {
        chip.classList.toggle("is-active", chip === schedPreset);
      }
      return;
    }

    const schedEdit = e.target.closest("[data-orch-sched-edit]");
    if (schedEdit) {
      const id = schedEdit.dataset.orchSchedEdit;
      const found = (store.stella.schedules || []).find((s) => s.id === id);
      if (found) {
        uiState.schedEditingId = found.id;
        uiState.schedComposerOpen = true;
        uiState.schedKindValue = found.kind || "agent";
        if (found.kind === "agent") uiState.schedTargetValue = found.target || store.stella.brain_agent || "antigravity";
        rerenderDrawer();
      }
      return;
    }

    const memPin = e.target.closest("[data-orch-mem-pin]");
    if (memPin) {
      const { takingOver, svc } = getDreamingTakeoverContext();
      if (takingOver && svc?.togglePin) {
        await svc.togglePin(memPin.dataset.orchMemPin);
      } else {
        const next = await api.stellaToggleMemoryPin(memPin.dataset.orchMemPin);
        applyStellaStateSnapshot(next);
      }
      await docsSnapshotGate.read().catch(() => {});
      rerenderDrawer();
      return;
    }

    const memClearAll = e.target.closest("[data-orch-mem-clear-all]");
    if (memClearAll) {
      const { takingOver, svc } = getDreamingTakeoverContext();
      const msg = takingOver
        ? "确认清空全部长期记忆（含 Mirage 记忆与 MEMORY.md）？此操作不可撤销。"
        : "确认清空 Stella 的全部长期记忆与 MEMORY.md？此操作不可撤销。";
      if (!window.confirm(msg)) return;
      const next = await api.stellaClearMemories();
      applyStellaStateSnapshot(next);
      if (takingOver && svc?.refresh) {
        await svc.refresh().catch(() => {});
      }
      uiState.cloudTag = "";
      uiState.cloudMemId = "";
      await docsSnapshotGate.read().catch(() => {});
      rerenderDrawer();
      return;
    }

    const memDel = e.target.closest("[data-orch-mem-del]");
    if (memDel) {
      const { takingOver, svc } = getDreamingTakeoverContext();
      if (takingOver && svc?.deleteItem) {
        await svc.deleteItem(memDel.dataset.orchMemDel);
      } else {
        const next = await api.stellaDeleteMemory(memDel.dataset.orchMemDel);
        applyStellaStateSnapshot(next);
      }
      await docsSnapshotGate.read().catch(() => {});
      rerenderDrawer();
      return;
    }

    const schedToggle = e.target.closest("[data-orch-sched-toggle]");
    if (schedToggle) {
      applyStellaStateSnapshot(
        await api.stellaToggleSchedule(schedToggle.dataset.orchSchedToggle, schedToggle.dataset.on !== "1")
      );
      rerenderDrawer();
      return;
    }

    const schedRun = e.target.closest("[data-orch-sched-run]");
    if (schedRun) {
      applyStellaStateSnapshot(await api.stellaRunScheduleNow(schedRun.dataset.orchSchedRun));
      rerenderDrawer();
      return;
    }

    const schedDel = e.target.closest("[data-orch-sched-del]");
    if (schedDel) {
      const delId = schedDel.dataset.orchSchedDel;
      if (uiState.schedEditingId === delId) {
        uiState.schedEditingId = null;
        uiState.schedComposerOpen = false;
      }
      applyStellaStateSnapshot(await api.stellaDeleteSchedule(delId));
      rerenderDrawer();
    }
  };

  drawerBodyEl.onsubmit = async (e) => {
    e.preventDefault();
    const formType = e.target.dataset.orchForm;
    if (formType === "memory") {
      const fd = new FormData(e.target);
      const tag = String(fd.get("tag") || "").trim() || "笔记";
      const content = String(fd.get("content") || "").trim();
      const pinned = Boolean(fd.get("pinned"));
      if (!content) return;
      const { takingOver, svc } = getDreamingTakeoverContext();
      if (takingOver && svc?.upsertItem) {
        await svc.upsertItem({
          category: tag,
          content,
          pinned,
          scope: "global",
          temporal_state: "active",
          sources: ["nexus"],
        });
      } else {
        applyStellaStateSnapshot(await api.stellaAddMemory(tag, content, pinned));
      }
      await docsSnapshotGate.read().catch(() => {});
      rerenderDrawer();
    } else if (formType === "schedule") {
      const fd = new FormData(e.target);
      const kind = uiState.schedKindValue || "agent";
      const name = String(fd.get("name") || "").trim();
      const target = kind === "agent"
        ? String(uiState.schedTargetValue || store.stella.brain_agent || "antigravity").trim()
        : String(fd.get("target") || "").trim();
      const payload = String(fd.get("payload") || "").trim();
      const intervalMinutes = Math.max(1, Number(fd.get("interval")) || 60);
      if (!name || !target || !payload) return;
      const editingId = uiState.schedEditingId || null;
      const existing = editingId ? (store.stella.schedules || []).find((s) => s.id === editingId) : null;
      applyStellaStateSnapshot(
        await api.stellaUpsertSchedule({
          id: editingId,
          name,
          kind,
          target,
          payload,
          intervalMinutes,
          enabled: existing ? Boolean(existing.enabled) : true,
        })
      );
      uiState.schedComposerOpen = false;
      uiState.schedEditingId = null;
      rerenderDrawer();
    }
  };
}
