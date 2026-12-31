import { getService } from "../plugins/services.js";
import { chatDisplay } from "../chat-display.js";
import { extractDisplayMath, renderInlineMath } from "../latex-math.js";
import { parseUserAttachments } from "./attachments.js";
import { toolLabelByName } from "./tool-labels.js";
import { withTrailFiles, changeCards } from "./herdr-changes.js";
import { escapeHtml, formatTime } from "../store.js";

function normalizeLocalLinkPath(rawTarget) {
  const entities={"&amp;":"&","&lt;":"<","&gt;":">","&quot;":"\"","&#39;":"'"};
  let raw=String(rawTarget||"").trim().replace(/&(?:amp|lt|gt|quot);|&#39;/g,m=>entities[m]);
  if(raw.startsWith("<")&&raw.endsWith(">"))raw=raw.slice(1,-1);
  if(!raw||raw.startsWith("#")||/[\x00-\x1f]/.test(raw))return "";
  if(/^file:\/\//i.test(raw)){
    try{const url=new URL(raw);let p=decodeURIComponent(url.pathname);if(url.hostname&&url.hostname!=="localhost")p="//"+url.hostname+p;else if(/^\/[a-z]:\//i.test(p))p=p.slice(1);return p;}catch{return "";}
  }
  if(/^[a-z][a-z0-9+.-]*:/i.test(raw)&&!(/^[a-z]:[\\/]/i.test(raw)))return "";
  raw=raw.replace(/#L\d+(?:-L?\d+)?$/, "");
  try{return decodeURIComponent(raw);}catch{return raw;}
}

function renderInlineMarkdown(escapedLine) {
  const protectedSpans = [];
  const pushSpan = (html) => {
    const idx = protectedSpans.length;
    protectedSpans.push(html);
    return `\u0001SPAN_${idx}\u0001`;
  };
  let s = escapedLine.replace(/`([^`\n]+)`/g, (_, code) => pushSpan(`<code>${code}</code>`));
  s = renderInlineMath(s, pushSpan);

  s = s.replace(/\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/g, (_, label, url) => {
    return `<a href="${url}" target="_blank" rel="noopener noreferrer">${label}</a>`;
  });
  s = s.replace(/!?\[([^\]]+)\]\(((?:[^()\n]|\([^()\n]*\))+)\)/g, (full,label,target) => {
    if (/^https?:\/\//i.test(target)) return full;
    const localPath = normalizeLocalLinkPath(target);
    if (!localPath) return full;
    const safePath = escapeHtml(localPath);
    return pushSpan(`<button type="button" class="md-local-link" data-local-path="${safePath}" title="${safePath}">${label}</button>`);
  });
  s = s.replace(/\*\*([^*\n]+)\*\*/g, "<strong>$1</strong>");
  s = s.replace(/~~([^~\n]+)~~/g, "<del>$1</del>");
  s = s.replace(/(^|[^\w*])\*([^*\n]+)\*([^\w*]|$)/g, "$1<em>$2</em>$3");

  return s.replace(/\u0001SPAN_(\d+)\u0001/g, (_, idx) => protectedSpans[Number(idx)] || "");
}

export function renderSafeMarkdown(raw) {
  const normalized = String(raw ?? "").replace(/\r\n/g, "\n");
  const planBlocks = [];
  const withoutPlans = normalized.replace(/<proposed_plan>([\s\S]*?)<\/proposed_plan>/gi, (_, inner) => {
    const idx = planBlocks.length;
    const cleanInner = String(inner || "").replace(/<\/?proposed_plan>/gi, "").trim();
    planBlocks.push(
      `<section class="proposed-plan-card" style="margin:10px 0;border:1px solid var(--line-strong, var(--line));border-radius:10px;background:var(--surface-paper);overflow:hidden">` +
      `<div style="padding:7px 12px;border-bottom:1px solid var(--line);font-size:12px;font-weight:600;color:var(--ink);display:flex;align-items:center;justify-content:space-between">` +
      `<span>实施计划</span><span style="font-weight:400;color:var(--ink-soft)">Proposed Plan</span></div>` +
      `<div class="md-body" style="padding:10px 12px">${renderSafeMarkdown(cleanInner)}</div></section>`
    );
    return `\n\u0000PLANBLK_${idx}\u0000\n`;
  });
  const { text: withoutDisplayMath, blocks: mathBlocks } = extractDisplayMath(withoutPlans);
  const safe = escapeHtml(withoutDisplayMath);
  const codeBlocks = [];
  const withPlaceholders = safe.replace(/```[^\n]*\n([\s\S]*?)```/g, (_, code) => {
    const idx = codeBlocks.length;
    codeBlocks.push(
      `<div class="md-code-block">${messageButton("copy-code", "复制代码", "copy", "md-code-copy")}<pre><code>${code.replace(/\n$/, "")}</code></pre></div>`
    );
    return `\n\u0000BLOCK_${idx}\u0000\n`;
  });

  const lines = withPlaceholders.split("\n");
  const out = [];
  let i = 0;

  while (i < lines.length) {
    const line = lines[i];
    const trimmed = line.trim();

    if (!trimmed) {
      i++;
      continue;
    }

    const planBlockMatch = trimmed.match(/^\u0000PLANBLK_(\d+)\u0000$/);
    if (planBlockMatch) {
      out.push(planBlocks[Number(planBlockMatch[1])] || "");
      i++;
      continue;
    }

    const blockMatch = trimmed.match(/^\u0000BLOCK_(\d+)\u0000$/);
    if (blockMatch) {
      out.push(codeBlocks[Number(blockMatch[1])] || "");
      i++;
      continue;
    }

    const mathBlockMatch = trimmed.match(/^\u0000MATHBLK_(\d+)\u0000$/);
    if (mathBlockMatch) {
      out.push(mathBlocks[Number(mathBlockMatch[1])] || "");
      i++;
      continue;
    }

    if (/^([-*_]){3,}$/.test(trimmed)) {
      out.push("<hr/>");
      i++;
      continue;
    }

    const headingMatch = trimmed.match(/^(#{1,4})\s+(.+)$/);
    if (headingMatch) {
      const level = headingMatch[1].length;
      out.push(`<h${level}>${renderInlineMarkdown(headingMatch[2])}</h${level}>`);
      i++;
      continue;
    }

    if (trimmed.startsWith("&gt;")) {
      const quoteLines = [];
      while (i < lines.length && lines[i].trim().startsWith("&gt;")) {
        quoteLines.push(renderInlineMarkdown(lines[i].trim().replace(/^&gt;\s?/, "")));
        i++;
      }
      out.push(`<blockquote>${quoteLines.join("<br/>")}</blockquote>`);
      continue;
    }

    if (trimmed.includes("|") && i + 1 < lines.length && /^\s*\|?[\s:-]+\|[\s|:-]*$/.test(lines[i + 1])) {
      const splitRow = (row) =>
        row
          .trim()
          .replace(/^\|/, "")
          .replace(/\|$/, "")
          .split("|")
          .map((c) => c.trim());
      const headers = splitRow(trimmed);
      i += 2;
      const rows = [];
      while (i < lines.length && lines[i].includes("|") && lines[i].trim()) {
        rows.push(splitRow(lines[i]));
        i++;
      }
      out.push(
        `<table><thead><tr>${headers.map((h) => `<th>${renderInlineMarkdown(h)}</th>`).join("")}</tr></thead><tbody>${rows
          .map((r) => `<tr>${r.map((c) => `<td>${renderInlineMarkdown(c)}</td>`).join("")}</tr>`)
          .join("")}</tbody></table>`
      );
      continue;
    }

    if (/^[-*+]\s+/.test(trimmed)) {
      const items = [];
      while (i < lines.length && /^\s*[-*+]\s+/.test(lines[i])) {
        items.push(`<li>${renderInlineMarkdown(lines[i].replace(/^\s*[-*+]\s+/, ""))}</li>`);
        i++;
      }
      out.push(`<ul>${items.join("")}</ul>`);
      continue;
    }

    if (/^\d+\.\s+/.test(trimmed)) {
      const items = [];
      while (i < lines.length && /^\s*\d+\.\s+/.test(lines[i])) {
        items.push(`<li>${renderInlineMarkdown(lines[i].replace(/^\s*\d+\.\s+/, ""))}</li>`);
        i++;
      }
      out.push(`<ol>${items.join("")}</ol>`);
      continue;
    }

    const paraLines = [];
    while (i < lines.length) {
      const t = lines[i].trim();
      if (
        !t ||
        /^\u0000(?:BLOCK|MATHBLK)_\d+\u0000$/.test(t) ||
        /^#{1,4}\s+/.test(t) ||
        t.startsWith("&gt;") ||
        /^[-*+]\s+/.test(t) ||
        /^\d+\.\s+/.test(t) ||
        /^([-*_]){3,}$/.test(t)
      ) {
        break;
      }
      paraLines.push(renderInlineMarkdown(t));
      i++;
    }
    if (paraLines.length) {
      out.push(`<p>${paraLines.join("<br/>")}</p>`);
    }
  }

  return out.join("");
}

// Reuse only complete blocks. A blank line inside a fence, plan or display
// formula does not end the block. The normal renderer owns ambiguous input.
function markdownTail(text) {
  let end = 0;
  for (const match of text.matchAll(/```[^\n]*\n[\s\S]*?```|```|\$\$|\\\[|\n\n/g)) {
    const token = match[0];
    if (token === "```") {
      const line = text.indexOf("\n", match.index + 3);
      if (line >= 0) return {end:match.index, code:line + 1};
      break;
    }
    if (!token.includes("\n")) break;
    end = match.index + token.length;
  }
  return {end, code:-1};
}

// Retain the reader's selection in the common prefix of a growing list or
// paragraph. Only descend through plain containers produced by our renderer.
function patchMarkdownTail(parent, current, incoming) {
  while (current && incoming.firstChild) {
    const next = incoming.firstChild;
    if (!current.isEqualNode(next)) {
      if (current.nodeType === Node.TEXT_NODE && next.nodeType === Node.TEXT_NODE &&
          next.data.startsWith(current.data)) {
        current.appendData(next.data.slice(current.length));
      } else if (current.nodeName === next.nodeName && /^(?:P|UL|OL|LI)$/.test(current.nodeName) &&
          !current.hasAttributes() && !next.hasAttributes()) {
        patchMarkdownTail(current, current.firstChild, next);
      } else break;
    }
    current = current.nextSibling;
    next.remove();
  }
  while (current) {
    const next = current.nextSibling;
    current.remove();
    current = next;
  }
  if (incoming.nodeType === Node.DOCUMENT_FRAGMENT_NODE) parent.append(incoming);
  else while (incoming.firstChild) parent.append(incoming.firstChild);
}

const liveMarkdown = new WeakMap();

export function paintStreamingMarkdown(body, raw, render = renderSafeMarkdown) {
  const text = String(raw ?? "").replace(/\r\n/g, "\n");
  if (render !== renderSafeMarkdown || /[\u0000\u0002]|<proposed_plan>/i.test(text)) {
    liveMarkdown.delete(body);
    body.innerHTML = render(text);
    return;
  }
  const previous = liveMarkdown.get(body);
  const reuse = previous && text.startsWith(previous.prefix) &&
    (!previous.last || previous.last.parentNode === body) &&
    (!previous.open || text.startsWith(previous.header, previous.prefix.length));
  const offset = reuse ? previous.prefix.length : 0;
  const rest = text.slice(offset);
  const {end, code} = markdownTail(rest);
  let last = reuse ? previous.last : null;

  // While a fence is open its content is literal, even if it contains markup.
  // On close or correction, let the ordinary parser reconcile the whole block.
  const open = reuse && previous.open;
  if (code >= 0 && end === 0 && open && body.contains(open)) {
    const value = rest.slice(code);
    if (value.startsWith(open.data)) open.appendData(value.slice(open.length));
    else open.data = value;
    return;
  }

  const template = document.createElement("template");
  // Parse the last complete list item again with its continuation. The normal
  // parser decides if they still form one list (tables and blank lines can
  // change the answer); otherwise fall back to the full unfinished block.
  const completeLine = text.endsWith("\n") && !/\n[^\S\n]*\n$/.test(text);
  const listSafe = !/```|\$\$|\\\[/.test(rest.slice(end));
  const list = reuse && !end && listSafe && previous.list;
  if (list && text.startsWith(list.prefix) && body.contains(list.last)) {
    const start = list.prefix.lastIndexOf("\n", list.prefix.length - 2) + 1;
    template.innerHTML = render(text.slice(start));
    const next = template.content.firstChild, parent = list.last.parentNode;
    if (next && !next.nextSibling && next.nodeName === parent.nodeName && list.last.isEqualNode(next.firstChild)) {
      patchMarkdownTail(parent, list.last, next);
      if (completeLine) {
        list.prefix = text;
        list.last = parent.lastChild;
      }
      return;
    }
  }
  template.innerHTML = render(end || code >= 0 ? rest.slice(0, end) : rest);
  patchMarkdownTail(body, last ? last.nextSibling : body.firstChild, template.content);
  if (end || code >= 0) last = body.lastChild;
  const cache = {prefix: text.slice(0, offset + end), last};
  if (code >= 0) {
    body.insertAdjacentHTML("beforeend", render("```\n```"));
    cache.header = rest.slice(end, code);
    cache.open = document.createTextNode(rest.slice(code));
    body.lastElementChild.querySelector("pre code").append(cache.open);
  } else if (end && end < rest.length) {
    body.insertAdjacentHTML("beforeend", render(rest.slice(end)));
  }
  const tail = body.lastElementChild;
  if (listSafe && completeLine && tail?.matches("ol,ul")) {
    cache.list = {prefix:text, last:tail.lastElementChild};
  }
  liveMarkdown.set(body, cache);
}

const TIMELINE_ICONS = {
  think: '<path d="M9 17c0-3-4-4-4-9a7 7 0 0 1 14 0c0 5-4 6-4 9zM10 21h4M12 17v-6l-2-2m2 2 2-2"/>',
  terminal: '<rect x="2" y="4" width="20" height="16" rx="3"/><path d="m6 9 3 3-3 3m6 0h5"/>',
  read: '<path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8zM14 2v6h6M8 12h8m-8 4h6"/>',
  search: '<circle cx="10.5" cy="10.5" r="7"/><path d="m16 16 5 5"/>',
  edit: '<path d="m4 16 12-12a2.83 2.83 0 0 1 4 4L8 20l-5 1zM14 6l4 4"/>',
  tool: '<path d="m8 6-6 6 6 6m8-12 6 6-6 6"/>',
};

function toolIconKey(name) {
  const key = String(name).toLowerCase();
  if (key === "read") return "read";
  if (/find|grep|glob|search/.test(key)) return "search";
  if (/write|edit|patch/.test(key)) return "edit";
  if (/bash|shell|exec|command|pwsh|^cmd$/.test(key)) return "terminal";
  return "tool";
}

function timelineSummary(icon, label, preview, status = "") {
  return `<summary class="tl-node-summary">
    <svg class="tl-node-icon" aria-hidden="true" viewBox="0 0 24 24">${TIMELINE_ICONS[icon]}</svg>
    <span class="tl-node-label">${escapeHtml(label)}</span>
    <span class="tl-preview">${escapeHtml(preview)}</span>
    ${status}
    <svg class="tl-chevron" aria-hidden="true" viewBox="0 0 16 16"><path d="m6 4 4 4-4 4"/></svg>
  </summary>`;
}

// Keep collapsed bodies out of the DOM, particularly multi-page command logs.
const deferredBodies = new WeakMap();

export function timelineFragment(html, bodies) {
  const fragment = document.createRange().createContextualFragment(html);
  fragment.querySelectorAll(".tl-node").forEach((node, i) => {
    deferredBodies.set(node, bodies[i]);
    if (node.open) showTimelineBody(node);
  });
  const groups = new Set();
  for (const command of fragment.querySelectorAll(".tl-command")) groupCommand(command, groups);
  groups.forEach(updateCommandSummary);
  const toolGroups = new Set();
  groupToolSteps(fragment, toolGroups);
  toolGroups.forEach(updateToolGroupSummary);
  return fragment;
}

const TOOL_GROUP_MIN = 3;

function toolGroupContainer(tool) {
  const timeline = tool.parentElement;
  return timeline?.matches(".tl-timeline") && timeline.childElementCount === 1 ? timeline : tool;
}

function makeToolGroup(firstRow, firstTool) {
  const group = document.createElement("details");
  group.className = "tl-tool-group";
  group.innerHTML = `<summary class="tl-node-summary">
    <svg class="tl-node-icon" aria-hidden="true" viewBox="0 0 24 24">${TIMELINE_ICONS.tool}</svg>
    <span class="tl-group-count"></span>
    <svg class="tl-chevron" aria-hidden="true" viewBox="0 0 16 16"><path d="m6 4 4 4-4 4"/></svg>
  </summary><div class="tl-command-list"></div>`;
  group.open = chatDisplay.commands === "expanded" || firstTool.open;
  firstRow.before(group);
  return group;
}

export function groupToolSteps(root, dirty) {
  const candidates = [...root.querySelectorAll(".tl-tool-node:not(.tl-command)")];
  const visited = new Set();
  for (const tool of candidates) {
    if (visited.has(tool) || tool.closest(".tl-tool-group, .tl-command-group")) continue;
    const row = toolGroupContainer(tool);
    const parent = row.parentElement;
    if (!parent) continue;
    // Collect contiguous non-command tool siblings at this level.
    const run = [];
    let cursor = row;
    while (cursor) {
      const node = cursor.matches?.(".tl-tool-node:not(.tl-command)")
        ? cursor
        : cursor.matches?.(".tl-timeline") && cursor.childElementCount === 1
          ? cursor.querySelector(":scope > .tl-tool-node:not(.tl-command)")
          : null;
      if (!node || visited.has(node)) break;
      run.push({ row: cursor, node });
      cursor = cursor.nextElementSibling;
    }
    if (run.length >= TOOL_GROUP_MIN) {
      const group = makeToolGroup(run[0].row, run[0].node);
      for (const item of run) {
        visited.add(item.node);
        if (item.node.open) group.open = true;
        group.lastElementChild.append(item.row);
      }
      dirty.add(group);
    } else {
      for (const item of run) visited.add(item.node);
    }
  }
}

export function updateToolGroupSummary(group) {
  const list = group.lastElementChild;
  const tools = [...list.querySelectorAll(".tl-tool-node")];
  const total = tools.length;
  const running = tools.filter(t => t.classList.contains("is-running")).length;
  const failed = tools.filter(t => t.classList.contains("is-err")).length;
  const counts = new Map();
  for (const t of tools) {
    const label = t.querySelector(".tl-node-label")?.textContent?.trim() || "工具";
    counts.set(label, (counts.get(label) || 0) + 1);
  }
  const breakdown = [...counts.entries()].slice(0, 3).map(([k, v]) => `${k} ${v}`).join(" · ");
  const head = running ? `${total} 步工具操作 · ${running} 步运行中` : `执行了 ${total} 步工具操作`;
  const extra = [breakdown, failed ? `${failed} 步失败` : ""].filter(Boolean).join(" · ");
  group.querySelector(".tl-group-count").textContent = extra ? `${head}（${extra}）` : head;
  group.classList.toggle("has-error", failed > 0);
  group.classList.toggle("has-running", running > 0);
}

// History shares a timeline between tools. Live tools each keep their own
// wrapper so an output delta can replace just that row without closing the group.
export function groupCommand(command, dirty) {
  const group = command.closest(".tl-command-group");
  if (group) {
    dirty.add(group);
    return;
  }
  const timeline = command.parentElement;
  const row = timeline?.matches(".tl-timeline") && timeline.childElementCount === 1 ? timeline : command;
  const prev = row.previousElementSibling;
  if (!prev) return;
  let target = prev;
  if (!prev.matches(".tl-command-group")) {
    const first = prev.matches(".tl-command") ? prev : prev.querySelector(":scope > .tl-command:only-child");
    if (!first) return;
    target = document.createElement("details");
    target.className = "tl-command-group";
    target.innerHTML = `<summary class="tl-node-summary">
      <svg class="tl-node-icon" aria-hidden="true" viewBox="0 0 24 24">${TIMELINE_ICONS.terminal}</svg>
      <span class="tl-group-count"></span>
      <svg class="tl-chevron" aria-hidden="true" viewBox="0 0 16 16"><path d="m6 4 4 4-4 4"/></svg>
    </summary><div class="tl-command-list"></div>`;
    target.open = first.open || command.open;
    prev.before(target);
    target.lastElementChild.append(prev);
  }
  target.lastElementChild.append(row);
  dirty.add(target);
}

export function updateCommandSummary(group) {
  const list = group.lastElementChild;
  const total = list.childElementCount;
  const running = list.querySelectorAll(".tl-command.is-running").length;
  const failed = list.querySelectorAll(".tl-command.is-err").length;
  const label = running ? `${total} 条命令 · ${running} 条运行中` : `运行了 ${total} 条命令`;
  group.querySelector(".tl-group-count").textContent = label + (failed ? ` · ${failed} 条失败` : "");
  group.classList.toggle("has-error", failed > 0);
  group.classList.toggle("has-running", running > 0);
}

export function showTimelineBody(node) {
  const render = deferredBodies.get(node);
  if (!render) return;
  node.insertAdjacentHTML("beforeend", render());
  deferredBodies.delete(node);
}

function toolSummaryLine(name, rawInput) {
  if (rawInput == null || rawInput === "") return "";
  const args = typeof rawInput === "string" ? safeParseJson(rawInput) : rawInput;
  if (args && typeof args === "object") {
    if (String(name || "").toLowerCase() === "herdr_delegate") {
      const agent = args.agent ? `${args.agent} · ` : "";
      return `${agent}${String(args.task || "").slice(0, 80)}`;
    }
    if (String(name).toLowerCase() === "apply_patch" && Array.isArray(args.files) && args.files.length) {
      const paths = args.files.map(f => f?.path).filter(p => typeof p === "string" && p.trim());
      if (paths.length) return paths[0].slice(0, 90) + (paths.length > 1 ? " 等 " + paths.length + " 个文件" : "");
    }
    const target = args.command || args.cmd || args.path || args.file_path || args.query || args.pattern || args.url || args.task || args.description;
    if (target) {
      const text = Array.isArray(target) ? target.join(" ") : String(target);
      return text.slice(0, 240).replace(/\s+/g, " ").trim();
    }
  }
  return String(typeof rawInput === "string" ? rawInput : JSON.stringify(rawInput)).slice(0, 96).split("\n")[0];
}

function thinkingPreview(text) {
  return text.trimStart().slice(0, 96).split("\n")[0].replace(/[*#`]/g, "").slice(0, 72);
}

