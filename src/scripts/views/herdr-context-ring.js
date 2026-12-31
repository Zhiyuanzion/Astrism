// Compact Context Window Ring + Small Popover (placed left of the quota capsule).
// Inspired by `dsh context`, compressed to a compact model-picker-style popover.

import { catalogFor, catalogKey } from "./herdr-models.js";
import { escapeHtml } from "../store.js";

const DEFAULT_WINDOW_TOKENS = 128_000;
const SYSTEM_OVERHEAD_TOKENS = 3_600;

function estimateTokens(text) {
  const s = String(text || "");
  if (!s) return 0;
  let cjk = 0;
  for (let i = 0; i < s.length; i++) {
    const code = s.charCodeAt(i);
    if (code >= 0x2e80 && code <= 0x9fff) cjk++;
  }
  const other = s.length - cjk;
  return Math.ceil(cjk * 0.65 + other / 4);
}

function parseWindowTokens(subText, modelId = "") {
  const text = `${subText || ""} ${modelId || ""}`;
  const mMatch = text.match(/\b(\d+(?:\.\d+)?)\s*M\b/i);
  if (mMatch) return Math.round(parseFloat(mMatch[1]) * 1_000_000);
  const kMatch = text.match(/\b(\d+(?:\.\d+)?)\s*K\b/i);
  if (kMatch) return Math.round(parseFloat(kMatch[1]) * 1_000);
  if (/gemini|claude/i.test(modelId)) return 200_000;
  if (/gpt-6|codex/i.test(modelId)) return 400_000;
  return DEFAULT_WINDOW_TOKENS;
}

