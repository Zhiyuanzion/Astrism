import { api } from "../api.js";
import { escapeHtml as esc } from "../store.js";
import { glyph } from "../plugins/packages.js";
import { spectrum } from "./galaxia-prism.js";
import { agentSvg } from "./herdr-agents.js";
import { agentShortName } from "../../plugins/agents/shared.js";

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

const tokenFormat = n => n == null ? "—" : Number(n).toLocaleString("zh-CN");
const jsonText = value => JSON.stringify(value, null, 2);
const bytes = value => new TextEncoder().encode(JSON.stringify(value)).length;
const BLOCK_LABELS = { system: "系统提示词", tools: "工具定义", result: "工具结果", conversation: "会话内容", injection: "Astrism 注入", input: "用户输入" };

function contextBlocks(payload) {
  if (!payload) return [];
  const blocks = [];
  const add = (kind, label, content) => blocks.push({ kind, label, content, bytes: bytes(content) });
  for (const key of ["system", "systemInstruction"]) if (payload[key] != null) add("system", key, payload[key]);
  for (const def of payload.tools || []) {
    if (Array.isArray(def.functionDeclarations)) {
      for (const tool of def.functionDeclarations) add("tools", tool.name || "工具", tool);
    } else add("tools", def.function?.name || def.name || "工具", def);
  }
  for (const [i, msg] of (payload.messages || payload.contents || []).entries()) {
    const parts = Array.isArray(msg.content) ? msg.content : msg.parts || [];
    const result = msg.role === "tool" || parts.some(p => p.type === "tool_result" || p.functionResponse);
    const kind = ["developer", "system"].includes(msg.role) ? "system" : result ? "result" : "conversation";
    const label = msg.name || msg.tool_call_id || parts.find(p => p.functionResponse)?.functionResponse?.name
      || (msg.role || "内容") + " · " + (i + 1);
    add(kind, label, msg);
  }
  return blocks;
}

// External clients do not expose their complete model request. Only the
// observed input and application injection have a measurable composition.
function externalBlocks(trace) {
  const stages = (trace.stages || []).filter(st => st.status === "injected" && st.chars > 0);
  const blocks = [];
  if (trace.injected_chars > 0) blocks.push({
    kind: "injection", label: "Astrism 注入", weight: trace.injected_chars,
    content: stages.some(st => typeof st.preview === "string")
      ? stages.map(st => "【" + st.component + "】\n" + (st.preview ?? "（原文未保留）")).join("\n\n")
      : "原文未保留"
  });
  if (trace.prompt_chars > 0 || typeof trace.prompt === "string") blocks.push({
    kind: "input", label: trace.caller === "chat" ? "用户输入" : "调用输入",
    weight: trace.prompt_chars ?? [...(trace.prompt || "")].length,
    content: trace.prompt ?? "原文未保留"
  });
  return blocks;
}

function isExternal(trace) {
  return !["native-agent", "aureole-worker", "stella-llm"].includes(trace.transport)
    && trace.canonical_agent !== "native" && trace.agent !== "native" && trace.caller !== "stella";
}

function renderContextMap(blocks, { external = false, pct = null, remain = null } = {}) {
  if (!blocks.length) return "";
  const weight = block => external ? block.weight : block.bytes;
  const total = blocks.reduce((sum, block) => sum + weight(block), 0);
  const amount = block => external
    ? tokenFormat(weight(block)) + " 字" : "~" + tokenFormat(Math.ceil(weight(block) / 3));
  return `<div class="tr-context-map"><header>上下文组成 <small>${external ? "仅已记录内容 · 按字数" : "色块按 JSON 字节比例（为可读性放大） · 分项 token 估算"}</small></header>
    <div class="tr-window-map"><div class="tr-context-tiles" style="flex:${pct==null?1:Math.max(.001,pct)}">${blocks.map((block,i)=>`<button type="button" class="tr-context-tile kind-${block.kind}" data-context-block="${i}" title="${esc(block.label)} · ${esc(amount(block))}${external?"":" token"}" style="flex-grow:${Math.max(1,weight(block))}"><b>${esc(block.label)}</b><small>${esc(amount(block))}</small></button>`).join("")}</div>${remain>0&&pct!=null?`<div class="tr-window-remain" style="flex:${100-pct}">剩余空间<br/>${tokenFormat(remain)}</div>`:""}</div>
    <div class="tr-legend">${Object.entries(BLOCK_LABELS).filter(([kind])=>blocks.some(b=>b.kind===kind)).map(([kind,label])=>{const count=blocks.filter(b=>b.kind===kind).reduce((a,b)=>a+weight(b),0);return `<span class="kind-${kind}"><i></i>${label} · ${total?(count/total*100).toFixed(1):0}%</span>`;}).join("")}</div>
    <small>${external ? "Agent 自身上下文未公开，不计入比例。 · " : ""}点击色块查看具体内容</small></div>`;
}