function thinkingBody(text) {
  return `<div class="tl-node-body md-body">${renderSafeMarkdown(text)}</div>`;
}

function tlThinkingNodeHtml(text, bodies) {
  if (!text?.trim()) return "";
  bodies.push(() => thinkingBody(text));
  return `<details class="tl-node tl-think-node">${timelineSummary("think", "思考", thinkingPreview(text))}</details>`;
}

export function updateStreamingThinkingNode(container, text) {
  const details = container?.querySelector?.(".tl-think-node");
  if (!details) return false;
  const preview = details.querySelector(".tl-preview");
  const label = thinkingPreview(text);
  if (preview && preview.textContent !== label) preview.textContent = label;
  const body = details.querySelector(".tl-node-body");
  if (details.open) {
    deferredBodies.delete(details);
    if (!body) details.insertAdjacentHTML("beforeend", thinkingBody(text));
    else paintStreamingMarkdown(body, text);
  } else {
    // A previously opened node already has a body. Only retain its latest
    // deferred value so reopening cannot append a second copy.
    body?.remove();
    deferredBodies.set(details, () => thinkingBody(text));
  }
  return true;
}

const TOOL_LOG_COLLAPSE_LINES = 18;
const TOOL_LOG_COLLAPSE_CHARS = 1600;
const TOOL_LOG_PREVIEW_LINES = 8;
const TOOL_LOG_PREVIEW_CHARS = 800;

