import { renderMail, playMail, traceAgentName } from "./trace-mail.js";
import { canonicalAgentKey } from "../../plugins/agents/shared.js";
import { toolLabelByName } from "./tool-labels.js";
import { api } from "../api.js";
import { escapeHtml as esc, subscribeStore } from "../store.js";

const CALLER_LABELS = {
  all: "全部",
  chat: "主聊天",
  stella: "Stella",
  swarm: "群聊",
  galaxia: "分光",
  background: "后台",
  mission: "任务",
};

const STATUS_LABELS = {
  injected: "已注入",
  active: "参与执行",
  skipped: "已跳过",
  dedup: "复聊去重",
  fallback: "降级回退",
  error: "错误",
  running: "运行中",
  ok: "完成",
  cancelled: "已中止",
};

function fmtTime(ms) {
  if (!ms) return "--";
  return new Date(ms).toLocaleTimeString("zh-CN", { hour12: false });
}

function fmtDur(ms) {
  if (ms == null) return "进行中";
  if (ms < 1000) return `${ms}ms`;
  return `${(ms / 1000).toFixed(1)}s`;
}

function callerLabel(c) {
  return CALLER_LABELS[c] || c || "未知";
}

function statusLabel(s) {
  return STATUS_LABELS[s] || s || "未知";
}

function transportLabel(transport) {
  return ({
    "native-agent": "Aureole 内置",
    "aureole-worker": "Aureole 独立进程",
    "herdr-acp": "Herdr · ACP",
    "streaming-cli": "流式 CLI",
    "codex-cli": "Codex CLI",
    "claude-cli": "Claude CLI",
    "stella-llm": "Stella 模型网关",
    resolving: "正在连接",
  })[transport] || transport || "未知";
}

const tokenFormat = n => n == null ? "—" : Number(n).toLocaleString("zh-CN");
function compactToken(n) {
  if (n == null || !Number.isFinite(n)) return "—";
  if (n >= 1_000_000) return (n / 1_000_000).toFixed(n >= 10_000_000 ? 0 : 1).replace(/\.0$/, "") + "M";
  if (n >= 1_000) return (n / 1_000).toFixed(n >= 10_000 ? 0 : 1).replace(/\.0$/, "") + "K";
  return String(Math.round(n));
}
const jsonText = value => JSON.stringify(value, null, 2);
const bytes = value => new TextEncoder().encode(JSON.stringify(value)).length;
const BLOCK_LABELS = {
  system: "系统提示词", injection: "Astrism 注入", tools: "工具", conversation: "会话内容", input: "用户输入",
  reasoning: "思考过程", call: "工具调用", result: "工具结果",
};