function renderExternal(trace) {
  const blocks = externalBlocks(trace);
  return `<section class="tr-request-card">
    <div class="tr-request-head"><h3>模型请求</h3></div>
    <div class="tr-request-provider">${esc(trace.agent)}${trace.model?" · "+esc(trace.model):""} · ${esc(statusLabel(trace.status))}</div>
    <div class="tr-context-overview">
      <div class="tr-window"><span>上下文窗口</span><strong>—</strong><div class="tr-meter"></div><small>外部 Agent 未公开</small></div>
      <div class="tr-cache"><span>Prompt 缓存命中率</span><strong>—</strong><div class="tr-meter"></div><small>外部 Agent 未公开</small></div>
    </div>
    ${renderContextMap(blocks, { external: true })}
  </section>`;
}

function renderRequest(trace, requestIndex) {
  const requests = trace.requests || [];
  if (!requests.length) return isExternal(trace) ? renderExternal(trace) : '<div class="tr-request-note">此通道未公开模型请求及 Token 遥测。</div>';
  const req = requests[requestIndex] || requests[requests.length - 1];
  const blocks = contextBlocks(req.request);
  const reported = req.input_tokens != null;
  const used = req.input_tokens ?? (req.request ? Math.ceil(bytes(req.request) / 3) : null);
  const windowTokens = req.context_window || null;
  const cache = req.cached_tokens;
  const validCache = reported && cache != null && req.input_tokens >= cache;
  const hit = validCache && req.input_tokens > 0 ? (100 * cache / req.input_tokens) : null;
  const pct = used != null && windowTokens ? Math.min(100, used / windowTokens * 100) : null;
  const remain = used != null && windowTokens ? Math.max(0, windowTokens - used) : null;
  const elapsed = req.duration_ms;
  const ttft = req.ttft_ms;
  const stream = elapsed != null && ttft != null && elapsed >= ttft ? elapsed - ttft : null;
  const timeline = elapsed > 0 && stream != null ? `<div class="tr-timing-bar"><i style="width:${Math.max(0,ttft/elapsed*100)}%"></i><i class="tr-stream-bar" style="width:${stream/elapsed*100}%"></i></div>` : "";
  const stat = (title, value) => `<div class="tr-kv"><span>${title}</span><strong>${esc(value)}</strong></div>`;

  return `<section class="tr-request-card">
    <div class="tr-request-head"><h3>模型请求 <small>${requests.length} 次</small></h3><div class="tr-request-tabs">${requests.map((row,i)=>`<button type="button" class="btn btn-sm ${i === requestIndex ? "is-active":""}" data-request-index="${i}">${i+1} · ${esc(fmtDur(row.duration_ms))}</button>`).join("")}</div></div>
    <div class="tr-request-provider">${esc(req.provider)} · <b>${esc(req.model)}</b> · ${esc(statusLabel(req.status))}</div>
    <div class="tr-summary-grid">
      ${stat("请求耗时",fmtDur(elapsed))}${stat("首 token",ttft==null?"—":fmtDur(ttft))}${stat("首 token 后",stream==null?"—":fmtDur(stream))}
      ${stat("重试",tokenFormat(req.retried))}${stat("输出 token",tokenFormat(req.output_tokens))}${stat("输出速率（约）",stream>0&&req.output_tokens!=null?(req.output_tokens/stream*1000).toFixed(1)+" t/s":"—")}
    </div>${timeline}
    <div class="tr-context-overview">
      <div class="tr-window"><span>上下文窗口 ${reported ? "(服务端输入 token)" : used==null?"":"(估算)"}</span><strong>${tokenFormat(used)} <small>/ ${tokenFormat(windowTokens)} token</small></strong>
        <div class="tr-meter"><i style="width:${pct??0}%"></i></div><small>${pct==null?"容量未提供":pct.toFixed(1)+"% 已使用"} · 剩余 ${tokenFormat(remain)}</small></div>
      <div class="tr-cache"><span>Prompt 缓存命中率</span><strong>${hit==null?"—":hit.toFixed(2)+"%"}</strong>
        <div class="tr-meter"><i style="width:${hit==null?0:Math.min(100,hit)}%"></i></div><small>${validCache?tokenFormat(cache)+" 命中 · "+tokenFormat(req.input_tokens-cache)+" 新输入":"服务端未提供完整缓存统计"}</small></div>
    </div>
    ${renderContextMap(blocks, { pct, remain })}
    ${req.request?`<details class="tr-preview"><summary>完整请求 JSON（不含认证头）</summary><pre>${esc(jsonText(req.request))}</pre></details>`:""}
    ${req.response?`<details class="tr-preview"><summary>模型回复与工具调用</summary><pre>${esc(jsonText(req.response))}</pre></details>`:""}
    ${trace.archived?'<div class="tr-request-note">历史摘要 · 原始请求与回复仅保留在当前应用运行期间</div>':""}
  </section>`;
}