function formatLogSize(len) {
  return len < 1024 ? `${len} 字符` : `${(len / 1024).toFixed(1)} KB`;
}

function renderToolField(key, value) {
  const text = typeof value === "string" ? value : JSON.stringify(value, null, 2);
  const lines = text.split("\n");
  if (lines.length <= TOOL_LOG_COLLAPSE_LINES && text.length <= TOOL_LOG_COLLAPSE_CHARS) {
    return `<div class="tl-field"><div class="tl-field-k">${key}</div><pre class="tl-pre">${escapeHtml(text)}</pre></div>`;
  }
  const previewLines = lines.slice(0, TOOL_LOG_PREVIEW_LINES).join("\n");
  const preview = previewLines.length > TOOL_LOG_PREVIEW_CHARS
    ? previewLines.slice(0, TOOL_LOG_PREVIEW_CHARS) + "…"
    : previewLines;
  const hiddenLines = Math.max(0, lines.length - TOOL_LOG_PREVIEW_LINES);
  const sizeLabel = formatLogSize(text.length);
  const stats = `${lines.length} 行 · ${sizeLabel}`;
  const remain = hiddenLines ? `其余 ${hiddenLines} 行 / 共 ${sizeLabel}` : `共 ${sizeLabel}`;
  return `<div class="tl-field tl-field-long">
    <div class="tl-field-k"><span>${key}</span><span class="tl-field-stats">${stats}</span></div>
    <pre class="tl-pre tl-pre-preview">${escapeHtml(preview)}</pre>
    <details class="tl-log-collapse">
      <summary><span class="tl-log-when-closed">展开完整${key}（${remain}）</span><span class="tl-log-when-open">收起完整${key}</span></summary>
      <pre class="tl-pre">${escapeHtml(text)}</pre>
    </details>
  </div>`;
}