function formatTokens(n) {
  if (!Number.isFinite(n) || n <= 0) return "0";
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(n % 1_000_000 === 0 ? 0 : 1)}M`;
  if (n >= 1_000) return `${(n / 1_000).toFixed(n >= 100_000 ? 0 : 1)}K`;
  return String(Math.round(n));
}

function computeContextStats({ agent, model, logs = [], detail = null }) {
  const cached = catalogFor(agent);
  const native = catalogKey(agent) === "native";
  model ||= cached?.configuredModel || detail?.model || "";
  const entry = cached?.models?.find((m) => m.id === model || m.label === model);
  const latest = logs.findLast(item => item?.raw?.agent_meta?.contextUsage);
  const snapshot = latest?.raw.agent_meta.contextUsage || detail?.context_usage;
  const selected = entry?.id || model;
  const reported = snapshot?.model || latest?.raw.agent_meta.model;
  // An external CLI can report "model" while its catalog uses "provider/model".
  const matches = !selected || reported === selected || (!native && (!reported
    || String(selected).endsWith("/" + reported) || String(reported).endsWith("/" + selected)));
  const usage = Number.isFinite(snapshot?.input) && snapshot.input >= 0 && matches ? snapshot : null;
  const knownWindow = usage?.window || entry?.context_length;
  const windowTokens = knownWindow || parseWindowTokens(entry?.sub, model);

  let messageTokens = 0;
  let toolTokens = 0;
  let turnCount = 0;
  let toolCount = 0;
  let lastMeta = null;

  const turns = Array.isArray(detail?.turns) && detail.turns.length ? detail.turns : null;
  if (turns) {
    for (const t of turns) {
      if (t.role === "user") turnCount++;
      const blocks = Array.isArray(t.blocks) ? t.blocks : [];
      if (!blocks.length && t.content) {
        messageTokens += estimateTokens(t.content);
        continue;
      }
      for (const b of blocks) {
        const type = b.block_type || b.type || "";
        if (type === "tool_use" || type === "tool_result") {
          if (type === "tool_use") toolCount++;
          toolTokens += estimateTokens(b.text || b.content || b.output_preview || b.input_preview || "");
        } else {
          messageTokens += estimateTokens(b.text || b.content || "");
        }
      }
    }
  }

  for (const item of logs) {
    if (!item) continue;
    if (!turns || native) {
      if (item.kind === "prompt") {
        turnCount++;
        messageTokens += estimateTokens(item.content);
      } else if (item.kind === "assistant" || item.kind === "message") {
        messageTokens += estimateTokens(item.content);
        const tools = item.raw?.agent_meta?.tools || item.tools || [];
        if (Array.isArray(tools)) {
          toolCount += tools.length;
          for (const t of tools) {
            toolTokens += estimateTokens(t?.input || t?.name) + estimateTokens(t?.output);
          }
        }
      } else if (item.kind === "tool") {
        toolTokens += estimateTokens(item.content);
      }
    }
    if (item.raw?.agent_meta) {
      lastMeta = item.raw.agent_meta;
    }
  }

  const hasActivity = turnCount > 0 || messageTokens > 0 || toolTokens > 0;
  const systemTokens = hasActivity ? SYSTEM_OVERHEAD_TOKENS : 0;
  const usedTokens = usage?.input ?? (systemTokens + messageTokens + toolTokens);
  const freeTokens = Math.max(0, windowTokens - usedTokens);
  const pct = windowTokens > 0 ? Math.min(100, (usedTokens / windowTokens) * 100) : 0;

  return {
    modelLabel: entry?.label || model || cached?.configuredLabel || "默认模型",
    usage,
    windowEstimated: !knownWindow,
    windowTokens,
    systemTokens,
    messageTokens,
    toolTokens,
    usedTokens,
    freeTokens,
    turnCount,
    toolCount,
    pct,
    lastMeta,
  };
}

export function renderContextRing(host, { agent = "", model = "", logs = [], detail = null } = {}) {
  if (!host) return;
  const stats = computeContextStats({ agent, model, logs, detail });
  const pctInt = stats.pct > 0 && stats.pct < 1 ? stats.pct.toFixed(2) : Math.round(stats.pct);
  const estimate = stats.usedTokens && (!stats.usage || stats.usage.estimated) ? "~" : "";
  const summary = `${pctInt}% · ${estimate}${formatTokens(stats.usedTokens)} / ${stats.windowEstimated ? "~" : ""}${formatTokens(stats.windowTokens)}`;
  const tone = stats.pct >= 85 ? "is-danger" : stats.pct >= 60 ? "is-warn" : "";
  const r = 9;
  const circ = 2 * Math.PI * r;
  const dashOffset = circ * (1 - Math.max(0, Math.min(1, stats.pct / 100)));

  const wasOpen = Boolean(host.querySelector(".context-popover:not(.is-hidden)"));
  const sysW = stats.windowTokens ? (stats.systemTokens / stats.windowTokens) * 100 : 0;
  const msgW = stats.windowTokens ? (stats.messageTokens / stats.windowTokens) * 100 : 0;
  const toolW = stats.windowTokens ? (stats.toolTokens / stats.windowTokens) * 100 : 0;

  const metaBits = [
    stats.modelLabel,
    stats.windowEstimated && "窗口大小为估算值",
    stats.lastMeta?.tokens > 0 && `上轮 ${formatTokens(stats.lastMeta.tokens)} tok`,
    stats.lastMeta?.tps > 0 && `${Number(stats.lastMeta.tps).toFixed(1)} tok/s`,
  ].filter(Boolean).join(" · ");

  host.innerHTML = `
    <button type="button" class="context-ring-trigger ${tone}" data-ctx-trigger aria-expanded="${wasOpen}" title="上下文窗口 · ${summary}">
      <svg class="context-ring-svg" viewBox="0 0 24 24" aria-hidden="true">
        <circle class="context-ring-bg" cx="12" cy="12" r="${r}" />
        <circle class="context-ring-fg" cx="12" cy="12" r="${r}" stroke-dasharray="${circ.toFixed(2)}" stroke-dashoffset="${dashOffset.toFixed(2)}" />
      </svg>
    </button>
    <div class="context-popover${wasOpen ? "" : " is-hidden"}" data-ctx-popover role="dialog" aria-label="上下文窗口详情">
      <div class="ctx-pop-head">
        <span class="ctx-pop-title">上下文窗口</span>
        <span class="ctx-pop-summary ${tone}">${summary}</span>
      </div>
      <div class="ctx-pop-bar" aria-hidden="true">
        ${stats.usage ? `<span class="ctx-seg-msg" style="width:${stats.pct}%"></span>` : `
        <span class="ctx-seg-sys" style="width:${sysW.toFixed(2)}%"></span>
        <span class="ctx-seg-msg" style="width:${msgW.toFixed(2)}%"></span>
        <span class="ctx-seg-tool" style="width:${toolW.toFixed(2)}%"></span>`}
      </div>
      <div class="ctx-pop-rows">
        ${stats.usage ? `
        <div class="ctx-pop-row">
          <span class="ctx-pop-key"><i class="ctx-dot-msg"></i>${stats.usage.source === "window" ? "当前占用" : "最近请求输入"}${stats.usage.estimated ? "（估算）" : ""}</span>
          <span class="ctx-pop-val">${estimate}${formatTokens(stats.usedTokens)}</span>
        </div>` : `
        <div class="ctx-pop-row">
          <span class="ctx-pop-key"><i class="ctx-dot-sys"></i>系统与工具</span>
          <span class="ctx-pop-val">~${formatTokens(stats.systemTokens)}</span>
        </div>
        <div class="ctx-pop-row">
          <span class="ctx-pop-key"><i class="ctx-dot-msg"></i>对话消息${stats.turnCount ? ` (${stats.turnCount} 轮)` : ""}</span>
          <span class="ctx-pop-val">~${formatTokens(stats.messageTokens)}</span>
        </div>
        <div class="ctx-pop-row">
          <span class="ctx-pop-key"><i class="ctx-dot-tool"></i>工具输出${stats.toolCount ? ` (${stats.toolCount} 次)` : ""}</span>
          <span class="ctx-pop-val">~${formatTokens(stats.toolTokens)}</span>
        </div>
        `}
        <div class="ctx-pop-row is-muted">
          <span class="ctx-pop-key"><i class="ctx-dot-free"></i>剩余空间</span>
          <span class="ctx-pop-val">${formatTokens(stats.freeTokens)}</span>
        </div>
      </div>
      <div class="ctx-pop-foot" title="${escapeHtml(metaBits)}">${escapeHtml(metaBits)}</div>
    </div>`;

  const trigger = host.querySelector("[data-ctx-trigger]");
  const popover = host.querySelector("[data-ctx-popover]");
  trigger?.addEventListener("click", (e) => {
    e.stopPropagation();
    const opening = popover.classList.contains("is-hidden");
    for (const p of document.querySelectorAll(".model-popover, .telemetry-popover, .context-popover")) {
      if (p !== popover) p.classList.add("is-hidden");
    }
    popover.classList.toggle("is-hidden", !opening);
    trigger.setAttribute("aria-expanded", String(opening));
  });
  popover?.addEventListener("click", (e) => e.stopPropagation());
}