// Like the Mirage and Galaxia scenes, the optical paths describe recorded
// sources, not a simulation of additional work performed by the agent.
function injectionSources(trace) {
  const groups = new Map();
  for (const stage of trace.stages || []) {
    if (!["injected", "skipped", "dedup"].includes(stage.status)) continue;
    const name = stage.component.split(" · ")[0];
    if (!groups.has(name)) groups.set(name, { name, stages: [] });
    groups.get(name).stages.push(stage);
  }
  return [...groups.values()].map(group => ({
    ...group, injected: group.stages.some(st => st.status === "injected")
  }));
}

function injectionGlyph(name, index) {
  if (/^Mirage/i.test(name)) return ["mirage", "var(--spectrum-violet)"];
  if (/^Lumen/i.test(name)) return ["lumen", "var(--spectrum-amber)"];
  if (/^Iris/i.test(name)) return ["iris", "var(--spectrum-cyan)"];
  if (/^Aureole/i.test(name)) return ["aster", "var(--spectrum-blue)"];
  if (/^Stella/i.test(name)) return ["stella", "var(--spectrum-rose)"];
  return ["note", spectrum(index)];
}

function flowRay(d, color, delay, active, main = false) {
  return `<g class="tr-optic-ray ${active?"":"is-quiet"} ${main?"is-main":""}" style="--ray:${color};--delay:${delay}s">
    <path d="${d}" class="tr-optic-bloom"/><path d="${d}" class="tr-optic-line"/>
    ${active?`<path d="${d}" pathLength="100" class="tr-optic-packet"/>`:""}</g>`;
}