function toolBody(input, output) {
  const fields = [];
  for (const [key, value] of [["输入", input], ["输出", output]]) {
    if (value == null || value === "") continue;
    fields.push(renderToolField(key, value));
  }
  return fields.length ? `<div class="tl-node-body">${fields.join("")}</div>` : "";
}

// Output updates have no effect on the summary of a running tool. Keep the
// same row and group, including their focus, until a visible field changes.
export function deferToolOutput(row, previous, tool) {
  if (previous.phase === "end" || tool.phase === "end" ||
      previous.toolName !== tool.toolName || previous.args !== tool.args) return false;
  const details = row.querySelector(".tl-tool-node");
  if (!details || details.open) return false;
  details.querySelector(".tl-node-body")?.remove();
  deferredBodies.set(details, () => toolBody(tool.args, tool.text));
  return true;
}

function tlToolNodeHtml({ name, inputRaw, output, isError = false, running = false, metaText = "" }, bodies) {
  const icon = toolIconKey(name);
  const status = isError ? "失败" : running ? "运行中" : metaText;
  const tag = status ? `<span class="tag">${escapeHtml(status)}</span>` : "";
  bodies.push(() => toolBody(inputRaw, output));
  return `<details class="tl-node tl-tool-node${icon === "terminal" ? " tl-command" : ""}${isError ? " is-err" : running ? " is-running" : ""}"${chatDisplay.commands === "expanded" ? " open" : ""}>
    ${timelineSummary(icon, icon === "terminal" ? (running ? "运行中" : isError ? "失败" : "已运行") : toolLabelByName(name), toolSummaryLine(name, inputRaw), icon === "terminal" && (running || isError) ? "" : tag)}
  </details>`;
}

