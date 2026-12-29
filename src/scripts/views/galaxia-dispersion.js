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
          const isolation = tree ? `<label data-pro-only class="galaxia-task-tree account-note">
            <span><input type="checkbox" data-disp-field="isolate" data-disp-idx="${idx}" ${task.isolate ? "checked" : ""} ${dis} /> 在独立工作树执行</span>
            <code title="${esc(tree.base.head)}">${esc(tree.base.branch)} @ ${esc(tree.base.head.slice(0,12))} → ${esc(tree.branch)}</code>
            <code>${esc(tree.path)}</code>
            <span>仅检出已提交内容。结束或取消后保留目录和分支。</span>
          </label>
          <div class="galaxia-isolation-summary account-note">将在独立目录执行 <code>${esc(tree.path)}</code>。可切换到 Pro 修改。</div>` : "";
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