function renderInjectionFlow(trace, sources, animate) {
  const injected = sources.some(source => source.injected);
  const routed = trace.transport !== "resolving" && !["error", "cancelled"].includes(trace.status);
  const isStella = trace.caller === "stella";
  const agent = isStella ? "Stella" : agentShortName(trace.agent);
  const topCount = Math.ceil(sources.length / 2);
  const bands = Math.max(0, Math.ceil(topCount / 4)-1);
  const height = 280 + bands*130, cy = height/2;
  const yPct = y => (100*y/height).toFixed(3)+"%";
  const at = (x,y) => `left:${x/10}%;top:${yPct(y)}`;
  let rays = "", nodes = "";
  sources.forEach((source,index) => {
    const top = index < topCount, sideIndex = top ? index : index-topCount;
    const level = Math.floor(sideIndex/4), col = sideIndex%4;
    const count = Math.min(4,(top?topCount:sources.length-topCount)-level*4);
    const centered = 500 + (col-(count-1)/2)*164;
    const x = !top && centered === 500 ? 603 : centered;
    const y = cy + (top?-70:78) + (top?-1:1)*level*65;
    const endX = 500+(x-500)*.085;
    const endY = cy + (top?-20:20);
    const [icon,color] = injectionGlyph(source.name,index);
    const status = source.injected ? "已注入" : source.stages.some(st=>st.status==="dedup")?"去重":"跳过";
    rays += flowRay(`M${x} ${y} C${x} ${cy+(top?-29:29)} ${endX} ${y} ${endX} ${endY}`,color,.32+Math.min(index,7)*.075,source.injected);
    nodes += `<button type="button" data-flow-source="${index}" class="tr-optic-source ${top?"is-top":"is-bottom"} ${source.injected?"is-injected":"is-quiet"}" style="${at(x,y)};--signal:${color}" title="${esc(source.name)} · ${status}"><span class="tr-optic-disc">${glyph(icon,24)}</span><span class="tr-optic-label"><b>${esc(source.name)}</b>${!source.injected?`<small>${status}</small>`:""}</span></button>`;
  });
  const stars = Array.from({length:64},(_,i)=>{
    const x=(i*157.31+31)%1000, y=(i*i*11.43+19)%height;
    return i%11?`<circle cx="${x}" cy="${y}" r="${i%3*.25+.5}" opacity="${.13+i%4*.10}"/>`:`<path transform="translate(${x} ${y})" opacity=".32" d="M0 -3L.8 -.8 3 0 .8 .8 0 3 -.8 .8 -3 0 -.8 -.8Z"/>`;
  }).join("");
  return `<section class="tr-injection-strip ${animate?"is-replaying":""}" style="--flow-height:${height}px">
    <header class="tr-injection-head"><h3>上下文流转</h3><button type="button" class="btn btn-sm tr-flow-replay" data-flow-replay title="重播" aria-label="重播注入动画"><svg viewBox="0 0 16 16" width="15" height="15" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 6a5.3 5.3 0 1 1 .5 5.2M3 2v4h4"/></svg></button></header>
    <div class="tr-optic-scene">
      <svg class="tr-optic-sky" viewBox="0 0 1000 ${height}" preserveAspectRatio="none" aria-hidden="true">
        <g fill="var(--flow-stars)">${stars}</g>
        <g fill="none" stroke="var(--flow-stars)" opacity=".12" stroke-width=".7"><ellipse cx="500" cy="${cy}" rx="362" ry="${cy*.73}"/><ellipse cx="500" cy="${cy}" rx="290" ry="${cy*.49}" stroke-dasharray="3 7"/></g>
        ${flowRay(`M120 ${cy} H480`,"var(--flow-beam)",0,true,true)}
        ${rays}
        ${flowRay(`M520 ${cy} H880`,"var(--flow-beam)",1.2,routed,true)}
      </svg>
      <div class="tr-optic-endpoint tr-optic-input" style="${at(90,cy)}"><span class="tr-optic-disc">${glyph("note",28)}</span><span class="tr-optic-label"><b>${trace.caller === "chat" || isStella?"用户输入":"调用输入"}</b><small>${tokenFormat(trace.prompt_chars)} 字</small></span></div>
      ${nodes}
      <div class="tr-optic-focus ${injected?"has-sources":""}" style="${at(500,cy)}">
        <svg class="tr-optic-crystal" viewBox="0 0 116 116" fill="none" aria-hidden="true">
          <defs><radialGradient id="tr-focus-glow"><stop stop-color="var(--flow-beam)" stop-opacity=".65"/><stop offset=".42" stop-color="var(--spectrum-cyan)" stop-opacity=".16"/><stop offset="1" stop-color="var(--spectrum-violet)" stop-opacity="0"/></radialGradient><linearGradient id="tr-focus-glass" x1="0" y1="0" x2="1" y2="1"><stop stop-color="var(--dream-light)" stop-opacity=".78"/><stop offset=".42" stop-color="var(--spectrum-cyan)" stop-opacity=".26"/><stop offset="1" stop-color="var(--spectrum-violet)" stop-opacity=".78"/></linearGradient></defs>
          <circle cx="58" cy="58" r="56" fill="url(#tr-focus-glow)"/>
          <g class="tr-focus-orbit" stroke="var(--flow-beam)"><ellipse cx="58" cy="58" rx="46" ry="23" transform="rotate(-26 58 58)" stroke-opacity=".56"/><ellipse cx="58" cy="58" rx="46" ry="23" transform="rotate(26 58 58)" stroke-opacity=".36"/><ellipse cx="58" cy="58" rx="37" ry="37" stroke-dasharray="2 5" stroke-opacity=".45"/></g>
          <path d="M58 22 88 58 58 94 28 58Z" fill="url(#tr-focus-glass)" stroke="var(--flow-beam)" stroke-width="1.4"/>
          <path d="M58 22 69 57 58 94 48 58Z" fill="var(--dream-light)" fill-opacity=".20" stroke="var(--flow-beam)" stroke-opacity=".42"/>
          <path d="M28 58 58 49 88 58 58 68Z" fill="var(--spectrum-blue)" opacity=".40"/>
          <path d="M58 42 61 54 74 58 61 62 58 74 55 62 42 58 55 54Z" fill="var(--dream-light)" class="tr-focus-heart"/>
          <circle cx="58" cy="58" r="3" fill="white"/>
        </svg><span class="tr-optic-label"><b>注入提示词</b><small>${injected?"已汇聚":trace.status==="running"?"准备中":"无新增注入"}</small></span>
      </div>
      <div class="tr-optic-endpoint tr-optic-agent ${routed?"has-route":""}" style="${at(910,cy)}"><span class="tr-optic-disc">${isStella?glyph("stella",31):agentSvg(trace.agent)}</span><span class="tr-optic-label"><b>${esc(agent)}</b><small>${esc(trace.transport==="resolving" && trace.status==="running"?"准备中":statusLabel(trace.status))}</small></span></div>
    </div>
  </section>`;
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
  let flowKey = null;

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
    const injection = injectionSources(trace);
    const nextFlowKey = JSON.stringify([trace.id, trace.transport, trace.status, injection.map(source=>[source.name,source.stages.map(st=>[st.status,st.chars])])]);
    const animate = flowKey !== nextFlowKey;
    flowKey = nextFlowKey;
    const entryNode = `
      <div class="tr-node-wrap">
        <div class="tr-node st-active">
          <div class="tr-node-head">
            <div class="tr-node-name">
              <span>1. 调用入口 · ${esc(callerLabel(trace.caller))}</span>
              <span class="tr-badge st-active">${esc(trace.agent)}</span>
            </div>
            <span class="tr-item-meta">${esc(fmtTime(trace.started_at_ms))} · Prompt ${trace.prompt_chars} 字</span>
          </div>
          <div class="tr-node-detail">
            ${trace.archived ? "历史摘要" : "工作目录：<code>" + esc(trace.cwd || "未绑定") + "</code>"} · 权限模式：<code>${esc(trace.permission_mode || "inherit")}</code>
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
        const previewHtml = st.preview
          ? `<details class="tr-preview"><summary>展开记录内容</summary><pre>${esc(st.preview)}</pre></details>`
          : "";
        return `
          <div class="tr-node-wrap">
            <div class="tr-arrow" aria-hidden="true"></div>
            <div class="tr-node ${cls}">
              <div class="tr-node-head">
                <div class="tr-node-name">
                  <span>${idx + 2}. ${esc(st.component)}</span>
                  <span class="tr-badge ${cls}">${esc(statusLabel(st.status))}</span>
                  <span style="font-weight:400;font-size:12px;color:var(--ink-muted)">${esc(st.action)}</span>
                </div>
                ${charsTag}
              </div>
              <div class="tr-node-detail">${esc(st.detail || "")}</div>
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
              <span>${stages.length + 2}. 执行通道与结果 · ${esc(trace.transport)}</span>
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
      <div class="tr-summary-card">
        <div class="tr-summary-grid">
          <div class="tr-kv"><span>来源 / Agent</span><strong>${esc(callerLabel(trace.caller))} · ${esc(trace.agent)}</strong></div>
          <div class="tr-kv"><span>实际传输通道</span><strong>${esc(trace.transport)}</strong></div>
          <div class="tr-kv"><span>权限模式</span><strong>${esc(trace.permission_mode || "inherit")}</strong></div>
          <div class="tr-kv"><span>${["native-agent", "aureole-worker"].includes(trace.transport) ? "系统与历史（工具另计）" : "已记录上下文"}</span><strong>${trace.injected_chars} 字</strong></div>
          <div class="tr-kv"><span>耗时 / 状态</span><strong>${esc(fmtDur(trace.duration_ms))} · ${esc(statusLabel(trace.status))}</strong></div>
        </div>
        <div class="tr-prompt-box">${esc(trace.archived ? "历史摘要 · 重启后不保留原文和工作目录" : trace.prompt_preview || "（空输入）")}</div>
      </div>
      ${trace.prompt && !trace.archived ? `<details class="tr-preview"><summary>完整用户输入</summary><pre>${esc(trace.prompt)}</pre></details>` : ""}
      ${renderInjectionFlow(trace, injection, animate)}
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
            const stCls = `st-${esc(t.status || "ok")}`;
            return `
              <button type="button" class="tr-item ${selected ? "is-selected" : ""}" data-trace-id="${esc(t.id)}">
                <div class="tr-item-top">
                  <div class="tr-item-title">
                    <span class="tr-caller-tag">${esc(callerLabel(t.caller))}</span>
                    <span>${esc(t.agent)}</span>
                  </div>
                  <span class="tr-badge ${stCls}">${esc(statusLabel(t.status))}</span>
                </div>
                <div class="tr-item-prompt">${esc(t.archived ? "历史摘要 · " + new Date(t.started_at_ms).toLocaleDateString() : t.prompt_preview || "（无预览）")}</div>
                <div class="tr-item-meta">
                  <span>${esc(t.transport)}</span>
                  <span>·</span>
                  <span>注入 ${t.injected_chars} 字</span>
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

    const scroll = root.querySelector(".tr-detail")?.scrollTop || 0;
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
  }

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
    const replay = ev.target.closest("[data-flow-replay]");
    if (replay) {
      const strip = replay.closest(".tr-injection-strip");
      strip.classList.remove("is-replaying");
      void strip.offsetWidth;
      strip.classList.add("is-replaying");
      return;
    }
    const sourceBtn = ev.target.closest("[data-flow-source]");
    if (sourceBtn) {
      const trace = traces.find(t => t.id === selectedId);
      const source = trace && injectionSources(trace)[Number(sourceBtn.dataset.flowSource)];
      if (source) {
        const text = source.stages.length === 1 && source.stages[0].preview
          ? source.stages[0].preview
          : source.stages.map(st=>`【${st.component} · ${statusLabel(st.status)}】\n${st.preview ?? st.detail ?? "原文未保留"}`).join("\n\n");
        openBlockDialog({kind:"injection",label:source.name,content:text});
      }
      return;
    }
    const blockBtn = ev.target.closest("[data-context-block]");
    if (blockBtn) {
      const trace = traces.find(t => t.id === selectedId);
      const requests = trace?.requests || [];
      const request = requests[Math.min(requestIndex ?? requests.length - 1, requests.length - 1)];
      const blocks = !requests.length && trace && isExternal(trace) ? externalBlocks(trace) : contextBlocks(request?.request);
      const block = blocks[Number(blockBtn.dataset.contextBlock)];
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
      flowKey = null;
      ++epoch;
      clearTimeout(refreshTimer);
      refreshTimer = null;
    },
  };
}