// Only interpret protocol metadata at the end of an assistant message.
// Code examples, user text and tool output are never parsed as citations.
export function assistantContent(raw, streaming = false) {
  const text = String(raw ?? "");
  const marker = "<oai-mem-citation>";
  const start = text.lastIndexOf(marker);
  if (start < 0) {
    if (streaming) {
      const last = text.slice(text.lastIndexOf("\n") + 1);
      if (last && marker.startsWith(last)) return {text:text.slice(0,-last.length)};
    }
    return {text};
  }
  if (start && text[start-1] !== "\n") return {text};
  const body = text.slice(0,start);
  if ((body.match(/^ {0,3}(?:```|~~~)/gm)?.length || 0) % 2) return {text};
  const tail = text.slice(start);
  const match = /^<oai-mem-citation>\s*<citation_entries>([\s\S]*?)<\/citation_entries>\s*(?:<rollout_ids>[\s\S]*?<\/rollout_ids>\s*)?<\/oai-mem-citation>\s*$/.exec(tail);
  if (!match) return {text:streaming && !tail.includes("</oai-mem-citation>") ? body.trimEnd() : text};
  const entries = match[1].split(/\r?\n/).map(line => line.trim()).filter(Boolean).map(line => {
    const row = /^(.+?:\d+(?:-\d+)?)\|note=\[(.*)\]$/.exec(line);
    return row ? {source:row[1], note:row[2]} : {source:line, note:""};
  });
  return {text:body.trimEnd(), entries};
}

function chatIris(text) {
  const iris = getService("iris");
  return iris?.isChatEnabled?.() && iris.hasMarkup?.(text) ? iris : null;
}

// Iris and completed citations need the full renderer and its hydration pass.
export function paintPlainStreamPart(body, raw) {
  const {text, entries} = assistantContent(raw, true);
  if (entries?.length || chatIris(text)) return false;
  paintStreamingMarkdown(body, text);
  return true;
}

function assistantHtml(raw, streaming = false, sessionId = "") {
  const {text, entries} = assistantContent(raw, streaming);
  const iris = chatIris(text);
  const html = iris
    ? iris.renderMarkdown(text, { streaming, renderMarkdown: renderSafeMarkdown, sessionId })
    : renderSafeMarkdown(text);
  if (!entries?.length) return html;
  const state = chatDisplay.citations === "expanded" ? " open" : chatDisplay.citations === "hidden" ? " hidden" : "";
  return html + `<details class="mem-sources"${state}><summary>记忆引用 · ${entries.length}</summary><ul>${
    entries.map(({source,note}) => `<li><code>${escapeHtml(source)}</code> ${escapeHtml(note)}</li>`).join("")
  }</ul></details>`;
}

function canOfferIrisEnhance(text, parts = []) {
  const iris = getService("iris");
  if (!iris?.isChatEnabled?.() || iris.getTier?.() !== "boost") return false;
  if (Array.isArray(parts) && parts.some((p) => p?.kind === "ui_widget" && p.tier === "boost")) return false;
  const clean = String(text || "");
  if (/<ui-boost\b|```iris-boost\b/i.test(clean)) return false;
  return clean.trim().length >= 220;
}

// Never connect a second srcdoc while reconciling the stream with its final
// message. moveBefore keeps the browsing context, JS heap and focus alive.
export function retainIrisBoost(previous, incoming) {
  if (!Element.prototype.moveBefore || !incoming.querySelector(".iris-boost-shell")) return;
  const available = new Map();
  for (const root of previous) {
    if (!root?.isConnected) continue;
    for (const el of root.querySelectorAll(".iris-artifact[data-iris-artifact]")) {
      if (!el.querySelector(".iris-boost-shell")) continue;
      const key = el.dataset.irisArtifact;
      if (!available.has(key)) available.set(key, []);
      available.get(key).push(el);
    }
  }
  const moves = [];
  for (const next of incoming.querySelectorAll(".iris-artifact[data-iris-artifact]")) {
    const live = available.get(next.dataset.irisArtifact)?.shift();
    if (!live) continue;
    const slot = document.createComment("iris");
    next.replaceWith(slot);
    moves.push([live, slot]);
  }
  return () => {
    for (const [live, slot] of moves) {
      slot.parentNode.moveBefore(live, slot);
      slot.remove();
    }
  };
}

export function hydrateIris(container, options = {}) {
  const iris = getService("iris");
  if (!container?.querySelector?.(".iris-root, .iris-boost-shell, .iris-boost-fallback")) return null;
  if (!iris) return null;
  try {
    return iris.hydrate(container, options) || null;
  } catch (error) {
    console.warn("iris hydrate failed:", error);
    return null;
  }
}

export function turnText(turn) {
  const user = turn.role === "user" || turn.role === "compaction";
  return (turn.blocks || []).filter((b) => user || b.block_type === "text")
    .map((b) => b.text).filter(Boolean).join(user ? "\n" : "\n\n");
}

const USER_PROTOCOL_TAG_RE = /<(command-message|command-name|skill-format|command-args|system-reminder|task-notification|local-command-stdout|local-command-stderr)>([\s\S]*?)<\/\1>/gi;
const USER_FENCE_RE = /(^ {0,3}(?:`{3,}|~{3,})[^\n]*\n[\s\S]*?\n {0,3}(?:`{3,}|~{3,})[ \t]*(?:\n|$))/gm;

function parseUserProtocolBlocks(rawText) {
  const normalized = String(rawText ?? "").replace(/\r\n/g, "\n");
  if (!normalized) {
    return {
      raw: "",
      body: "",
      hasCommand: false,
      commandName: "",
      commandMessage: "",
      commandArgs: "",
      skillFormat: false,
      contextBlocks: [],
    };
  }
  const fences = [];
  const shielded = normalized.replace(USER_FENCE_RE, (match) => {
    const idx = fences.length;
    fences.push(match);
    return `\u0000FENCE_${idx}\u0000`;
  });

  let hasCommand = false;
  let commandName = "";
  let commandMessage = "";
  let commandArgs = "";
  let skillFormat = false;
  const contextBlocks = [];

  const stripped = shielded.replace(USER_PROTOCOL_TAG_RE, (full, rawTag, rawInner) => {
    const tag = String(rawTag).toLowerCase();
    const inner = String(rawInner ?? "").trim();
    if (tag === "command-name") {
      hasCommand = true;
      if (inner) commandName = inner;
      return "";
    }
    if (tag === "command-message") {
      hasCommand = true;
      if (inner) commandMessage = inner;
      return "";
    }
    if (tag === "skill-format") {
      hasCommand = true;
      if (/^true$/i.test(inner)) skillFormat = true;
      return "";
    }
    if (tag === "command-args") {
      hasCommand = true;
      if (inner) commandArgs = inner;
      return "";
    }
    if (tag === "system-reminder") {
      if (inner) contextBlocks.push({ kind: tag, label: "系统上下文", content: inner });
      return "";
    }
    if (tag === "task-notification") {
      if (inner) {
        const status = inner.match(/<status>([\s\S]*?)<\/status>/i)?.[1]?.trim() || "";
        const summary = inner.match(/<summary>([\s\S]*?)<\/summary>/i)?.[1]?.trim() || "";
        const note = inner.match(/<note>([\s\S]*?)<\/note>/i)?.[1]?.trim() || "";
        const taskId = inner.match(/<task-id>([\s\S]*?)<\/task-id>/i)?.[1]?.trim() || "";
        const headParts = ["后台任务通知", status, summary].filter(Boolean);
        const label = headParts.join(" · ").slice(0, 90);
        const pretty = [
          taskId ? `任务 ID: ${taskId}` : "",
          status ? `状态: ${status}` : "",
          summary ? `摘要: ${summary}` : "",
          note ? `\n${note}` : "",
        ].filter(Boolean).join("\n") || inner;
        contextBlocks.push({ kind: tag, label, content: pretty });
      }
      return "";
    }
    if (tag === "local-command-stdout") {
      if (inner) contextBlocks.push({ kind: tag, label: "命令输出", content: inner });
      return "";
    }
    if (tag === "local-command-stderr") {
      if (inner) contextBlocks.push({ kind: tag, label: "命令错误输出", content: inner });
      return "";
    }
    return full;
  });

  const restored = stripped.replace(/\u0000FENCE_(\d+)\u0000/g, (_, idx) => fences[Number(idx)] || "");
  return {
    raw: normalized.trim(),
    body: restored.trim(),
    hasCommand,
    commandName,
    commandMessage,
    commandArgs,
    skillFormat,
    contextBlocks,
  };
}

export function isSkillCommandText(rawText) {
  const parsed = parseUserProtocolBlocks(rawText);
  return Boolean(parsed.skillFormat && parsed.hasCommand && !parsed.body);
}

function stripFrontmatter(text) {
  const match = /^---\n([\s\S]*?)\n---\s*/.exec(text);
  return match ? { frontmatter: match[1], content: text.slice(match[0].length) } : { frontmatter: "", content: text };
}

function isSkillReferenceDoc(text, afterSkillCommand = false) {
  const trimmed = String(text ?? "").trim();
  if (!trimmed) return false;
  const { frontmatter, content } = stripFrontmatter(trimmed);
  const body = content.trim();
  if (afterSkillCommand) {
    if (frontmatter && /^(name|description)\s*:/m.test(frontmatter)) return true;
    if (/^#{1,3}\s+/m.test(body)) return true;
    return trimmed.length >= 200;
  }
  if (trimmed.length < 400) return false;
  const startsWithH1 = /^#\s+\S/.test(body) || (Boolean(frontmatter) && /^(name|description)\s*:/m.test(frontmatter));
  if (!startsWithH1) return false;
  const signals = [
    /^#{2,4}\s+\S/m.test(body),
    (body.match(/^[-*+]\s+\S/gm)?.length || 0) + (body.match(/^\d+\.\s+\S/gm)?.length || 0) >= 2,
    /\*\*[^*\n]+\*\*/.test(body),
    /```[\s\S]*?```/.test(body),
    /^\|.*\|$/m.test(body),
  ].filter(Boolean).length;
  return signals >= 2;
}

function extractSkillDocTitle(text) {
  const trimmed = String(text ?? "").trim();
  const { frontmatter, content } = stripFrontmatter(trimmed);
  const h1 = /^#\s+(.+)$/m.exec(content);
  if (h1?.[1]) {
    const clean = h1[1].replace(/[*`]/g, "").trim();
    return clean.length > 48 ? clean.slice(0, 48).trimEnd() + "…" : clean;
  }
  const fmName = /^name:\s*["']?([^"'\n]+)["']?/m.exec(frontmatter);
  if (fmName?.[1]) {
    const clean = fmName[1].trim();
    return clean.length > 48 ? clean.slice(0, 48).trimEnd() + "…" : clean;
  }
  const firstLine = content.split("\n").map((l) => l.trim()).find(Boolean) || "参考文档";
  const clean = firstLine.replace(/^[#>*`\s-]+/, "").replace(/[*`]/g, "").trim() || "参考文档";
  return clean.length > 48 ? clean.slice(0, 48).trimEnd() + "…" : clean;
}

function renderCommandChipHtml(parsed, srcAttrs = "") {
  const baseName = parsed.commandName || parsed.commandMessage || "command";
  let iconChar = "⌘";
  let label = "";
  if (parsed.skillFormat) {
    iconChar = "⚡";
    label = `技能 · ${baseName.replace(/^\//, "")}`;
  } else {
    const cmd = parsed.commandName
      ? (parsed.commandName.startsWith("/") ? parsed.commandName : `/${parsed.commandName}`)
      : parsed.commandMessage;
    label = cmd;
  }
  if (parsed.commandArgs) {
    const shortArgs = parsed.commandArgs.replace(/\s+/g, " ").trim();
    if (shortArgs) {
      label += ` · ${shortArgs.length > 36 ? shortArgs.slice(0, 36).trimEnd() + "…" : shortArgs}`;
    }
  }
  return `<details class="turn-command-chip"${srcAttrs}><summary class="turn-command-chip-summary"><span class="turn-command-chip-icon" aria-hidden="true">${iconChar}</span><span class="turn-command-chip-label">${escapeHtml(label)}</span><svg class="turn-command-chip-chevron" aria-hidden="true" viewBox="0 0 16 16"><path d="m6 4 4 4-4 4"/></svg></summary><pre class="turn-command-raw">${escapeHtml(parsed.raw)}</pre></details>`;
}

function renderContextFoldHtml(block) {
  const content = String(block?.content ?? "").trim();
  if (!content) return "";
  const isMarkdown = block.kind === "system-reminder" && (/^#{1,4}\s|\*\*[^*\n]+\*\*|^[-*+]\s/m.test(content));
  const inner = isMarkdown
    ? `<div class="md-body">${renderSafeMarkdown(content)}</div>`
    : `<pre class="turn-command-raw">${escapeHtml(content)}</pre>`;
  return `<details class="turn-skill-fold turn-context-fold"><summary class="turn-skill-fold-summary"><span class="turn-skill-fold-title">${escapeHtml(block.label)}</span><svg class="turn-command-chip-chevron" aria-hidden="true" viewBox="0 0 16 16"><path d="m6 4 4 4-4 4"/></svg></summary>${inner}</details>`;
}

function renderSkillFoldHtml(text, srcAttrs = "") {
  const title = extractSkillDocTitle(text);
  return `<details class="turn-skill-fold"${srcAttrs}><summary class="turn-skill-fold-summary"><span class="turn-skill-fold-title">📄 技能参考 · ${escapeHtml(title)}（点击展开）</span><svg class="turn-command-chip-chevron" aria-hidden="true" viewBox="0 0 16 16"><path d="m6 4 4 4-4 4"/></svg></summary><div class="md-body">${renderSafeMarkdown(text)}</div></details>`;
}

function isCompactSummaryText(text) {
  const s = String(text ?? "").trimStart();
  if (!s) return false;
  return (
    /^This session is being continued from a previous conversation/i.test(s) ||
    /^(?:The|This) conversation is being continued/i.test(s) ||
    /Summary:\s*\n\s*1\.\s*Primary Request/i.test(s) ||
    /The conversation history before this point was compacted into the following summary:/i.test(s) ||
    /^Another language model started to solve this problem/i.test(s) ||
    /^A summary of the previous conversation/i.test(s) ||
    /<(?:compaction_summary|conversation_summary)>[\s\S]*<\/(?:compaction_summary|conversation_summary)>/i.test(s)
  );
}

function stripCompactionTags(text) {
  return String(text ?? "")
    .replace(/<\/?(?:compaction_summary|conversation_summary)>/gi, "")
    .trim();
}

function renderCompactFoldHtml(text, srcAttrs = "") {
  const clean = stripCompactionTags(text);
  return `<details class="turn-skill-fold turn-compact-fold"${srcAttrs}><summary class="turn-skill-fold-summary"><span class="turn-skill-fold-title">📦 上下文压缩摘要（点击展开）</span><svg class="turn-command-chip-chevron" aria-hidden="true" viewBox="0 0 16 16"><path d="m6 4 4 4-4 4"/></svg></summary><div class="md-body">${renderSafeMarkdown(clean)}</div></details>`;
}

const GALAXIA_MARKER_RE = /^\s*<!--\s*astrism:(?:swarm|galaxia)-room\b[^>]*-->\s*/i;
const GALAXIA_MARKER_ROOM_RE = /^\s*<!--\s*astrism:(?:swarm|galaxia)-room\b[^>]*?\broom\s*=\s*(?:"([^"]+)"|'([^']+)'|([^\s>]+))/i;
const GALAXIA_TITLE_RE = /(?:你在\s*(?:Galaxia|Swarm)\s*多\s*Agent\s*群聊|继续在群聊)「([^」]+)」中协(?:同工作|作)/;
const GALAXIA_TITLE_ALT_RE = /群聊「([^」]+)」/;
const GALAXIA_BOARD_SECTION_RE = /(?:^|\n)(?:最近看板消息|上次发言后的新消息|新增看板消息|增量看板消息)\s*(?:\n|$)/;
const GALAXIA_TRIGGER_HEAD_RE = /(?:^|\n)请回应触发本轮的(?:看板)?消息[：:\s]*\n/g;
const GALAXIA_PROACTIVE_RE = /这是主动发言请求/;
const GALAXIA_TRIGGER_SENDER_RE = /^((?:\[#\d+\]\s*)?[^\n:：\/\\()\[\]{}]{1,28})：([\s\S]+)$/;

function parseGalaxiaOrchestrationPrompt(rawText) {
  const normalized = String(rawText ?? "").replace(/\r\n/g, "\n");
  const trimmed = normalized.trimStart();
  if (!trimmed) return null;

  const hasMarker = GALAXIA_MARKER_RE.test(normalized);
  if (!hasMarker && /^(?:`{3,}|~{3,})/.test(trimmed)) return null;

  const titleMatch = GALAXIA_TITLE_RE.exec(normalized);
  GALAXIA_TRIGGER_HEAD_RE.lastIndex = 0;
  let lastTriggerMatch = null;
  let m;
  while ((m = GALAXIA_TRIGGER_HEAD_RE.exec(normalized)) !== null) {
    lastTriggerMatch = { index: m.index, length: m[0].length };
  }
  const hasBoardSection = GALAXIA_BOARD_SECTION_RE.test(normalized);

  if (!hasMarker && !(titleMatch && (lastTriggerMatch || hasBoardSection))) {
    return null;
  }

  const markerRoomMatch = GALAXIA_MARKER_ROOM_RE.exec(normalized);
  const roomTitle = (
    titleMatch?.[1] ||
    markerRoomMatch?.[1] ||
    markerRoomMatch?.[2] ||
    markerRoomMatch?.[3] ||
    GALAXIA_TITLE_ALT_RE.exec(normalized)?.[1] ||
    ""
  ).trim();
  const isProactive = GALAXIA_PROACTIVE_RE.test(normalized);

  let contextText = "";
  let triggerBody = "";
  if (lastTriggerMatch) {
    contextText = normalized.slice(0, lastTriggerMatch.index).replace(GALAXIA_MARKER_RE, "").trim();
    triggerBody = normalized.slice(lastTriggerMatch.index + lastTriggerMatch.length).trim();
  } else {
    contextText = normalized.replace(GALAXIA_MARKER_RE, "").trim();
  }

  if (!triggerBody && isProactive) {
    triggerBody = "主动发言请求";
  }

  return {
    roomTitle,
    contextText,
    triggerBody,
    isProactive,
  };
}

function renderGalaxiaTriggerBodyHtml(triggerBody) {
  const text = String(triggerBody ?? "").trim();
  const match = GALAXIA_TRIGGER_SENDER_RE.exec(text);
  if (match && match[1].trim() && !/https?$/i.test(match[1].trim())) {
    return `<span class="galaxia-trigger-sender">${escapeHtml(match[1].trim())}</span><span class="galaxia-trigger-text">${escapeHtml(match[2].trimStart())}</span>`;
  }
  return escapeHtml(text);
}

function renderGalaxiaPromptFoldHtml(galaxia, srcAttrs = "") {
  const summaryTitle = galaxia.roomTitle
    ? `群聊上下文 · 「${galaxia.roomTitle}」（点击展开）`
    : "群聊上下文（点击展开）";
  const bodyHtml = galaxia.contextText
    ? `<div class="galaxia-prompt-fold-body md-body">${renderSafeMarkdown(galaxia.contextText)}</div>`
    : "";
  const foldHtml = `<details class="galaxia-prompt-fold"${!galaxia.triggerBody ? srcAttrs : ""}><summary class="galaxia-prompt-fold-summary"><span class="galaxia-prompt-fold-title">${escapeHtml(summaryTitle)}</span><svg class="galaxia-prompt-fold-chevron" aria-hidden="true" viewBox="0 0 16 16"><path d="m6 4 4 4-4 4"/></svg></summary>${bodyHtml}</details>`;

  if (!galaxia.triggerBody) {
    return foldHtml;
  }

  return `<div class="turn-user turn-galaxia-prompt" data-role="user"${srcAttrs}>${foldHtml}<div class="turn-user-body">${renderGalaxiaTriggerBodyHtml(galaxia.triggerBody)}</div>${msgActionsHtml({ edit: false })}</div>`;
}

export function renderUserMessageHtml(rawText, { editable = false, srcIdx = null, afterSkillCommand = false } = {}) {
  const text = String(rawText ?? "");
  if (!text) return "";
  const srcAttrs = srcIdx !== null && srcIdx !== undefined ? ` data-src="log" data-idx="${srcIdx}"` : "";
  if (isCompactSummaryText(text)) {
    return renderCompactFoldHtml(text, srcAttrs);
  }
  const galaxiaPrompt = parseGalaxiaOrchestrationPrompt(text);
  if (galaxiaPrompt) {
    return renderGalaxiaPromptFoldHtml(galaxiaPrompt, srcAttrs);
  }
  const parsed = parseUserProtocolBlocks(text);
  const hasProtocol = parsed.hasCommand || parsed.contextBlocks.length > 0;
  const isCompact = Boolean(parsed.body) && isCompactSummaryText(parsed.body);
  const isSkillDoc = !isCompact && Boolean(parsed.body) && isSkillReferenceDoc(parsed.body, afterSkillCommand);

  if (!hasProtocol && !isCompact && !isSkillDoc) {
    return `<div class="turn-user" data-role="user"${srcAttrs}><div class="turn-user-body">${escapeHtml(text)}</div>${msgActionsHtml({ edit: editable })}</div>`;
  }

  const contextHtml = parsed.contextBlocks.map(renderContextFoldHtml).filter(Boolean).join("");
  const chipHtml = parsed.hasCommand ? renderCommandChipHtml(parsed, !parsed.body && !contextHtml ? srcAttrs : "") : "";

  if (!parsed.body) {
    if (chipHtml && !contextHtml) return chipHtml;
    if (!chipHtml && parsed.contextBlocks.length === 1) {
      return srcAttrs
        ? contextHtml.replace(/^<details class="turn-skill-fold turn-context-fold"/, `<details class="turn-skill-fold turn-context-fold"${srcAttrs}`)
        : contextHtml;
    }
    return `<div class="turn-context-stack"${srcAttrs}>${chipHtml}${contextHtml}</div>`;
  }

  if (isCompact) {
    if (!chipHtml && !contextHtml) return renderCompactFoldHtml(parsed.body, srcAttrs);
    return `<div class="turn-context-stack"${srcAttrs}>${chipHtml}${contextHtml}${renderCompactFoldHtml(parsed.body)}</div>`;
  }

  if (isSkillDoc) {
    if (!chipHtml && !contextHtml) return renderSkillFoldHtml(parsed.body, srcAttrs);
    return `<div class="turn-context-stack"${srcAttrs}>${chipHtml}${contextHtml}${renderSkillFoldHtml(parsed.body)}</div>`;
  }

  return `<div class="turn-user" data-role="user"${srcAttrs}>${chipHtml}${contextHtml}<div class="turn-user-body">${escapeHtml(parsed.body)}</div>${msgActionsHtml({ edit: editable })}</div>`;
}

export function renderTurnHtml(turn, bodies, editable, options = {}) {
  const blocks = Array.isArray(turn.blocks) ? turn.blocks : [];
  if (turn.role === "compaction") {
    return renderCompactFoldHtml(turnText(turn));
  }
  if (turn.role === "user") {
    const userText = parseUserAttachments(turnText(turn)).text;
    return renderUserMessageHtml(userText, {
      editable,
      afterSkillCommand: Boolean(options?.afterSkillCommand),
    });
  }

  const pairedToolIds = new Set();
  const resultByToolId = new Map();
  for (const b of blocks) {
    if (b.block_type === "tool_use" && b.tool_use_id) pairedToolIds.add(b.tool_use_id);
    if (b.block_type === "tool_result" && b.tool_use_id) resultByToolId.set(b.tool_use_id, b);
  }

  const inner = [];
  const completed = [];
  let timelineNodes = [];
  const flushTimeline = () => {
    if (timelineNodes.length) {
      inner.push(`<div class="tl-timeline">${timelineNodes.join("")}</div>`);
      timelineNodes = [];
    }
  };

  for (const b of blocks) {
    if (b.block_type === "text" && b.text) {
      flushTimeline();
      inner.push(`<div class="md-body">${assistantHtml(b.text, false, options?.sessionId || "")}</div>`);
      continue;
    }
    if (b.block_type === "thinking" && b.text) {
      timelineNodes.push(tlThinkingNodeHtml(b.text, bodies));
      continue;
    }
    if (b.block_type === "tool_use") {
      const plan = toolPlan(b.tool_name, b.input_preview);
      if (plan && !b.is_error && !resultByToolId.get(b.tool_use_id)?.is_error) {
        flushTimeline();
        inner.push(plan);
        continue;
      }
      const paired = b.tool_use_id ? resultByToolId.get(b.tool_use_id) : null;
      if (paired && !b.is_error && paired.is_error === false) {
        completed.push({name: b.tool_name, input: b.input_preview, is_error: false});
      }
      timelineNodes.push(
        tlToolNodeHtml({
          name: b.tool_name || "tool",
          inputRaw: b.input_preview || "",
          output: paired?.output_preview || "",
          isError: Boolean(b.is_error || paired?.is_error),
        }, bodies)
      );
      continue;
    }
    if (b.block_type === "tool_result") {
      if (b.tool_use_id && pairedToolIds.has(b.tool_use_id)) continue;
      timelineNodes.push(
        tlToolNodeHtml({
          name: b.tool_name || "tool",
          inputRaw: "",
          output: b.output_preview || b.text || "",
          isError: Boolean(b.is_error),
        }, bodies)
      );
    }
  }
  flushTimeline();

  if (!inner.length) return "";
  inner.push(changeCards(completed, { agent: turn.agent || options?.agent, model: turn.model || options?.model }));
  const timestamp = turn.timestamp ? formatTime(Date.parse(turn.timestamp) || Date.now()) : "";
  if (blocks.some((b) => b.block_type === "text" && b.text)) {
    const joined = blocks.filter((b) => b.block_type === "text" && b.text).map((b) => b.text).join("\n\n");
    inner.push(msgActionsHtml({ meta: timestamp, enhance: canOfferIrisEnhance(joined) }));
  }
  return `<div class="turn-assistant" data-role="assistant">${inner.join("")}</div>`;
}

function safeParseJson(text) {
  try {
    return JSON.parse(text);
  } catch {
    return null;
  }
}

export const TODO_ICON_DONE = '<svg class="tp-icon is-done" width="16" height="16" viewBox="0 0 20 20" fill="none" aria-hidden="true"><circle cx="10" cy="10" r="8" stroke="currentColor" stroke-width="1.5"/><path d="M6.8 10.2l2.2 2.2 4.4-4.6" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>';
export const TODO_ICON_ACTIVE = '<span class="tp-icon is-doing tp-spinner" aria-hidden="true"></span>';
export const TODO_ICON_PENDING = '<svg class="tp-icon is-pending" width="16" height="16" viewBox="0 0 20 20" fill="none" aria-hidden="true"><circle cx="10" cy="10" r="8" stroke="currentColor" stroke-width="1.4" opacity="0.55"/></svg>';
export const TODO_ICON_FAILED = '<svg class="tp-icon is-failed" width="16" height="16" viewBox="0 0 20 20" fill="none" aria-hidden="true"><circle cx="10" cy="10" r="8" stroke="currentColor" stroke-width="1.5"/><path d="M7.3 7.3l5.4 5.4M12.7 7.3l-5.4 5.4" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/></svg>';

export function normalizeTodoRows(steps) {
  if (!Array.isArray(steps)) return [];
  return steps.map(s => ({
    title: typeof s === "string" ? s : s?.step || s?.content || s?.title || s?.text || s?.task || s?.subject || s?.description,
    done: /^(completed|done|finished|skipped)$/i.test(s?.status) || s?.completed === true,
    active: /^(in_progress|inProgress|running|active)$/i.test(s?.status),
    failed: /^(failed|error|cancelled|canceled)$/i.test(s?.status),
  })).filter(r => typeof r.title === "string" && r.title.trim());
}

function todoHtml(steps) {
  const rows = normalizeTodoRows(steps);
  if (!rows.length) return "";
  return `<section class="turn-plan" aria-label="任务步骤">
    <ul>${rows.map(r => {
      const cls = r.failed ? "failed" : r.done ? "done" : r.active ? "doing" : "pending";
      const label = r.failed ? "失败" : r.done ? "已完成" : r.active ? "进行中" : "待处理";
      const icon = r.failed ? TODO_ICON_FAILED : r.done ? TODO_ICON_DONE : r.active ? TODO_ICON_ACTIVE : TODO_ICON_PENDING;
      return `<li class="${cls}" title="${escapeHtml(r.title)}"><span class="tp-status" aria-label="${label}">${icon}</span><span class="tp-title">${escapeHtml(r.title)}</span></li>`;
    }).join("")}</ul></section>`;
}

export function extractPlanSteps(name, args) {
  if (!/^(update_plan|update_steps|todo_?write|todo_?list|write_todos|set_todos)$/i.test(String(name || ""))) return null;
  if (typeof args === "string") {
    try { args = JSON.parse(args); } catch { return null; }
  }
  if (Array.isArray(args?.phases)) return args.phases.flatMap(phase => phase?.tasks || []);
  let steps = args?.steps || args?.plan || args?.todos || args?.tasks || args?.items || (Array.isArray(args) ? args : null);
  if (typeof steps === "string") {
    try { steps = JSON.parse(steps); } catch { return null; }
  }
  return Array.isArray(steps) && steps.length ? steps : null;
}

function toolPlan(name, args) {
  const steps = extractPlanSteps(name, args);
  return steps ? todoHtml(steps) : "";
}

function renderUiWidgetPart(part, streaming = false, sessionId = "") {
  const iris = getService("iris");
  const content = String(part?.content || "");
  const htmlPayload = typeof part?.html === "string" ? part.html : "";
  const isBoost = part?.tier === "boost" || (Boolean(htmlPayload) && !part?.markup && !part?.spec);
  const title = String(part?.title || "").trim();
  const widgetId = String(part?.id || "");
  const escWidgetId = escapeHtml(widgetId);
  if (iris?.isChatEnabled?.()) {
    if (isBoost && htmlPayload) {
      const rendered = iris.renderBoostHtml(htmlPayload, {
        title,
        widgetId,
        sessionId,
        tier: iris.getTier?.() || "standard",
      });
      return `<div class="md-body iris-mcp-widget" data-widget-id="${escWidgetId}">${rendered}</div>`;
    }
    if (iris.hasMarkup?.(content)) {
      const rendered = iris.renderMarkdown(content, {
        streaming,
        renderMarkdown: renderSafeMarkdown,
        tier: iris.getTier?.() || "standard",
        widgetId,
        sessionId,
      });
      return `<div class="md-body iris-mcp-widget" data-widget-id="${escWidgetId}">${rendered}</div>`;
    }
  }
  const reason = iris
    ? "Iris 对话渲染已关闭，当前以可读摘要/代码显示。"
    : "Iris 插件已停用，当前以可读摘要/代码显示。";
  const summary = title ? `<p><strong>${escapeHtml(title)}</strong></p>` : "";
  return `<div class="md-body iris-mcp-widget is-fallback" data-widget-id="${escWidgetId}"><p class="account-note" role="status">${escapeHtml(reason)}</p>${summary}${renderSafeMarkdown(content)}</div>`;
}

export function partHtml(part, tools, bodies, streaming = false, sessionId = "") {
  if (part.kind === "text") return `<div class="md-body">${assistantHtml(part.text, streaming, sessionId)}</div>`;
  if (part.kind === "ui_widget") return renderUiWidgetPart(part, streaming, sessionId);
  if (part.kind === "steer") return `<div class="turn-user"><div class="turn-user-body">${escapeHtml(part.text)}</div></div>`;
  if (part.kind === "plan") return todoHtml(part.steps);
  const node = part.kind === "tool" ? renderToolStep(tools[part.index], bodies) : tlThinkingNodeHtml(part.text, bodies);
  return `<div class="tl-timeline">${node}</div>`;
}

export function finishParts(entry, reply, meta) {
  const parts = entry.parts;
  if (!entry.tools.length) meta.tools.forEach((_, index) => parts.push({kind:"tool", index}));
  if (meta.thinking_text && !entry.thinking) parts.unshift({kind:"thinking", text:meta.thinking_text});
  const last = parts.findLast(p => p.kind === "text");
  if (!last) parts.push({kind:"text", text:reply});
  else if (reply.trim() !== last.text.trim() && reply.trim() !== entry.content.trim()) {
    if (reply.startsWith(entry.content)) last.text += reply.slice(entry.content.length);
    else if (reply.startsWith(last.text) || !last.complete && last === parts.at(-1)) last.text = reply;
    else parts.push({kind:"text", text:reply});
  }
  return parts;
}

function renderToolStep(t, bodies) {
  const plan = !t.is_error && toolPlan(t.toolName ?? t.name, t.args ?? t.input);
  if (plan) return plan;
  const duration = Number(t.durationMs ?? t.duration_ms);
  const running = typeof t.phase === "string" && t.phase !== "end";
  return tlToolNodeHtml({
    name: t.toolName ?? t.name ?? "tool",
    inputRaw: t.args ?? t.input,
    output: t.text ?? t.output,
    isError: Boolean(t.is_error),
    running,
    metaText: duration > 0 ? `${(duration / 1000).toFixed(1)}s` : "",
  }, bodies);
}

function renderStreamShell() {
  return `<div class="turn-assistant" data-stream="1">
    <div data-stream-parts></div>
    <div class="herdr-stream-changes"></div>
    <div class="account-note" data-stream-body role="status">正在等待回复…</div>
    <div class="stream-speed" data-stream-speed></div>
  </div>`;
}

const messageIcons = {
  copy: '<rect x="8" y="8" width="13" height="13" rx="3"/><path d="M15 5V4.5A1.5 1.5 0 0 0 13.5 3h-8A2.5 2.5 0 0 0 3 5.5v8A1.5 1.5 0 0 0 4.5 15H5"/>',
  edit: '<path d="m15 5 4 4M4 20l4.6-1 11.3-11.3a2.8 2.8 0 0 0-4-4L4.8 15Z"/>',
  done: '<path d="m5 12 4 4L19 6"/>',
  failed: '<path d="m6 6 12 12M18 6 6 18"/>',
  iris: '<path d="M12 3l1.6 4.4L18 9l-4.4 1.6L12 15l-1.6-4.4L6 9l4.4-1.6Z"/><path d="M19 15l.7 2 2 .7-2 .7-.7 2-.7-2-2-.7 2-.7Z"/>',
};

export function messageIcon(icon) {
  return `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${messageIcons[icon]}</svg>`;
}

export function messageButton(action, label, icon, extra = "") {
  return `<button type="button" class="msg-action-btn ${extra}" data-${action} title="${label}" aria-label="${label}">${messageIcon(icon)}</button>`;
}

function msgActionsHtml({ edit = false, meta = "", enhance = false } = {}) {
  return `<div class="msg-actions">${messageButton("msg-copy", "复制原文", "copy")}${
    edit ? messageButton("msg-edit", "编辑消息", "edit") : ""
  }${enhance ? messageButton("iris-enhance", "用 Iris 增强可视化", "iris") : ""}${meta ? `<span class="msg-meta">${escapeHtml(meta)}</span>` : ""}</div>`;
}

export function renderChatEntryHtml(entry, index, bodies, editable, options = {}) {
  const kind = String(entry.kind || "event").toLowerCase();
  if (entry._pending) return renderStreamShell();
  if (kind === "prompt") {
    return renderUserMessageHtml(entry.content, {
      editable,
      srcIdx: index,
      afterSkillCommand: Boolean(options?.afterSkillCommand),
    });
  }
  if (kind === "assistant" || kind === "message") {
    const meta = entry.raw?.agent_meta || null;
    const info = [meta?.model, meta?.thinking, meta?.cost > 0 && formatCostUsd(meta.cost),
      meta?.tokens > 0 && (meta.tokens + " tok"), meta?.tps > 0 && (Number(meta.tps).toFixed(1) + " tok/s")]
      .filter(Boolean).join(" · ");
    const parts = meta?.parts || [
      ...(meta?.thinking_text ? [{kind:"thinking",text:meta.thinking_text}] : []),
      ...(meta?.tools || []).map((_, index) => ({kind:"tool", index})),
      {kind:"text", text:entry.content || ""},
    ];
    const sid = options?.sessionId || "";
    const html = parts.map(part => partHtml(part, meta?.tools, bodies, false, sid)).join("");
    const textForEnhance = parts.filter((p) => p?.kind === "text" && p.text).map((p) => p.text).join("\n\n") || entry.content || "";
    const sourceCtx = { agent: meta?.agent || options?.agent, model: meta?.model || options?.model };
    return `<div class="turn-assistant" data-role="assistant" data-src="log" data-idx="${index}">${html}${changeCards(withTrailFiles(meta?.tools, meta?.trailFiles, meta?.trailCwd), sourceCtx)}${msgActionsHtml({ meta: info, enhance: canOfferIrisEnhance(textForEnhance, parts) })}</div>`;
  }
  if (kind === "error" && entry.retryPrompt) {
    const cancelled = entry.content.startsWith("本轮已停止");
    const sourceCtx = { agent: entry.agent || options?.agent, model: entry.model || options?.model };
    const sid = options?.sessionId || "";
    if (cancelled) {
      const parts = entry.parts?.length ? entry.parts : (entry.partial ? [{ kind: "text", text: entry.partial }] : []);
      const html = parts.map(part => partHtml(part, entry.finishedTools || [], bodies, false, sid)).join("");
      const cards = changeCards(withTrailFiles(entry.finishedTools?.filter(Boolean), entry.trailFiles, entry.trailCwd), sourceCtx);
      const textForEnhance = parts.filter(p => p?.kind === "text" && p.text).map(p => p.text).join("\n\n") || entry.partial || "";
      return `<div class="turn-assistant turn-paused" data-role="assistant" data-src="log" data-idx="${index}">${html}${cards}${msgActionsHtml({ enhance: canOfferIrisEnhance(textForEnhance, parts) })}<div class="turn-paused-hint">已暂停</div></div>`;
    }
    const toolCards = changeCards(withTrailFiles(entry.finishedTools?.filter(Boolean), entry.trailFiles, entry.trailCwd), sourceCtx);
    const partial = entry.parts?.length ? '<div class="herdr-partial">' + entry.parts.map(part => partHtml(part, entry.finishedTools, bodies, false, sid)).join("") + '</div>' : entry.partial ? `<details class="herdr-partial"><summary>查看未完成的回复</summary><pre>${escapeHtml(entry.partial)}</pre></details>` : "";
    return `<div class="msg-error${partial || toolCards ? " herdr-has-partial" : ""}" role="alert">
      <span>${escapeHtml(entry.content)}</span><button type="button" data-msg-retry>重试</button>
      ${partial}${toolCards}
    </div>`;
  }
  const iconCls = kind === "error" ? "is-err" : kind === "connected" ? "is-think" : "is-tool";
  return `
    <details class="step-details" ${kind === "error" ? "open" : ""}>
      <summary class="step-summary">
        <span class="step-summary-left">
          <span class="step-icon ${iconCls}">${kind === "error" ? "!" : "·"}</span>
          <span class="step-label">${escapeHtml(entry.content)}</span>
        </span>
        <span class="tag">${escapeHtml(entry.kind)}</span>
      </summary>
    </details>
  `;
}

function formatCostUsd(cost) {
  const n = Number(cost);
  return Number.isFinite(n) && n > 0 ? `$${n.toFixed(4)}` : "$0";
}
