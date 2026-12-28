import { api } from "../api.js";
import { getService, listServices } from "../plugins/services.js";
import { escapeHtml as esc } from "../store.js";
import { BUILTIN_AGENT_DEFS, agentShortName } from "../../plugins/agents/shared.js";
import {
  LABELS, statusTone, shortAgentLabel, memberDisplayMeta, cleanMessagePreview,
  memberLastMessage, badgeAvatar, agentName, hiveStatus, stateTag, stepText, stepTask,
  handoffRoute,
} from "./galaxia-shared.js";

/* ===== Stella 中心星图画布 & Dispersion 预览确认 ===== */

const lumenSnapshotCache = new Map();
const LUMEN_CACHE_TTL_MS = 15_000;

function stellaStarSvg(size = 15) {
  return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" aria-hidden="true">
    <path d="M12 2.4L14.35 9.65L21.6 12L14.35 14.35L12 21.6L9.65 14.35L2.4 12L9.65 9.65L12 2.4Z" fill="currentColor" fill-opacity="0.22" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/>
    <circle cx="12" cy="12" r="2" fill="currentColor"/>
  </svg>`;
}

export function getPendingDispersion(room) {
  const pd = room?.hive?.pending_dispersion || room?.pending_dispersion || null;
  if (!pd || typeof pd !== "object") return null;
  return { ...pd, status: room.hive?.status ?? pd.status };
}

function dispersionKey(room, pd) {
  return JSON.stringify([room.id, room.project_dir, pd.id, pd.created_at_ms, pd.plan, pd.tasks]);
}

export function syncDispersionDraft(room, ui) {
  const pd = getPendingDispersion(room);
  const waiting = pd?.status === "awaiting_confirm";
  const key = waiting ? dispersionKey(room, pd) : "";
  if (key === ui.dispKey) return;
  ui.dispKey = key;
  ui.dispOpen = waiting;
  ui.dispRejectReason = "";
  ui.dispError = "";
  ui.dispDraft = (waiting && Array.isArray(pd.tasks) ? pd.tasks : []).map((t) => ({
    ...t,
    agent: t.agent || t.agent_type || "codex",
    role: t.role || "",
    task: t.task || t.description || t.brief || "",
    files: normalizeScopeList(t),
    isolate: false,
  }));
}

export async function submitDispersion(room, ui, reject, render, onUpdate) {
  if (ui.dispBusy) return;
  const pd = getPendingDispersion(room);
  if (pd?.status !== "awaiting_confirm" || !pd.id || ui.dispKey !== dispersionKey(room, pd)) {
    render();
    return;
  }
  const key = ui.dispKey;
  const tasks = ui.dispDraft.map((d) => ({
    id: d.id, agent: d.agent, role: d.role, task: d.task, files_boundary: normalizeScopeList(d),
    isolate: Boolean(d.worktree && d.isolate === true),
  }));
  const reason = String(ui.dispRejectReason || "").trim();
  ui.dispBusy = true;
  ui.dispError = "";
  render();
  try {
    const next = reject
      ? await api.galaxiaRejectDispersion(room.id, room.project_dir, pd.id, reason)
      : await api.galaxiaConfirmDispersion(room.id, room.project_dir, pd.id, tasks);
    if (ui.dispKey === key && next?.id === room.id) onUpdate?.(next);
  } catch (err) {
    if (ui.dispKey === key) ui.dispError = String(err?.message || err);
  } finally {
    ui.dispBusy = false;
    render();
  }
}

export function getDispersionMode(room) {
  const m = String(room?.hive?.dispersion_mode || room?.dispersion_mode || getService("galaxia")?.defaultDispersionMode?.() || "confirm").toLowerCase();
  return m === "auto" ? "auto" : "confirm";
}

export function normalizeScopeList(item) {
  const raw = item?.files || item?.files_boundary || item?.write_scope || item?.write_files || item?.scope || item?.file_boundaries || [];
  if (Array.isArray(raw)) {
    return raw.map((x) => String(x || "").trim()).filter(Boolean);
  }
  if (typeof raw === "string" && raw.trim()) {
    return raw.split(/[,;\n]+/).map((x) => x.trim()).filter(Boolean);
  }
  return [];
}

function formatDurationMs(ms) {
  const n = Number(ms || 0);
  if (!Number.isFinite(n) || n <= 0) return "";
  if (n < 1000) return `${Math.round(n)}ms`;
  const secs = Math.floor(n / 1000);
  if (secs < 60) return `${secs}s`;
  const mins = Math.floor(secs / 60);
  const rem = secs % 60;
  return rem ? `${mins}m ${rem}s` : `${mins}m`;
}

function getDispersionAgentOptions(room) {
  const byId = new Map();
  for (const svc of listServices("agent:")) {
    const d = svc.value || {};
    const id = String(d.galaxiaAgentType || d.agentType || d.id || "").trim();
    if (!id || byId.has(id)) continue;
    byId.set(id, String(d.name || d.shortName || agentShortName(id) || id));
  }
  for (const m of room?.members || []) {
    const id = String(m.agent_type || "").trim();
    if (id && !byId.has(id)) byId.set(id, m.display_name || agentShortName(id) || id);
  }
  if (!byId.size) {
    for (const d of BUILTIN_AGENT_DEFS) {
      const id = d.galaxiaAgentType || d.key;
      if (id && !byId.has(id)) byId.set(id, d.name || d.shortName || id);
    }
  }
  return [...byId.entries()].map(([id, label]) => ({ id, label }));
}

function ensureLumenSnapshot(cwd, onReady) {
  const key = String(cwd || "").trim();
  const svc = getService("lumen");
  if (!svc?.getState) return null;
  const cached = lumenSnapshotCache.get(key);
  const now = Date.now();
  if (cached && now - cached.at < LUMEN_CACHE_TTL_MS) return cached.data;
  if (cached?.pending) return cached.data || null;
  lumenSnapshotCache.set(key, { at: cached?.at || 0, data: cached?.data || null, pending: true });
  Promise.resolve()
    .then(() => svc.getState(key || undefined))
    .then((data) => {
      lumenSnapshotCache.set(key, { at: Date.now(), data: data || null, pending: false });
      onReady?.();
    })
    .catch(() => {
      lumenSnapshotCache.set(key, { at: Date.now(), data: cached?.data || null, pending: false });
    });
  return cached?.data || null;
}

function lumenSummaryOf(snap) {
  if (!snap) return null;
  const branch = snap.project_status?.branch || snap.branch || "未检出分支";
  const dirty = snap.stats?.dirty_count ?? (Array.isArray(snap.project_status?.dirty_files) ? snap.project_status.dirty_files.length : 0);
  const reqs =
    snap.stats?.active_requirements ??
    (Array.isArray(snap.user_requirements)
      ? snap.user_requirements.filter((r) => (r.status || "active") === "active").length
      : 0);
  return { branch, dirty, reqs };
}

function buildStarmapNodes(room) {
  const native = room.hive?.mode === "native";
  const steps = Array.isArray(room.hive?.steps) ? room.hive.steps : [];
  const members = Array.isArray(room.members) ? room.members : [];
  const nodes = [];

  if (native || (!steps.length && members.length)) {
    members.forEach((m, idx) => {
      const meta = memberDisplayMeta(m);
      nodes.push({
        id: m.key || m.id || `${m.agent_type}-${idx}`,
        agentType: m.agent_type,
        name: meta.title || m.display_name || agentShortName(m.agent_type),
        role: meta.isTaskTitle ? meta.badge : m.role || "子代理",
        model: m.model || "",
        status: m.status || "idle",
        tone: statusTone(m.status || "idle"),
        summary: memberLastMessage(m) || m.role || "待命中",
        task: m.role || "",
        output: m.record?.last_message || m.record?.summary || m.record?.result || "",
        files: normalizeScopeList(m),
        error: "",
        elapsed: formatDurationMs(m.record?.duration_ms),
        recordKey: native ? m.key : null,
      });
    });
    return nodes;
  }

  const meaningfulSteps = steps.filter((s) => s.kind !== "plan" || steps.length === 1);
  meaningfulSteps.forEach((s, idx) => {
    const rawText = stepText(room, s);
    const task = stepTask(s);
    const started = Number(s.started_at_ms || s.created_at_ms || 0);
    const ended = Number(s.updated_at_ms || s.completed_at_ms || 0);
    const elapsedMs = s.duration_ms || (started && ended && ended >= started ? ended - started : 0);
    const agentKey = s.to_agent || s.target_agent || s.agent || room.hive?.active_agent || "antigravity";
    const route = s.kind === "handoff" ? handoffRoute(room, s) : null;
    nodes.push({
      id: s.id || `step-node-${idx}`,
      stepIdx: idx,
      agentType: agentKey,
      name: route ? `${route.fromName} → ${route.toName}` : agentName(room, agentKey),
      role: s.role || LABELS[s.kind] || s.kind || "子代理",
      model: s.model || members.find((m) => m.agent_type === agentKey)?.model || "",
      status: s.status || "pending",
      tone: statusTone(s.status || "pending"),
      summary: cleanMessagePreview(s.error || rawText || task || s.reason || "等待色散执行…"),
      task: task || s.reason || "",
      output: rawText || "",
      files: normalizeScopeList(s),
      error: s.error || "",
      elapsed: formatDurationMs(elapsedMs),
      replyId: s.reply_id || "",
    });
  });

  if (!nodes.length && members.length) {
    members.forEach((m, idx) => {
      nodes.push({
        id: m.key || m.id || `${m.agent_type}-${idx}`,
        agentType: m.agent_type,
        name: m.display_name || agentShortName(m.agent_type),
        role: m.role || "子代理",
        model: m.model || "",
        status: m.status || "idle",
        tone: statusTone(m.status || "idle"),
        summary: m.role || "待命中",
        task: m.role || "",
        output: "",
        files: normalizeScopeList(m),
        error: "",
        elapsed: "",
      });
    });
  }
  return nodes;
}

export function renderDispersionOverlayHtml(room, ui) {
  const pd = getPendingDispersion(room);
  if (!pd || pd.status !== "awaiting_confirm" || !ui.dispOpen) return "";
  const agents = getDispersionAgentOptions(room);
  const draft = ui.dispDraft || [];
  const busy = Boolean(ui.dispBusy || !pd.id);
  const dis = busy ? "disabled" : "";

  const cardsHtml = draft.length
    ? draft
        .map((task, idx) => {
          const scopes = normalizeScopeList(task);
          const tree = task.worktree;
          const isolation = tree ? `<label class="galaxia-task-tree account-note">
            <span><input type="checkbox" data-disp-field="isolate" data-disp-idx="${idx}" ${task.isolate ? "checked" : ""} ${dis} /> 在独立工作树执行</span>
            <code title="${esc(tree.base.head)}">${esc(tree.base.branch)} @ ${esc(tree.base.head.slice(0,12))} → ${esc(tree.branch)}</code>
            <code>${esc(tree.path)}</code>
            <span>仅检出已提交内容。结束或取消后保留目录和分支。</span>
          </label>` : "";
          const opts = agents
            .map(
              (a) =>
                `<option value="${esc(a.id)}" ${a.id === task.agent ? "selected" : ""}>${esc(a.label)}</option>`
            )
            .join("");
          const hasCur = agents.some((a) => a.id === task.agent);
          const extraOpt = !hasCur && task.agent
            ? `<option value="${esc(task.agent)}" selected>${esc(task.agent)}</option>`
            : "";
          const scopeChips = scopes
            .map(
              (f, fi) =>
                `<span class="galaxia-scope-chip" title="${esc(f)}">${esc(f)}<button type="button" data-disp-scope-del="${idx}:${fi}" aria-label="移除边界" ${dis}>×</button></span>`
            )
            .join("");
          return `<article class="galaxia-disp-card" data-disp-card="${idx}">
            <div class="galaxia-disp-card-top">
              <span class="galaxia-disp-index">${idx + 1}</span>
              <select class="input galaxia-disp-agent-select" data-disp-field="agent" data-disp-idx="${idx}" aria-label="指派 Agent" ${dis}>${opts}${extraOpt}</select>
              <input class="input galaxia-disp-role-input" type="text" data-disp-field="role" data-disp-idx="${idx}" value="${esc(task.role || "")}" placeholder="角色标签（如 后端 / 前端 / 复核）" ${dis} />
              <button type="button" class="btn btn-sm" data-disp-remove="${idx}" ${dis}>移除</button>
            </div>
            <textarea class="input galaxia-disp-task" data-disp-field="task" data-disp-idx="${idx}" rows="2" placeholder="描述该子代理的具体任务与完成标准..." ${dis}>${esc(task.task || task.description || "")}</textarea>
            <div class="galaxia-disp-scopes">
              <span class="account-note" style="font-size:10.5px;">写入边界：</span>
              ${scopeChips || `<span class="account-note" style="font-size:10.5px;">未限定（建议填写）</span>`}
              <input class="input galaxia-scope-add" type="text" data-disp-scope-input="${idx}" placeholder="+ 添加文件/目录后回车" ${dis} />
            </div>
            ${isolation}
          </article>`;
        })
        .join("")
    : `<p class="hive-caption" style="text-align:center;">已移除全部子任务，可退回重拆。</p>`;

  return `<div class="galaxia-dispersion-overlay" role="dialog" aria-modal="false" aria-label="Dispersion 色散预览确认">
    <div class="galaxia-dispersion-panel">
      <header class="galaxia-disp-head">
        <div>
          <h3><span class="stella-emblem" style="width:20px;height:20px;">${stellaStarSvg(13)}</span><span>Dispersion 色散拆解预览</span><span class="galaxia-disp-pill" data-state="awaiting_confirm">待确认 · ${draft.length} 项</span></h3>
          <p>${esc(pd.plan || pd.summary || "Stella 已拆解出以下并行子任务。你可以调整指派 Agent、编辑说明与文件写入边界，确认后派发执行。")}</p>
        </div>
        <button type="button" class="btn btn-sm" data-disp-minimize ${dis}>先看星图</button>
      </header>
      <div class="galaxia-disp-list">${cardsHtml}</div>
      ${ui.dispError ? `<div class="hive-warning" style="padding:0 16px 6px;">${esc(ui.dispError)}</div>` : ""}
      <footer class="galaxia-disp-foot">
        <div class="galaxia-disp-reject-row">
          <input class="input" type="text" data-disp-reject-reason value="${esc(ui.dispRejectReason || "")}" placeholder="退回重拆意见（可选）…" ${dis} />
          <button type="button" class="btn btn-sm" data-disp-reject ${dis}>退回重拆</button>
        </div>
        <div class="galaxia-disp-cta">
          <button type="button" class="btn btn-sm btn-primary" data-disp-confirm ${busy || !draft.length ? "disabled" : ""}>${busy ? "派发中…" : "确认色散派发"}</button>
        </div>
      </footer>
    </div>
  </div>`;
}

function renderStarmapDrawerHtml(room, node, avatar, markdown, ui, projected) {
  if (!node) return "";
  const st = hiveStatus(room);
  const dis = ui.acting || ui.sending ? "disabled" : "";
  const filesHtml = node.files.length
    ? `<div class="galaxia-node-files">${node.files.map((f) => `<span class="galaxia-file-chip" title="${esc(f)}">${esc(f)}</span>`).join("")}</div>`
    : `<span class="account-note">未上报文件写入边界</span>`;

  return `<header class="galaxia-drawer-head">
      ${badgeAvatar(avatar, node.agentType, node.name)}
      <div class="galaxia-drawer-id">
        <strong>${esc(node.name)}</strong>
        <small>${esc([node.role, node.model || shortAgentLabel(node.agentType)].filter(Boolean).join(" · "))}</small>
      </div>
      <button type="button" class="galaxia-drawer-close" data-starmap-drawer-close aria-label="关闭抽屉">×</button>
    </header>
    <div class="galaxia-drawer-body">
      <div class="galaxia-drawer-meta">
        ${stateTag(node.status)}
        ${node.elapsed ? `<span class="tag">耗时 ${esc(node.elapsed)}</span>` : ""}
        <span class="tag">${esc(shortAgentLabel(node.agentType))}</span>
      </div>
      ${node.task ? `<section class="galaxia-drawer-section"><h4>当前任务</h4><div class="galaxia-drawer-output">${esc(node.task)}</div></section>` : ""}
      <section class="galaxia-drawer-section"><h4>文件边界 / 改动</h4>${filesHtml}</section>
      ${node.error ? `<div class="galaxia-drawer-error">${esc(node.error)}</div>` : ""}
      <section class="galaxia-drawer-section">
        <h4>实时输出与结果</h4>
        <div class="galaxia-drawer-output">${node.output ? `<div class="md-body">${markdown(node.output)}</div>` : `<span class="account-note">${node.tone === "running" ? "正在流式执行中…" : "暂无输出记录"}</span>`}</div>
      </section>
      ${node.recordKey ? `<button type="button" class="btn btn-sm" data-open-record="${esc(node.recordKey)}">查看完整子代理转录</button>` : ""}
    </div>
    ${
      projected
        ? ""
        : `<footer class="galaxia-drawer-foot">
            <textarea class="input" data-starmap-steer-input placeholder="针对「${esc(node.name)}」插话引导（steer）…" ${dis}>${esc(ui.drawerSteerText || "")}</textarea>
            <div class="galaxia-drawer-actions">
              <div class="galaxia-drawer-actions-left">
                ${
                  st === "paused"
                    ? `<button type="button" class="btn btn-sm" data-starmap-action="resume" ${dis}>继续</button>`
                    : st === "planning" || st === "running"
                      ? `<button type="button" class="btn btn-sm" data-starmap-action="pause" ${dis}>暂停</button>`
                      : ""
                }
                ${
                  st === "planning" || st === "running" || st === "paused" || st === "awaiting_confirm"
                    ? `<button type="button" class="btn btn-sm" data-starmap-action="cancel" ${dis}>中止</button>`
                    : ""
                }
              </div>
              <button type="button" class="btn btn-sm btn-primary" data-starmap-steer-send ${dis}>发送插话</button>
            </div>
          </footer>`
    }`;
}

function renderStarmap(room, avatar, markdown, ui, projected, lumenSnap) {
  const nodes = buildStarmapNodes(room);
  const st = hiveStatus(room);
  const isBusy = st === "planning" || st === "running" || nodes.some((n) => n.tone === "running");
  const doneCount = nodes.filter((n) => n.tone === "done").length;
  const failCount = nodes.filter((n) => n.tone === "failed").length;
  const totalCount = nodes.length;
  const pct = totalCount ? Math.round((doneCount / totalCount) * 100) : 0;
  const dispMode = getDispersionMode(room);
  const pd = getPendingDispersion(room);
  const awaiting = Boolean(pd && pd.status === "awaiting_confirm");

  const width = 920;
  const height = 560;
  const cx = width / 2;
  const cy = height / 2;
  const rx = nodes.length <= 2 ? 255 : Math.min(310, 235 + nodes.length * 10);
  const ry = nodes.length <= 2 ? 155 : Math.min(192, 148 + nodes.length * 6);
  const lumenX = cx + 335;
  const lumenY = cy - 188;

  const coords = nodes.map((n, idx) => {
    // Avoid overlapping the Lumen satellite at top-right (-30deg)
    const startAngle = nodes.length === 1 ? Math.PI / 2 : -Math.PI * 0.65;
    const angle = startAngle + (idx / Math.max(1, nodes.length)) * Math.PI * 2;
    return {
      node: n,
      x: cx + Math.cos(angle) * rx,
      y: cy + Math.sin(angle) * ry,
    };
  });

  const selectedId = ui.pickedStarNode && nodes.some((n) => n.id === ui.pickedStarNode) ? ui.pickedStarNode : null;
  if (ui.pickedStarNode && !selectedId) ui.pickedStarNode = null;
  const selectedNode = selectedId ? nodes.find((n) => n.id === selectedId) : null;

  const beamsSvg = coords
    .map(({ node, x, y }) => {
      const dx = x - cx;
      const dy = y - cy;
      const mx = cx + dx * 0.5 + dy * 0.14;
      const my = cy + dy * 0.5 - dx * 0.14;
      const stateCls =
        node.tone === "running"
          ? "is-running"
          : node.tone === "done"
            ? "is-done"
            : node.tone === "failed"
              ? "is-failed"
              : "is-pending";
      const cls = [
        "galaxia-beam",
        stateCls,
        selectedId === node.id ? "is-selected" : "",
        selectedId && selectedId !== node.id ? "is-dimmed" : "",
      ]
        .filter(Boolean)
        .join(" ");
      return `<path class="${cls}" d="M${cx.toFixed(1)},${cy.toFixed(1)} Q${mx.toFixed(1)},${my.toFixed(1)} ${x.toFixed(1)},${y.toFixed(1)}" />`;
    })
    .join("");

  const lumenBeam = `<path class="galaxia-beam is-lumen" d="M${cx.toFixed(1)},${cy.toFixed(1)} Q${(cx + 150).toFixed(1)},${(cy - 145).toFixed(1)} ${lumenX.toFixed(1)},${lumenY.toFixed(1)}" />`;

  const lumen = lumenSummaryOf(lumenSnap);
  const lumenHtml = `<button type="button" class="galaxia-lumen-sat" data-open-lumen style="left:${lumenX.toFixed(1)}px;top:${lumenY.toFixed(1)}px" title="打开 Lumen 状态系统">
    <div class="galaxia-lumen-sat-head">
      <strong>◈ Lumen 卫星态</strong>
      <small>${lumen ? "已同步" : "打开"}</small>
    </div>
    <div class="galaxia-lumen-branch">${esc(lumen ? lumen.branch : room.project_dir ? room.project_dir.split(/[\\/]/).pop() : "默认工作区")}</div>
    <div class="galaxia-lumen-stats">
      <span>变更 <strong>${lumen ? lumen.dirty : "--"}</strong></span>
      <span>需求 <strong>${lumen ? lumen.reqs : "--"}</strong></span>
    </div>
  </button>`;

  const agentNodesHtml = coords
    .map(({ node, x, y }) => {
      const isSel = selectedId === node.id;
      const dimmed = Boolean(selectedId && !isSel);
      const cls = [
        "galaxia-agent-node",
        `is-${node.tone}`,
        isSel ? "is-selected" : "",
        dimmed ? "is-dimmed" : "",
      ]
        .filter(Boolean)
        .join(" ");
      const filesHtml = node.files.length
        ? `<div class="galaxia-node-files">${node.files.slice(0, 2).map((f) => `<span class="galaxia-file-chip">${esc(f.split(/[\\/]/).pop() || f)}</span>`).join("")}${node.files.length > 2 ? `<span class="galaxia-file-chip">+${node.files.length - 2}</span>` : ""}</div>`
        : "";
      return `<button type="button" class="${cls}" data-star-node="${esc(node.id)}" style="left:${x.toFixed(1)}px;top:${y.toFixed(1)}px">
        <div class="galaxia-node-head">
          ${badgeAvatar(avatar, node.agentType, node.name)}
          <div class="galaxia-node-id">
            <strong>${esc(node.name)}</strong>
            <span class="galaxia-node-role">${esc(node.role)}</span>
          </div>
          ${stateTag(node.status)}
        </div>
        <p class="galaxia-node-summary">${esc(node.summary || "待命中")}</p>
        ${filesHtml}
      </button>`;
    })
    .join("");

  const centerHtml = `<div class="galaxia-center-node${isBusy ? " is-busy" : ""}" style="left:${cx.toFixed(1)}px;top:${cy.toFixed(1)}px">
    <div class="galaxia-center-head">
      <span class="stella-emblem">${stellaStarSvg(16)}</span>
      <div class="galaxia-center-title">
        <strong>Stella</strong>
        <span>主 Bot · Galaxia 星图中心</span>
      </div>
      ${stateTag(awaiting ? "pending" : st)}
    </div>
    <p class="galaxia-center-goal">${esc(room.goal || room.title || "围绕当前目标色散拆解与并行协作")}</p>
    <div class="galaxia-center-progress">
      <span class="galaxia-center-track"><i style="width:${pct}%"></i></span>
      <span>${doneCount}/${totalCount || 0}</span>
    </div>
    ${
      projected
        ? ""
        : `<div class="galaxia-mode-switch" role="group" aria-label="Dispersion 色散模式">
            <button type="button" class="galaxia-mode-btn${dispMode === "confirm" ? " is-active" : ""}" data-disp-mode="confirm" ${ui.modeBusy ? "disabled" : ""}>确认后色散</button>
            <button type="button" class="galaxia-mode-btn${dispMode === "auto" ? " is-active" : ""}" data-disp-mode="auto" ${ui.modeBusy ? "disabled" : ""}>全自动色散</button>
          </div>`
    }
  </div>`;

  const bannerHtml =
    awaiting && !ui.dispOpen
      ? `<div class="galaxia-disp-banner"><span><strong>Dispersion 待确认：</strong>Stella 拆解了 ${(pd.tasks || []).length} 个子任务，等待你审核后派发。</span><button type="button" class="btn btn-sm btn-primary" data-disp-reopen>打开预览确认</button></div>`
      : "";

  const dispOverlay = renderDispersionOverlayHtml(room, ui);
  const drawerHtml = renderStarmapDrawerHtml(room, selectedNode, avatar, markdown, ui, projected);

  return `<div class="galaxia-starmap-wrap" data-mw="${width}" data-mh="${height}">
    ${bannerHtml}
    <div class="galaxia-starmap-toolbar">
      <div class="galaxia-starmap-stats">
        <strong>${totalCount}</strong><span>子代理节点</span>
        <span class="hive-map-sep">·</span>
        <strong class="${isBusy ? "is-running" : ""}">${doneCount}</strong><span>已完成</span>
        ${failCount > 0 ? `<span class="hive-map-sep">·</span><strong class="is-warn">${failCount}</strong><span>需关注</span>` : ""}
        <span class="hive-map-sep">·</span>
        <span>${dispMode === "auto" ? "全自动色散" : "确认后色散"}</span>
      </div>
      <div class="hive-map-controls" role="group" aria-label="星图缩放控制">
        <button type="button" class="hive-map-btn" data-star-zoom="out" aria-label="缩小" title="缩小">−</button>
        <button type="button" class="hive-map-btn is-readout" data-star-zoom="reset" aria-label="重置为 100%">100%</button>
        <button type="button" class="hive-map-btn" data-star-zoom="in" aria-label="放大" title="放大">+</button>
        <button type="button" class="hive-map-btn" data-star-zoom="fit" aria-label="适配窗口">适配</button>
      </div>
    </div>
    <div class="galaxia-canvas-viewport" aria-label="Stella 中心星图画布">
      <div class="galaxia-stage" style="width:${width}px;height:${height}px">
        <svg class="galaxia-svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}" role="img" aria-label="Stella 与 Galaxia 色散连线">
          <ellipse class="galaxia-orbit-ring" cx="${cx}" cy="${cy}" rx="${rx}" ry="${ry}" />
          <ellipse class="galaxia-orbit-ring is-outer" cx="${cx}" cy="${cy}" rx="${Math.max(rx + 60, 355)}" ry="${Math.max(ry + 36, 215)}" />
          ${lumenBeam}
          ${beamsSvg}
        </svg>
        <div class="galaxia-nodes-layer">
          ${centerHtml}
          ${lumenHtml}
          ${agentNodesHtml}
        </div>
      </div>
      <aside class="galaxia-drawer${selectedNode ? " is-open" : ""}" aria-label="子代理详情抽屉">${drawerHtml}</aside>
      ${dispOverlay}
    </div>
    <div class="galaxia-legend" aria-label="星图连线图例">
      <span><i class="is-running"></i>执行中</span>
      <span><i class="is-done"></i>已完成</span>
      <span><i class="is-pending"></i>待确认 / 暂停</span>
      <span><i class="is-failed"></i>失败 / 中断</span>
      <span><i class="is-lumen"></i>Lumen 状态连接</span>
    </div>
  </div>`;
}