function itemLabel(kind, value, index) {
  if (kind === "tools") {
    return value?.function?.name || value?.name || `工具 #${index + 1}`;
  }
  if (kind === "call") {
    return value?.function?.name || value?.name || value?.functionCall?.name || `调用 #${index + 1}`;
  }
  if (kind === "system") {
    if (index === 0) return "Agent 提示词";
    const raw = typeof value === "string" ? value : typeof value?.content === "string" ? value.content : "";
    const first = raw.trim().split(/\r?\n/)[0]?.replace(/^[#*\-\s【\[]+/, "").slice(0, 18);
    return first || `系统段 #${index + 1}`;
  }
  if (kind === "injection") {
    const raw = typeof value === "string" ? value : typeof value?.content === "string" ? value.content : "";
    if (/Mirage|长期记忆/i.test(raw)) return "Mirage 记忆";
    if (/Lumen|项目活态|工作轨迹/i.test(raw)) return "Lumen 状态";
    if (/项目约定|AGENTS\.md|agent\.md|技能/i.test(raw)) return "项目约定与技能";
    if (/协作模式|Plan|规划/i.test(raw)) return "协作模式";
    if (/Hypernova/i.test(raw)) return "Hypernova";
    if (/终端对话/.test(raw)) return "终端上下文";
    const first = raw.trim().split(/\r?\n/)[0]?.replace(/^[#*\-\s【\[<]+/, "").slice(0, 18);
    return first || `Astrism 注入 #${index + 1}`;
  }
  if (kind === "result") {
    return value?.name || value?.tool_call_id?.slice(0, 12) || `工具返回 #${index + 1}`;
  }
  if (kind === "input") return `用户 #${index + 1}`;
  if (kind === "conversation") return `回复 #${index + 1}`;
  if (kind === "reasoning") return `思考 #${index + 1}`;
  return `${BLOCK_LABELS[kind] || kind} #${index + 1}`;
}

// Group the view only. Keep request order and objects intact for inspection.
function contextBlocks(payload) {
  if (!payload) return [];
  const groups = new Map();
  function add(kind, value) {
    if (value == null) return;
    if (!groups.has(kind)) groups.set(kind, { kind, label: BLOCK_LABELS[kind], content: [], items: [], weight: 0 });
    const group = groups.get(kind);
    const w = bytes(value);
    group.items.push({ label: itemLabel(kind, value, group.content.length), weight: w, content: value });
    group.content.push(value);
    group.weight += w;
  }
  for (const key of ["system", "systemInstruction", "instructions"]) add("system", payload[key]);
  for (const def of payload.tools || []) {
    for (const tool of def.functionDeclarations || [def]) add("tools", tool);
  }
  const messages = payload.messages || payload.contents || payload.input || [];
  if (typeof messages === "string") add("input", messages);
  else for (const msg of messages) {
    if (["developer", "system"].includes(msg.role)) { add("system", msg); continue; }
    if (msg.role === "tool" || msg.type === "function_call_output") { add("result", msg); continue; }
    if (msg.type === "function_call") { add("call", msg); continue; }
    if (msg.type === "reasoning") { add("reasoning", msg); continue; }
    const kind = msg.role === "user" ? "input" : "conversation";
    const parts = Array.isArray(msg.content) ? msg.content : msg.parts;
    if (!parts && !msg.tool_calls?.length && !msg.reasoning_content) { add(kind, msg); continue; }
    if (msg.reasoning_content) add("reasoning", msg.reasoning_content);
    for (const call of msg.tool_calls || []) add("call", call);
    if (!parts && msg.content) add(kind, msg.content);
    for (const part of parts || []) {
      if (part.type === "tool_result" || part.functionResponse) add("result", part);
      else if (part.type === "tool_use" || part.functionCall) add("call", part);
      else if (part.type === "thinking" || part.thought) add("reasoning", part);
      else add(kind, part);
    }
  }
  return Object.keys(BLOCK_LABELS).filter(kind => groups.has(kind)).map(kind => groups.get(kind));
}

// An agent snapshot already includes our input. Never add visible characters
// to its token counts. Fall back to the application-side view when absent.
function externalBlocks(trace) {
  const parts = trace.external_usage?.parts;
  const stages = (trace.stages || []).filter(st => st.status === "injected" && st.chars > 0);
  const injectionContent = stages.some(st => typeof st.preview === "string")
    ? stages.map(st => "【" + st.component + "】\n" + (st.preview ?? "（原文未保留）")).join("\n\n")
    : "原文未保留";
  if (parts) {
    const injTokens = trace.injected_chars > 0 ? Math.min(parts.other || 0, Math.ceil(trace.injected_chars / 2)) : 0;
    const out = [{ kind: "system", label: "系统提示词", weight: Math.max(0, (parts.other || 0) - injTokens) }];
    if (injTokens > 0) out.push({ kind: "injection", label: "Astrism 注入", weight: injTokens, content: injectionContent });
    out.push({ kind: "tools", label: "工具", weight: parts.tools || 0 });
    out.push({ kind: "conversation", label: "会话内容", weight: parts.messages || 0 });
    return out;
  }
  const blocks = [];
  if (trace.injected_chars > 0) blocks.push({
    kind: "injection", label: "Astrism 注入", weight: trace.injected_chars,
    content: injectionContent,
  });
  if (trace.prompt_chars > 0 || typeof trace.prompt === "string") blocks.push({
    kind: "input", label: trace.caller === "chat" ? "用户输入" : "调用输入",
    weight: trace.prompt_chars ?? [...(trace.prompt || "")].length,
    content: trace.prompt ?? "原文未保留"
  });
  return blocks;
}

function isExternal(trace) {
  return !["native-agent", "aureole-worker"].includes(trace.transport)
    && !String(trace.transport).startsWith("stella-llm") && trace.caller !== "stella"
    && canonicalAgentKey(trace.canonical_agent || trace.agent) !== "native";
}

// Squarified treemap layout in normalized [0..100] coordinates.
function squarify(items, x, y, w, h) {
  const positive = items.filter(it => it.weight > 0);
  const total = positive.reduce((s, it) => s + it.weight, 0);
  if (!positive.length || total <= 0 || w <= 0 || h <= 0) return [];
  const area = w * h;
  const scaled = positive.map(it => ({ ...it, area: (it.weight / total) * area }));
  const rects = [];

  function worst(row, side) {
    if (!row.length || side <= 0) return Infinity;
    let sum = 0, max = 0, min = Infinity;
    for (const r of row) {
      sum += r.area;
      if (r.area > max) max = r.area;
      if (r.area < min) min = r.area;
    }
    if (min <= 0) return Infinity;
    const s2 = side * side, sum2 = sum * sum;
    return Math.max((s2 * max) / sum2, sum2 / (s2 * min));
  }

  let rx = x, ry = y, rw = w, rh = h;
  let i = 0;
  while (i < scaled.length) {
    const vertical = rw >= rh;
    const side = vertical ? rh : rw;
    const row = [scaled[i++]];
    while (i < scaled.length) {
      const next = scaled[i];
      if (worst([...row, next], side) <= worst(row, side)) {
        row.push(next);
        i++;
      } else break;
    }
    const rowArea = row.reduce((s, r) => s + r.area, 0);
    const thickness = side > 0 ? rowArea / side : 0;
    let offset = 0;
    for (const item of row) {
      const len = thickness > 0 ? item.area / thickness : 0;
      if (vertical) {
        rects.push({ ...item, x: rx, y: ry + offset, w: thickness, h: len });
      } else {
        rects.push({ ...item, x: rx + offset, y: ry, w: len, h: thickness });
      }
      offset += len;
    }
    if (vertical) { rx += thickness; rw = Math.max(0, rw - thickness); }
    else { ry += thickness; rh = Math.max(0, rh - thickness); }
  }
  return rects;
}

function collapseTreemapItems(items, maxVisible = 8) {
  if (!items || items.length <= 1) return items || [];
  const sorted = [...items].sort((a, b) => b.weight - a.weight);
  const total = sorted.reduce((s, it) => s + it.weight, 0);
  if (sorted.length <= maxVisible) return sorted;
  const kept = [];
  const rest = [];
  for (const it of sorted) {
    if (kept.length < maxVisible - 1 && it.weight / total >= 0.045) kept.push(it);
    else rest.push(it);
  }
  if (!rest.length) return kept;
  if (rest.length === 1) return [...kept, rest[0]];
  return [
    ...kept,
    {
      label: `另外 ${rest.length} 项`,
      weight: rest.reduce((s, it) => s + it.weight, 0),
      content: rest.map(it => it.content),
      grouped: true,
    },
  ];
}

function renderContextMap(blocks, unit = "bytes", meta = {}) {
  const positive = blocks.filter(b => b.weight > 0);
  const total = positive.reduce((sum, block) => sum + block.weight, 0);
  if (!total) return "";
  const interactive = positive.some(block => block.content != null && block.content !== "原文未保留");
  const { used, capacity, input, cached } = meta;
  const toTokens = w => unit === "tokens" ? w : unit === "chars" ? w : Math.ceil(w / 3);
  const tokenTotal = used != null && unit !== "chars" ? used : toTokens(total);
  const scale = unit === "chars" ? 1 : (tokenTotal / total);
  const amountOf = w => unit === "chars" ? compactToken(w) + " 字" : compactToken(Math.round(w * scale));

  const pct = used != null && capacity > 0 ? Math.min(100, used / capacity * 100) : null;
  const remaining = capacity > 0 && used != null ? Math.max(0, capacity - used) : null;
  const validCache = input != null && cached != null && input >= cached;
  const leftSummary = pct != null
    ? `已用 ${pct < 1 && pct > 0 ? "<1" : Math.round(pct)}% · 剩余 ${compactToken(remaining)}`
    : `${unit === "chars" ? "本轮可见内容" : "上下文组成"} · ${amountOf(total)}`;
  const rightSummary = validCache
    ? `${compactToken(cached)} 来自缓存 · ${compactToken(input - cached)} 新增`
    : (unit === "chars" ? "按记录字数占比" : unit === "tokens" ? "Agent 快照" : "按请求字节估算");

  // Consolidate conversation sub-kinds (input/conversation/call/result/reasoning)
  // into one visual "会话内容" group while preserving individual sub-items and click inspection.
  const CONV_KINDS = new Set(["conversation", "input", "call", "result", "reasoning"]);
  const groupOrder = ["system", "injection", "tools", "conversation"];
  const groupedMap = new Map();
  positive.forEach((block, blockIndex) => {
    const gKey = CONV_KINDS.has(block.kind) ? "conversation" : block.kind;
    if (!groupedMap.has(gKey)) {
      groupedMap.set(gKey, {
        kind: gKey,
        label: BLOCK_LABELS[gKey] || block.label,
        weight: 0,
        blockIndex,
        items: [],
      });
    }
    const g = groupedMap.get(gKey);
    g.weight += block.weight;
    const rawItems = Array.isArray(block.items) && block.items.length
      ? block.items
      : [{ label: block.label, weight: block.weight, content: block.content }];
    for (const it of rawItems) {
      g.items.push({ ...it, blockIndex, subLabel: block.label });
    }
  });
  const groups = groupOrder.filter(k => groupedMap.has(k)).map(k => groupedMap.get(k));

  // Layout in true pixel-like aspect space (960 x 228) so squarified cells
  // stay balanced rectangles instead of stretched vertical progress-bar slices.
  const CANVAS_W = 960;
  const CANVAS_H = 228;
  const hasRemaining = remaining != null && remaining > 0;
  const realPct = pct ?? (unit === "chars" ? Math.min(65, (total / 96000) * 100) : Math.min(65, (tokenTotal / 128000) * 100));
  const usedWidthPct = hasRemaining
    ? (pct >= 98 ? 100 : Math.max(Math.min(pct, 92), Math.min(42, 24 + pct * 2.2)))
    : (capacity > 0 ? 100 : Math.max(26, Math.min(68, realPct)));
  const showEmptySpace = usedWidthPct < 99.5;
  const usedW = (usedWidthPct / 100) * CANVAS_W;

  // Step 1: 2D squarified layout across top-level categories.
  const catRects = squarify(groups, 0, 0, usedW, CANVAS_H);
  const tiles = [];
  for (const cat of catRects) {
    const maxSub = cat.kind === "tools" ? 9 : cat.kind === "injection" ? 4 : 5;
    const collapsed = collapseTreemapItems(cat.items, maxSub);
    // Step 2: 2D squarified layout for items inside each category's rectangle.
    const subRects = squarify(collapsed, cat.x, cat.y, cat.w, cat.h);
    for (const r of subRects) {
      const amt = amountOf(r.weight);
      const sub = `${amt} · ${cat.label}`;
      const tooltip = `${r.label} · ${amt} (${cat.label})`;
      const showTitle = r.w >= 58 && r.h >= 30;
      const showSub = r.w >= 68 && r.h >= 48;
      tiles.push({
        blockIndex: r.blockIndex ?? cat.blockIndex,
        kind: cat.kind,
        label: r.label,
        sub,
        tooltip,
        xPct: (r.x / CANVAS_W) * 100,
        yPct: (r.y / CANVAS_H) * 100,
        wPct: (r.w / CANVAS_W) * 100,
        hPct: (r.h / CANVAS_H) * 100,
        showTitle,
        showSub,
        interactive: interactive && r.content != null && r.content !== "原文未保留",
      });
    }
  }

  const remPct = pct != null ? Math.max(0, 100 - Math.round(pct)) : null;
  const remTitle = hasRemaining ? "剩余空间" : "未占用空间";
  const remSub = hasRemaining ? `${compactToken(remaining)} · ${remPct}%` : "未上报窗口容量";
  const remTip = hasRemaining ? `剩余空间 · ${tokenFormat(remaining)} token (${remPct}%)` : "未上报模型窗口容量";
  const remTile = showEmptySpace ? `<div class="tr-tm-cell is-remaining" style="left:calc(${usedWidthPct.toFixed(3)}% + 3px);top:2px;width:calc(${(100 - usedWidthPct).toFixed(3)}% - 5px);height:calc(100% - 4px)" title="${esc(remTip)}">
    <span class="tr-tm-title">${remTitle}</span>
    <span class="tr-tm-sub">${esc(remSub)}</span>
  </div>` : "";

  const tileHtml = tiles.map((t, idx) => {
    const attrs = t.interactive
      ? `data-context-block="${t.blockIndex}" data-context-tile="${idx}"`
      : "disabled";
    return `<button type="button" class="tr-tm-cell kind-${t.kind}" ${attrs} title="${esc(t.tooltip)}" style="left:calc(${t.xPct.toFixed(3)}% + 2px);top:calc(${t.yPct.toFixed(3)}% + 2px);width:calc(${t.wPct.toFixed(3)}% - 4px);height:calc(${t.hPct.toFixed(3)}% - 4px)">
      ${t.showTitle ? `<span class="tr-tm-title">${esc(t.label)}</span>` : ""}
      ${t.showSub ? `<span class="tr-tm-sub">${esc(t.sub)}</span>` : ""}
    </button>`;
  }).join("") + remTile;

  const legendHtml = groups.map(g => {
    const sharePct = (g.weight / total) * 100;
    const amt = amountOf(g.weight);
    const title = `${g.label} · ${amt} · ${sharePct.toFixed(1)}%`;
    return `<button type="button" class="tr-tm-leg kind-${g.kind}" ${interactive ? `data-context-block="${g.blockIndex}"` : "disabled"} title="${esc(title)}">
      <i></i><span>${esc(g.label)}</span><b>${esc(amt)}</b>
    </button>`;
  }).join("") + (hasRemaining ? `<span class="tr-tm-leg is-remaining"><i></i><span>剩余空间</span><b>${compactToken(remaining)}</b></span>` : "");

  return `<div class="tr-context-map" data-treemap-tiles>
    <div class="tr-tm-bar"><span>${esc(leftSummary)}</span><span>${esc(rightSummary)}</span></div>
    <div class="tr-treemap" role="group" aria-label="上下文占用矩形树图">${tileHtml}</div>
    <div class="tr-tm-legend">${legendHtml}</div>
  </div>`;
}

function renderOverview({ used, capacity, source, input, cached, scope = "", fallback }) {
  const validCache = input != null && cached != null && input >= cached;
  const hit = validCache && input > 0 ? cached / input * 100 : null;
  const pct = used != null && capacity > 0 ? used / capacity * 100 : null;
  const remaining = pct == null ? "" : " · 剩余 " + tokenFormat(Math.max(0, capacity - used));
  const windowInfo = pct != null ? pct.toFixed(1) + "% 已使用" + remaining
    : used == null ? "未记录窗口占用" : "未上报窗口容量";
  const cacheInfo = validCache ? tokenFormat(cached) + " 命中 · " + tokenFormat(input - cached) + " 新输入"
    : cached == null ? "未记录缓存命中数" : tokenFormat(cached) + " 命中 · 缺少可比的输入总数";
  return `<div class="tr-context-overview">
    ${used == null && !capacity && fallback ? fallback : `<div class="tr-window"><span>上下文窗口${source ? " · " + source : ""}</span>
      <strong>${tokenFormat(used)} <small>${capacity ? "/ " + tokenFormat(capacity) + " " : ""}token</small></strong>
      <div class="tr-meter"><i style="width:${Math.min(100, pct ?? 0)}%"></i></div><small>${windowInfo}</small></div>`}
    <div class="tr-cache"><span>Prompt 缓存命中率${scope ? " · " + scope : ""}</span><strong>${hit == null ? "—" : hit.toFixed(2) + "%"}</strong>
      <div class="tr-meter"><i style="width:${hit ?? 0}%"></i></div><small>${cacheInfo}</small></div>
  </div>`;
}

function renderExternal(trace) {
  const blocks = externalBlocks(trace);
  const usage = trace.external_usage || {};
  const scope = ({ turn: trace.status === "ok" ? "本轮累计" : "本轮已记录", reported: "Agent 上报", last_request: "最近请求" })[usage.scope] || "";
  const counts = [["输入", usage.input_tokens], ["输出", usage.output_tokens], ["缓存读取", usage.cached_tokens]]
    .filter(([, value]) => value != null);
  const visible = (trace.prompt_chars || 0) + (trace.injected_chars || 0);
  const fallback = `<div class="tr-window"><span>本轮可见输入</span><strong>${tokenFormat(visible)} <small>字</small></strong>
    <small>${trace.archived ? "此历史摘要没有窗口数据" : trace.status === "running" ? "等待 Agent 上报窗口占用" : "本轮未记录窗口占用"}</small></div>`;
  const contextMapHtml = renderContextMap(blocks, usage.parts ? "tokens" : "chars", {
    used: usage.context_tokens, capacity: usage.context_window,
    input: usage.input_tokens, cached: usage.cached_tokens,
  });
  return `<section class="tr-request-card">
    <div class="tr-request-head"><h3>Agent 上下文</h3></div>
    <div class="tr-request-provider">${esc(traceAgentName(trace))}${trace.model ? " · " + esc(trace.model) : ""} · ${esc(statusLabel(trace.status))}${usage.recovered ? " · 取自本机用量记录" : ""}</div>
    ${counts.length ? `<div class="tr-summary-grid">${counts.map(([label, value]) => `<div class="tr-kv"><span>${scope} · ${label}</span><strong>${tokenFormat(value)} token</strong></div>`).join("")}</div>` : ""}
    ${contextMapHtml ? "" : renderOverview({
      used: usage.context_tokens, capacity: usage.context_window,
      source: usage.occupancy ? "当前占用" : "最近请求输入", input: usage.input_tokens,
      cached: usage.cached_tokens, scope: counts.length ? scope : "", fallback,
    })}
    ${contextMapHtml}
  </section>`;
}

function archivedRequestBlocks(trace, used) {
  const blocks = [];
  const SKIP_STAGES = new Set(["模型网关", "Aureole 进程", "Herdr + ACP", "Herdr"]);
  const stages = (trace.stages || []).filter(st =>
    (st.status === "injected" || st.status === "active") && st.chars > 0 && !SKIP_STAGES.has(st.component)
  );
  const sysItems = [];
  let sysChars = 0;
  let toolChars = 0;
  let convChars = 0;
  for (const st of stages) {
    const name = st.component || "系统段";
    if (/工具/.test(name)) toolChars += st.chars;
    else if (/会话历史|对话/.test(name)) convChars += st.chars;
    else {
      sysChars += st.chars;
      sysItems.push({ label: name, weight: Math.max(1, Math.ceil(st.chars / 3)), content: st.preview ?? "原文未保留" });
    }
  }
  if (trace.prompt_chars > 0) convChars += trace.prompt_chars;
  const sysTokens = Math.ceil(sysChars / 3);
  const convTokens = Math.ceil(convChars / 3);
  let toolTokens = Math.ceil(toolChars / 3);
  if (used > 0 && toolTokens === 0 && used > sysTokens + convTokens + 200) {
    toolTokens = used - sysTokens - convTokens;
  }
  if (sysTokens > 0) blocks.push({ kind: "system", label: "系统提示词", weight: sysTokens, items: sysItems, content: "原文未保留" });
  if (toolTokens > 0) blocks.push({ kind: "tools", label: "工具", weight: toolTokens, content: "原文未保留" });
  if (convTokens > 0) blocks.push({ kind: "conversation", label: "会话内容", weight: convTokens, content: "原文未保留" });
  if (!blocks.length && used > 0) {
    blocks.push({ kind: "conversation", label: "会话内容", weight: used, content: "原文未保留" });
  }
  return blocks;
}

function renderRequest(trace, requestIndex) {
  const requests = trace.requests || [];
  if (!requests.length) return isExternal(trace) ? renderExternal(trace) : '<div class="tr-request-note">此通道未公开模型请求及 Token 遥测。</div>';
  const req = requests[requestIndex] || requests[requests.length - 1];
  const reported = req.input_tokens != null;
  const used = req.input_tokens ?? (req.request ? Math.ceil(bytes(req.request) / 3) : null);
  const blocks = req.request ? contextBlocks(req.request) : archivedRequestBlocks(trace, used);
  const mapUnit = req.request ? "bytes" : "tokens";
  const elapsed = req.duration_ms;
  const ttft = req.ttft_ms;
  const stream = elapsed != null && ttft != null && elapsed >= ttft ? elapsed - ttft : null;
  const timeline = elapsed > 0 && stream != null ? `<div class="tr-timing-bar"><i style="width:${Math.max(0,ttft/elapsed*100)}%"></i><i class="tr-stream-bar" style="width:${stream/elapsed*100}%"></i></div>` : "";
  const stat = (title, value) => `<div class="tr-kv"><span>${title}</span><strong>${esc(value)}</strong></div>`;
  const contextMapHtml = renderContextMap(blocks, mapUnit, {
    used, capacity: req.context_window,
    input: req.input_tokens, cached: req.cached_tokens,
  });
  const overview = contextMapHtml ? "" : renderOverview({
    used, capacity: req.context_window, input: req.input_tokens, cached: req.cached_tokens,
    source: reported ? "服务端输入" : used != null ? "估算" : "",
  });

  return `<section class="tr-request-card">
    <div class="tr-request-head"><h3>模型请求 <small>${requests.length} 次</small></h3><div class="tr-request-tabs">${requests.map((row,i)=>`<button type="button" class="btn btn-sm ${i === requestIndex ? "is-active":""}" data-request-index="${i}">${i+1} · ${esc(fmtDur(row.duration_ms))}</button>`).join("")}</div></div>
    <div class="tr-request-provider">${esc(req.provider)} · <b>${esc(req.model)}</b> · ${esc(statusLabel(req.status))}</div>
    <div class="tr-summary-grid">
      ${stat("请求耗时",fmtDur(elapsed))}${stat("首 token",ttft==null?"—":fmtDur(ttft))}${stat("首 token 后",stream==null?"—":fmtDur(stream))}
      ${stat("重试",tokenFormat(req.retried))}${stat("输出 token",tokenFormat(req.output_tokens))}${stat("输出速率（约）",stream>0&&req.output_tokens!=null?(req.output_tokens/stream*1000).toFixed(1)+" t/s":"—")}
      ${req.masking_ms==null?"":stat("脱敏",(req.masking_ms===0?"<1 ms":fmtDur(req.masking_ms))+" · "+tokenFormat(req.masked_values)+" 处")}
    </div>${timeline}
    ${overview}
    ${contextMapHtml}
    ${req.request?`<details class="tr-preview"><summary>完整请求 JSON（不含认证头）</summary><pre>${esc(jsonText(req.request))}</pre></details>`:""}
    ${req.response?`<details class="tr-preview"><summary>模型回复与工具调用</summary><pre>${esc(jsonText(req.response))}</pre></details>`:""}
  </section>`;
}

function stageDisplay(stage) {
  let { component, action, detail, preview } = stage;
  const stellaTool = component?.startsWith("Stella Tool · ");
  if (stellaTool || component === "Aureole 工具") {
    const name = stellaTool ? component.slice("Stella Tool · ".length) : action;
    component = stellaTool ? "Stella 工具" : component;
    action = toolLabelByName(name, "调用工具");
    preview = [name, stellaTool ? detail : "", preview].filter(Boolean).join("\n\n");
    if (stellaTool) detail = "";
  } else if (component === "模型网关") {
    const match = detail?.match(/^(.*?\d+ 个工具 \d+ 字) · (.+)$/);
    if (match) {
      detail = match[1];
      preview = [match[2], preview].filter(Boolean).join("\n\n");
    }
  }
  return { component, action, detail, preview };
}

export function initTrace(root) {
  let visible = false;
  let traces = [];
  let selectedId = null;
  let requestIndex = null;
  let blockDialog = null;
  let filterCaller = "all";
  let listener = null;
  let epoch = 0;
  let refreshTimer = null;

  function openBlockDialog(block) {
    if (blockDialog?.open) blockDialog.close();
    const dialog = document.createElement("dialog");
    blockDialog = dialog;
    dialog.className = "panel-file-view tr-context-dialog";
    dialog.setAttribute("aria-labelledby", "tr-context-title");
    dialog.innerHTML = `<header><strong id="tr-context-title">${esc(BLOCK_LABELS[block.kind] === block.label ? block.label : BLOCK_LABELS[block.kind] + " · " + block.label)}</strong><button type="button" class="btn btn-sm" data-copy-block>复制内容</button><button type="button" class="btn btn-sm" data-close-block autofocus>关闭</button></header><div class="panel-file-body"><pre></pre></div><footer><span role="status"></span></footer>`;
    const content = typeof block.content === "string" ? block.content : jsonText(block.content);
    dialog.querySelector("pre").textContent = content;
    dialog.querySelector("[data-close-block]").onclick = () => dialog.close();
    dialog.querySelector("[data-copy-block]").onclick = async () => {
      const status = dialog.querySelector("[role=status]");
      try { await api.copyText(content); status.textContent = "已复制"; }
      catch (err) { status.textContent = String(err?.message || err); }
    };
    dialog.addEventListener("click", event => {
      if (event.target !== dialog) return;
      const rect = dialog.getBoundingClientRect();
      if (event.clientX < rect.left || event.clientX > rect.right ||
          event.clientY < rect.top || event.clientY > rect.bottom) dialog.close();
    });
    dialog.addEventListener("close", () => {
      if (blockDialog === dialog) blockDialog = null;
      dialog.remove();
    }, { once: true });
    document.body.append(dialog);
    dialog.showModal();
  }

  async function load() {
    const id = ++epoch;
    try {
      const data = await api.agentEngineListTraces();
      if (id !== epoch || !visible) return;
      if (!Array.isArray(data)) throw Error("链路接口返回格式异常");
      traces = data;
      if (!selectedId || !traces.some((t) => t.id === selectedId)) {
        const filtered = filteredTraces();
        selectedId = filtered[0]?.id || null;
        requestIndex = null;
      }
      render();
    } catch (err) {
      if (id !== epoch || !visible) return;
      root.innerHTML = `<div class="tr-empty"><button class="btn btn-sm" data-action="refresh">重试</button> 加载调用链路失败：${esc(String(err?.message || err))}</div>`;
    }
  }

  function filteredTraces() {
    if (filterCaller === "all") return traces;
    return traces.filter((t) => t.caller === filterCaller);
  }

  function renderFlow(trace) {
    const stages = Array.isArray(trace.stages) ? trace.stages : [];
    const entryNode = `
      <div class="tr-node-wrap">
        <div class="tr-node st-active">
          <div class="tr-node-head">
            <div class="tr-node-name">
              <span>1. 调用入口 · ${esc(callerLabel(trace.caller))}</span>
              <span class="tr-badge st-active">${esc(traceAgentName(trace))}</span>
            </div>
            <span class="tr-item-meta">${esc(fmtTime(trace.started_at_ms))} · Prompt ${trace.prompt_chars} 字</span>
          </div>
          <div class="tr-node-detail">
            工作目录：<code>${esc(trace.cwd || "未绑定")}</code> · 权限模式：<code>${esc(trace.permission_mode || "inherit")}</code>
            ${trace.model ? ` · 模型：<code>${esc(trace.model)}</code>` : ""}
            ${trace.thinking ? ` · 思考：<code>${esc(trace.thinking)}</code>` : ""}
          </div>
        </div>
      </div>
    `;

    const stageNodes = stages
      .map((st, idx) => {
        const cls = `st-${esc(st.status || "active")}`;
        const charsTag = st.chars > 0 ? `<span class="tr-item-meta">${st.chars} 字</span>` : "";
        const { component, action, detail, preview } = stageDisplay(st);
        const previewHtml = preview
          ? `<details class="tr-preview"><summary>展开记录内容</summary><pre>${esc(preview)}</pre></details>`
          : "";
        return `
          <div class="tr-node-wrap">
            <div class="tr-arrow" aria-hidden="true"></div>
            <div class="tr-node ${cls}">
              <div class="tr-node-head">
                <div class="tr-node-name">
                  <span>${idx + 2}. ${esc(component)}</span>
                  <span class="tr-badge ${cls}">${esc(statusLabel(st.status))}</span>
                  <span style="font-weight:400;font-size:12px;color:var(--ink-muted)">${esc(action)}</span>
                </div>
                ${charsTag}
              </div>
              ${detail ? `<div class="tr-node-detail">${esc(detail)}</div>` : ""}
              ${previewHtml}
            </div>
          </div>
        `;
      })
      .join("");

    const finalCls = `st-${esc(trace.status || "ok")}`;
    const exitNode = `
      <div class="tr-node-wrap">
        <div class="tr-arrow" aria-hidden="true"></div>
        <div class="tr-node ${finalCls}">
          <div class="tr-node-head">
            <div class="tr-node-name">
              <span>${stages.length + 2}. 执行通道与结果 · ${esc(transportLabel(trace.transport))}</span>
              <span class="tr-badge ${finalCls}">${esc(statusLabel(trace.status))}</span>
            </div>
            <span class="tr-item-meta">耗时 ${esc(fmtDur(trace.duration_ms))} · 回复 ${trace.reply_chars} 字</span>
          </div>
          <div class="tr-node-detail">
            ${trace.fallback_reason ? `降级原因：${esc(trace.fallback_reason)}<br/>` : ""}
            ${trace.error ? `错误：<code>${esc(trace.error)}</code>` : `已记录上下文 <b>${trace.injected_chars}</b> 字，用户输入 <b>${trace.prompt_chars}</b> 字。`}
          </div>
        </div>
      </div>
    `;

    return `
      ${renderMail(trace, isExternal(trace))}
      <div class="tr-summary-card">
        <div class="tr-summary-grid">
          <div class="tr-kv"><span>来源 / Agent</span><strong>${esc(callerLabel(trace.caller))} · ${esc(traceAgentName(trace))}</strong></div>
          <div class="tr-kv"><span>实际传输通道</span><strong>${esc(transportLabel(trace.transport))}</strong></div>
          <div class="tr-kv"><span>权限模式</span><strong>${esc(trace.permission_mode || "inherit")}</strong></div>
          <div class="tr-kv"><span>${["native-agent", "aureole-worker"].includes(trace.transport) ? "系统与历史（工具另计）" : "Astrism 注入"}</span><strong>${trace.injected_chars} 字</strong></div>
          <div class="tr-kv"><span>耗时 / 状态</span><strong>${esc(fmtDur(trace.duration_ms))} · ${esc(statusLabel(trace.status))}</strong></div>
        </div>
        <div class="tr-prompt-box">${esc(trace.prompt_preview || "（空输入）")}</div>
      </div>
      ${trace.prompt ? `<details class="tr-preview"><summary>完整用户输入</summary><pre>${esc(trace.prompt)}</pre></details>` : ""}
      ${renderRequest(trace, Math.min(requestIndex ?? (trace.requests?.length || 1)-1, Math.max(0,(trace.requests?.length||1)-1)))}
      <div class="tr-flow">
        <h3 class="tr-flow-title">调用组件与上下文流转链路</h3>
        ${entryNode}
        ${stageNodes}
        ${exitNode}
      </div>
    `;
  }

  function render() {
    const items = filteredTraces();
    const active = items.find((t) => t.id === selectedId) || items[0] || null;
    if (active && active.id !== selectedId) { selectedId = active.id; requestIndex = null; }

    const filterHtml = Object.entries(CALLER_LABELS)
      .map(
        ([key, label]) =>
          `<button type="button" class="tr-filter-btn ${filterCaller === key ? "is-active" : ""}" data-filter="${key}">${label} ${key === "all" ? traces.length : traces.filter(t => t.caller === key).length}</button>`
      )
      .join("");

    const listHtml = items.length
      ? items
          .map((t) => {
            const selected = active && t.id === active.id;
            const used = t.requests?.at(-1)?.input_tokens ?? t.external_usage?.context_tokens;
            const stCls = `st-${esc(t.status || "ok")}`;
            return `
              <button type="button" class="tr-item ${selected ? "is-selected" : ""}" data-trace-id="${esc(t.id)}">
                <div class="tr-item-top">
                  <div class="tr-item-title">
                    <span class="tr-caller-tag">${esc(callerLabel(t.caller))}</span>
                    <span>${esc(traceAgentName(t))}</span>
                  </div>
                  <span class="tr-badge ${stCls}">${esc(statusLabel(t.status))}</span>
                </div>
                <div class="tr-item-prompt">${esc(t.prompt_preview || "（无预览）")}</div>
                <div class="tr-item-meta">
                  <span>${esc(transportLabel(t.transport))}</span>
                  <span>·</span>
                  <span>${used == null ? "注入 " + t.injected_chars + " 字" : "上下文 " + tokenFormat(used) + " token"}</span>
                  <span>·</span>
                  <span>${esc(fmtDur(t.duration_ms))}</span>
                  <span>·</span>
                  <span>${esc(fmtTime(t.started_at_ms))}</span>
                </div>
              </button>
            `;
          })
          .join("")
      : `<div class="tr-empty">${traces.length ? '当前分类没有记录。<button class="btn btn-sm" data-filter="all">显示全部</button>' : "暂无调用记录。"}<br/>发起一次主聊天、Stella、群聊或分光调用后，这里会实时展示每个参与组件和注入的上下文。</div>`;

    const previous = root.querySelector(".tr-item.is-selected")?.dataset.traceId;
    const previousMail = root.querySelector(".tr-mail");
    const scroll = previous === active?.id ? root.querySelector(".tr-detail")?.scrollTop || 0 : 0;
    root.innerHTML = `
      <div class="tr-shell">
        <div class="tr-head">
          <h2>调用链路透视 <small>最近 ${traces.length} / 80 条 · 重启后保留摘要</small></h2>
          <div class="tr-head-actions">
            <div class="tr-filters">${filterHtml}</div>
            <button type="button" class="btn btn-sm" data-action="refresh">刷新</button>
            <button type="button" class="btn btn-sm" data-action="clear">清空</button>
          </div>
        </div>
        <div class="tr-body">
          <div class="tr-list">${listHtml}</div>
          <div class="tr-detail">
            ${active ? renderFlow(active) : `<div class="tr-empty">选择调用记录</div>`}
          </div>
        </div>
      </div>
    `;
    if (root.querySelector(".tr-detail")) root.querySelector(".tr-detail").scrollTop = scroll;
    // A second load follows event subscription. Keep the in-flight animation on refresh.
    const mail = root.querySelector(".tr-mail");
    if (mail && previous === active.id && previousMail?.dataset.mailVariant === mail.dataset.mailVariant && previousMail?.getAttribute("aria-label") === mail.getAttribute("aria-label")
        && previousMail.querySelector(".tr-sky").isEqualNode(mail.querySelector(".tr-sky"))) {
      mail.replaceWith(previousMail);
      if (!previousMail.querySelector(".tr-sky").getAnimations({ subtree: true }).length) playMail(previousMail);
    } else playMail(mail);
  }

  subscribeStore(topic => {
    if (visible && topic === "plugins") render();
  });

  matchMedia("(prefers-reduced-motion: reduce)").addEventListener("change", () => {
    if (visible) playMail(root.querySelector(".tr-mail"));
  });

  root.addEventListener("click", async (ev) => {
    const filterBtn = ev.target.closest("[data-filter]");
    if (filterBtn) {
      filterCaller = filterBtn.getAttribute("data-filter") || "all";
      render();
      return;
    }
    const itemBtn = ev.target.closest("[data-trace-id]");
    if (itemBtn) {
      selectedId = itemBtn.getAttribute("data-trace-id");
      requestIndex = null;
      render();
      return;
    }
    const reqBtn = ev.target.closest("[data-request-index]");
    if (reqBtn) { requestIndex = Number(reqBtn.dataset.requestIndex); render(); return; }
    const blockBtn = ev.target.closest("[data-context-block]");
    if (blockBtn) {
      const trace = traces.find(t => t.id === selectedId);
      const requests = trace?.requests || [];
      const request = requests[Math.min(requestIndex ?? requests.length - 1, requests.length - 1)];
      const blocks = !requests.length && trace && isExternal(trace) ? externalBlocks(trace) : contextBlocks(request?.request);
      const positive = blocks.filter(b => b.weight > 0);
      const block = positive[Number(blockBtn.dataset.contextBlock)];
      if (block) openBlockDialog(block);
      return;
    }
    const actionBtn = ev.target.closest("[data-action]");
    if (actionBtn) {
      const act = actionBtn.getAttribute("data-action");
      if (act === "refresh") {
        await load();
      } else if (act === "clear") {
        if (!window.confirm("清空所有调用记录及本地历史摘要？")) return;
        try {
          await api.agentEngineClearTraces();
          selectedId = null;
          await load();
        } catch (err) {
          window.alert(String(err?.message || err));
        }
      }
    }
  });

  function scheduleReload() {
    if (!visible) return;
    if (refreshTimer) return;
    refreshTimer = setTimeout(() => {
      refreshTimer = null;
      load();
    }, 120);
  }

  return {
    show() {
      visible = true;
      if (!listener) {
        listener = api.listen("hub-agent-trace-updated", scheduleReload)
          .then(() => scheduleReload())
          .catch(() => { listener = null; });
      }
      load();
    },
    hide() {
      if (blockDialog?.open) blockDialog.close();
      visible = false;
      // Continuous mail animation should not run in a hidden panel.
      for (const animation of root.querySelector(".tr-sky")?.getAnimations({ subtree: true }) || []) animation.cancel();
      ++epoch;
      clearTimeout(refreshTimer);
      refreshTimer = null;
    },
  };
}
