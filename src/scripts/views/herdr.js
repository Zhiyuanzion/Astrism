import { initAgentWorkspace } from "./agent-workspace.js";
import { getService } from "../plugins/services.js";
import { bundled as BUNDLED_PLUGINS } from "../../plugins/registry.js";
import {
  BUILTIN_AGENT_KEYS,
  agentAvatarUrl,
  agentCatalogPreloadKeys,
  agentDispatchKey,
  agentMatchesMagpieProvider,
  agentShortName,
  agentSupportsSteer,
} from "../../plugins/agents/shared.js";
import {
  chatDisplay,
  isSendKey,
  paintAccess as renderAccess,
  getAgentCapabilities,
  agentPermissionFor,
  agentServiceKey,
} from "../chat-display.js";

const BUILTIN_AGENT_PLUGIN_SET = new Set(BUILTIN_AGENT_KEYS);
import { api } from "../api.js";
import { extractDisplayMath, renderInlineMath } from "../latex-math.js";
import { openProjectFiles, mergeTurnChange, updateTurnChanges } from "./project-files.js";
import { createAttachments, mountMessageFiles, mountEditFiles, parseUserAttachments, stageFiles, NEW_FILES } from "./attachments.js";
import { installHerdrControls } from "./herdr-controls.js";
import { createLibrary, folderId } from "./chat-library.js";
import { installLibrary } from "./library-actions.js";
import { sessionSources } from "./library-search.js";
import { icon, libraryGroups, renderChat } from "./library-groups.js";
import { changeCards, changeRelativePath, extractTurnChanges, getChangeRecordForCard, installChangeReviewHandlers, prepareChangeButtons } from "./herdr-changes.js";
import { installSwarmPanel, nativeRun, groupRun } from "./swarm-panel.js";
import { closeLumenPopover, openSessionLumenPopover } from "./lumen-popovers.js";
import { renderProjectHub } from "./project-hub.js";
import { hiveBusy, hiveProgress, renderHive, startAutonomousHive, swarmCalls, swarmResult } from "./hive.js";
import {
  escapeHtml,
  formatTime,
  notifyStore,
  DEFAULT_CHIEF_AVATAR,
  store,
  subscribeStore,
} from "../store.js";
import {
  createContextMenuController,
  showAlertDialog,
  showConfirmDialog,
} from "../ui-utils.js";
import { matchAgentGijinka } from "./gijinka-card.js";
import { mountApprovals } from "./approvals.js";
import { mountPopoverSelect } from "../popover-select.js";
import {
  openNewSwarmModal,
  openProfileModal,
  renderChiefWorkspace,
  renderSwarmWorkspace,
} from "./orchestrator.js";

const TEMP_CHAT_FOLDER_ID = "__temp__";

const NEW_CHAT_ICON = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><path d="M12 20h9"/><path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4Z"/></svg>`;

const NAV_ITEMS = [
  { id: "new_chat", label: "新建对话", icon: NEW_CHAT_ICON },
  { id: "temp_chat", label: "临时聊天", icon: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/></svg>` },
];

export function agentDisplayName(agentType, catalog = []) {
  return agentShortName(agentType, catalog);
}

export function agentSvg(agentType, customIconMap = null) {
  const customUrl = customIconMap?.get(agentType);
  const avatar = agentAvatarUrl(agentType);
  if (avatar) {
    const label = agentShortName(agentType);
    return `<img class="agent-avatar-img" src="${avatar}" alt="${escapeHtml(label)}" />`;
  }
  if (customUrl) {
    return `<img class="agent-custom-icon" src="${escapeHtml(customUrl)}" alt="" />`;
  }
  const key = String(agentType || "").toLowerCase();
  return `<svg width="16" height="16" viewBox="0 0 24 24"><rect x="2" y="2" width="20" height="20" rx="5" fill="#475569"/><text x="12" y="16" text-anchor="middle" fill="#fff" font-size="10" font-family="monospace">${escapeHtml((key[0] || "A").toUpperCase())}</text></svg>`;
}

const SHELL_AGENT_KEYS = new Set([
  "pwsh",
  "powershell",
  "cmd",
  "cmd.exe",
  "bash",
  "bash.exe",
  "zsh",
  "sh",
  "fish",
  "nu",
  "nushell",
  "shell",
]);

/// True for plain shell panes (no agent); the sidebar hides them.
export function isShellSession(session) {
  return SHELL_AGENT_KEYS.has(String(session?.agent || "").trim().toLowerCase());
}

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

function normalizeLocalLinkPath(rawTarget) {
  const raw = String(rawTarget || "").trim();
  if (!raw || /^(?:javascript|vbscript|data|blob|mailto):/i.test(raw)) return "";
  let clean = raw;
  if (/^file:\/\/\//i.test(clean)) {
    clean = clean.replace(/^file:\/\/\//i, "");
    try { clean = decodeURIComponent(clean); } catch { /* keep raw */ }
  } else if (/^file:\/\//i.test(clean)) {
    clean = clean.replace(/^file:\/\//i, "");
    try { clean = decodeURIComponent(clean); } catch { /* keep raw */ }
  }
  const hashIdx = clean.indexOf("#");
  if (hashIdx > 0) clean = clean.slice(0, hashIdx);
  if (/^[a-zA-Z]:[\\/]/.test(clean) || /^\.{1,2}[\\/]/.test(clean) || /^[^:\s\\/](?:[^\s]*)[\\/][^\s]+$/.test(clean)) {
    return clean;
  }
  return "";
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
  s = s.replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, (full, label, target) => {
    if (/^https?:\/\//i.test(target)) return full;
    const localPath = normalizeLocalLinkPath(target);
    if (!localPath) return full;
    return `<button type="button" class="md-local-link" data-local-path="${localPath}" title="${localPath}">${label}</button>`;
  });
  s = s.replace(/\*\*([^*\n]+)\*\*/g, "<strong>$1</strong>");
  s = s.replace(/~~([^~\n]+)~~/g, "<del>$1</del>");
  s = s.replace(/(^|[^\w*])\*([^*\n]+)\*([^\w*]|$)/g, "$1<em>$2</em>$3");

  return s.replace(/\u0001SPAN_(\d+)\u0001/g, (_, idx) => protectedSpans[Number(idx)] || "");
}

export function renderSafeMarkdown(raw) {
  const normalized = String(raw ?? "").replace(/\r\n/g, "\n");
  const { text: withoutDisplayMath, blocks: mathBlocks } = extractDisplayMath(normalized);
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

function timelineFragment(html, bodies) {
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

function groupToolSteps(root, dirty) {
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

function updateToolGroupSummary(group) {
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
function groupCommand(command, dirty) {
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

function updateCommandSummary(group) {
  const list = group.lastElementChild;
  const total = list.childElementCount;
  const running = list.querySelectorAll(".tl-command.is-running").length;
  const failed = list.querySelectorAll(".tl-command.is-err").length;
  const label = running ? `${total} 条命令 · ${running} 条运行中` : `运行了 ${total} 条命令`;
  group.querySelector(".tl-group-count").textContent = label + (failed ? ` · ${failed} 条失败` : "");
  group.classList.toggle("has-error", failed > 0);
  group.classList.toggle("has-running", running > 0);
}

function showTimelineBody(node) {
  const render = deferredBodies.get(node);
  if (!render) return;
  node.insertAdjacentHTML("beforeend", render());
  deferredBodies.delete(node);
}

function toolLabelByName(name) {
  const raw = String(name || "tool");
  return TOOL_NAME_LABELS[raw.toLowerCase()] || raw;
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
function assistantContent(raw, streaming = false) {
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

function assistantHtml(raw, streaming = false, sessionId = "") {
  const {text, entries} = assistantContent(raw, streaming);
  const iris = getService("iris");
  const html = iris?.isChatEnabled?.() && iris.hasMarkup?.(text)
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

function hydrateIris(container, options = {}) {
  const iris = getService("iris");
  if (!container?.querySelector?.(".iris-root, .iris-boost-shell, .iris-boost-fallback")) return;
  if (!iris) return;
  try {
    iris.hydrate(container, options);
  } catch (error) {
    console.warn("iris hydrate failed:", error);
  }
}

function turnText(turn) {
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

function isSkillCommandText(rawText) {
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

export function renderUserMessageHtml(rawText, { editable = false, srcIdx = null, afterSkillCommand = false } = {}) {
  const text = String(rawText ?? "");
  if (!text) return "";
  const srcAttrs = srcIdx !== null && srcIdx !== undefined ? ` data-src="log" data-idx="${srcIdx}"` : "";
  if (isCompactSummaryText(text)) {
    return renderCompactFoldHtml(text, srcAttrs);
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

function renderTurnHtml(turn, bodies, editable, options = {}) {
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
  inner.push(changeCards(completed));
  const timestamp = turn.timestamp ? formatTime(Date.parse(turn.timestamp) || Date.now()) : "";
  if (blocks.some((b) => b.block_type === "text" && b.text)) {
    const joined = blocks.filter((b) => b.block_type === "text" && b.text).map((b) => b.text).join("\n\n");
    inner.push(msgActionsHtml({ meta: timestamp, enhance: canOfferIrisEnhance(joined) }));
  }
  return `<div class="turn-assistant" data-role="assistant">${inner.join("")}</div>`;
}

const TOOL_NAME_LABELS = {
  read: "读取",
  apply_patch: "修改文件",
  write: "写入",
  edit: "编辑",
  bash: "命令",
  shell: "命令",
  exec_command: "命令",
  shell_command: "命令",
  find: "查找",
  herdr_delegate: "委派",
};

function safeParseJson(text) {
  try {
    return JSON.parse(text);
  } catch {
    return null;
  }
}

const TODO_ICON_DONE = '<svg class="tp-icon is-done" width="16" height="16" viewBox="0 0 20 20" fill="none" aria-hidden="true"><circle cx="10" cy="10" r="8" stroke="currentColor" stroke-width="1.5"/><path d="M6.8 10.2l2.2 2.2 4.4-4.6" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>';
const TODO_ICON_ACTIVE = '<span class="tp-icon is-doing tp-spinner" aria-hidden="true"></span>';
const TODO_ICON_PENDING = '<svg class="tp-icon is-pending" width="16" height="16" viewBox="0 0 20 20" fill="none" aria-hidden="true"><circle cx="10" cy="10" r="8" stroke="currentColor" stroke-width="1.4" opacity="0.55"/></svg>';
const TODO_ICON_FAILED = '<svg class="tp-icon is-failed" width="16" height="16" viewBox="0 0 20 20" fill="none" aria-hidden="true"><circle cx="10" cy="10" r="8" stroke="currentColor" stroke-width="1.5"/><path d="M7.3 7.3l5.4 5.4M12.7 7.3l-5.4 5.4" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/></svg>';

function normalizeTodoRows(steps) {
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

function extractPlanSteps(name, args) {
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

function partHtml(part, tools, bodies, streaming = false, sessionId = "") {
  if (part.kind === "text") return `<div class="md-body">${assistantHtml(part.text, streaming, sessionId)}</div>`;
  if (part.kind === "ui_widget") return renderUiWidgetPart(part, streaming, sessionId);
  if (part.kind === "steer") return `<div class="turn-user"><div class="turn-user-body">${escapeHtml(part.text)}</div></div>`;
  if (part.kind === "plan") return todoHtml(part.steps);
  const node = part.kind === "tool" ? renderToolStep(tools[part.index], bodies) : tlThinkingNodeHtml(part.text, bodies);
  return `<div class="tl-timeline">${node}</div>`;
}

function finishParts(entry, reply, meta) {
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

function messageIcon(icon) {
  return `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${messageIcons[icon]}</svg>`;
}

function messageButton(action, label, icon, extra = "") {
  return `<button type="button" class="msg-action-btn ${extra}" data-${action} title="${label}" aria-label="${label}">${messageIcon(icon)}</button>`;
}

function msgActionsHtml({ edit = false, meta = "", enhance = false } = {}) {
  return `<div class="msg-actions">${messageButton("msg-copy", "复制原文", "copy")}${
    edit ? messageButton("msg-edit", "编辑消息", "edit") : ""
  }${enhance ? messageButton("iris-enhance", "用 Iris 增强可视化", "iris") : ""}${meta ? `<span class="msg-meta">${escapeHtml(meta)}</span>` : ""}</div>`;
}

function renderChatEntryHtml(entry, index, bodies, editable, options = {}) {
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
    return `<div class="turn-assistant" data-role="assistant" data-src="log" data-idx="${index}">${html}${changeCards(meta?.tools)}${msgActionsHtml({ meta: info, enhance: canOfferIrisEnhance(textForEnhance, parts) })}</div>`;
  }
  if (kind === "error" && entry.retryPrompt) {
    const cancelled = entry.content.startsWith("本轮已停止");
    const toolCards = changeCards(entry.finishedTools?.filter(Boolean));
    const partial = entry.parts?.length ? '<div class="herdr-partial">' + entry.parts.map(part => partHtml(part, entry.finishedTools, bodies, false, options?.sessionId || "")).join("") + '</div>' : entry.partial ? `<details class="herdr-partial"><summary>查看未完成的回复</summary><pre>${escapeHtml(entry.partial)}</pre></details>` : "";
    return `<div class="msg-error${partial || toolCards ? " herdr-has-partial" : ""}${cancelled ? " herdr-cancelled" : ""}" role="${cancelled ? "status" : "alert"}">
      <span>${escapeHtml(entry.content)}</span><button type="button" data-msg-retry>${cancelled ? "重新发送" : "重试"}</button>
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

// pi model catalog (herdrAgentCatalog), cached per agent for the view lifetime.
// Cleared by refresh() so 刷新 refetches.
const AGENT_CATALOG_CACHE = new Map();
const THINKING_LABELS = { off: "无", minimal: "极简", low: "低", medium: "中", high: "高", xhigh: "极高", max: "Max", ultra: "Ultra", persistent: "持续" };

function shortModelName(id) {
  const s = String(id || "").trim();
  return s.split("/").filter(Boolean).pop() || s;
}

function formatSessionStamp(ms) {
  const n = Number(ms);
  if (!n || !Number.isFinite(n)) return "";
  const d = new Date(n);
  const p = (x) => String(x).padStart(2, "0");
  return `${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}

function formatCostUsd(cost) {
  const n = Number(cost);
  return Number.isFinite(n) && n > 0 ? `$${n.toFixed(4)}` : "$0";
}

function catalogKey(agent) {
  return agentDispatchKey(agent);
}

function catalogFor(agent) {
  return AGENT_CATALOG_CACHE.get(catalogKey(agent)) || null;
}

function isAgentCatalogLoaded(agent) {
  const cached = catalogFor(agent);
  return Boolean(cached) && cached.source !== "pending";
}

function catalogModelOptions(agent) {
  const cached = catalogFor(agent);
  const models = Array.isArray(cached?.models) ? cached.models : [];
  const out = models.map((m) => ({
    value: String(m.id),
    label: m.label || shortModelName(m.id),
    sub: m.sub || "",
  }));
  const configured = cached?.configuredModel;
  if (configured && !out.some((o) => o.value === configured)) {
    out.unshift({ value: configured, label: shortModelName(configured), sub: "配置默认" });
  }
  return out;
}

function agentDefaultModel(agent) {
  const cached = catalogFor(agent);
  if (!cached || cached.source === "pending") return { model: null, thinking: null };
  const configured = cached.configuredModel || null;
  if (!configured) return { model: null, thinking: null };
  return modelChoice(agent, configured, cached.configuredThinking);
}

async function loadAgentCatalog(agent) {
  const key = catalogKey(agent);
  const cached = AGENT_CATALOG_CACHE.get(key);
  if (cached && (cached.source === "pending" || (cached.source !== "error" && Array.isArray(cached.models) && cached.models.length > 0))) {
    return cached.request ?? cached;
  }
  // Both pickers must await the real request. Resolving a pending placeholder
  // immediately would keep remounting the picker and starve the IPC response.
  const pending = { models: [], thinkingEmbedded: false, source: "pending" };
  AGENT_CATALOG_CACHE.set(key, pending);
  pending.request = fetchAgentCatalog(key).then((catalog) => {
    if (AGENT_CATALOG_CACHE.get(key) === pending) {
      if (catalog.source === "error" || !Array.isArray(catalog.models) || catalog.models.length === 0) {
        AGENT_CATALOG_CACHE.delete(key);
      } else {
        AGENT_CATALOG_CACHE.set(key, catalog);
      }
    }
    return catalog;
  });
  return pending.request;
}

async function fetchAgentCatalog(key) {
  let data = { models: [], thinkingEmbedded: false, source: "none" };
  try {
    data = (await api.herdrAgentCatalog(key)) || data;
  } catch {
    data = { models: [], source: "error" };
  }
  return {
    models: Array.isArray(data.models) ? data.models.filter((m) => m?.id) : [],
    thinkingEmbedded: Boolean(data.thinking_embedded),
    configuredLabel: data.configured_label || "",
    warning: data.warning || "",
    configuredModel: data.configured_model || null,
    configuredThinking: data.configured_thinking || null,
    source: data.source === "pending" ? "none" : data.source || "none",
  };
}

function ensureAgentCatalog(agent) {
  return loadAgentCatalog(agent);
}

/// Thinking config for a model: embedded in the id (agy) → null levels;
/// Only advertise levels supported by the chosen model, falling back to the
/// agent plugin's declared levels when catalog metadata lacks per-model values.
function catalogThinkingFor(agent, modelId) {
  const cached = catalogFor(agent);
  const cap = getAgentCapabilities(agent);
  if (cached?.thinkingEmbedded || cap?.thinkingEmbedded) return { embedded: true, levels: [] };
  if (cached?.models?.length) {
    const model = cached.models.find((m) => m.id === modelId);
    if (model && Array.isArray(model.thinking)) {
      const levels = [...new Set(model.thinking.filter(Boolean).map(String))];
      return { embedded: false, levels };
    }
  }
  if (Array.isArray(cap?.thinkingLevels) && cap.thinkingLevels.length) {
    return { embedded: false, levels: [...new Set(cap.thinkingLevels.filter(Boolean).map(String))] };
  }
  return { embedded: false, levels: [] };
}

function modelChoice(agent, model, thinking) {
  const cap = getAgentCapabilities(agent);
  if (!model) {
    const defaults = agentDefaultModel(agent);
    if (!defaults.model && thinking) {
      const { embedded, levels } = catalogThinkingFor(agent, "");
      if (!embedded && levels.includes(thinking)) return { model: null, thinking };
    }
    return defaults;
  }
  const cached = catalogFor(agent);
  // Old transcripts may store only the model part of provider/model.
  const models = cached?.models || [];
  let entry = models.find((m) => m.id === model);
  if (!entry && catalogKey(agent) === "antigravity") {
    const matches = models.filter((m) => m.label?.toLowerCase() === model.toLowerCase());
    if (matches.length === 1) model = matches[0].id;
  }
  if (!entry && ["pi", "omp"].includes(catalogKey(agent))) {
    const matches = models.filter((m) => m.id.endsWith("/" + model));
    if (matches.length === 1) {
      entry = matches[0];
      model = entry.id;
    }
  }
  if (cached?.thinkingEmbedded || cap?.thinkingEmbedded) return { model, thinking: null };
  if (!entry) return { model, thinking: thinking || null };
  const levels = Array.isArray(entry.thinking) ? entry.thinking : (cap?.thinkingLevels || []);
  const selected = [thinking, entry.default_thinking].find((v) => v && levels.includes(v));
  return { model, thinking: selected || null };
}

const EMBEDDED_EFFORT_ORDER = ["off", "minimal", "low", "medium", "high", "xhigh", "max", "ultra"];
const EMBEDDED_EFFORT_DISPLAY = {
  off: "Off",
  minimal: "Minimal",
  low: "Low",
  medium: "Medium",
  high: "High",
  xhigh: "XHigh",
  max: "Max",
  ultra: "Ultra",
};

function parseEmbeddedEffortOption(option) {
  const rawLabel = String(option?.label || option?.value || "").trim();
  const parenMatch = rawLabel.match(/^(.*?)\s*\(([^()]+)\)\s*$/);
  if (parenMatch) {
    const baseLabel = parenMatch[1].trim() || rawLabel;
    const rawVariant = parenMatch[2].trim();
    const effortKey = rawVariant.toLowerCase();
    const isEffort = Object.prototype.hasOwnProperty.call(EMBEDDED_EFFORT_DISPLAY, effortKey);
    return {
      baseLabel,
      effortKey,
      effortLabel: isEffort ? EMBEDDED_EFFORT_DISPLAY[effortKey] : rawVariant,
      flyoutTitle: isEffort ? "Thinking effort" : "Variant",
      isEffort,
    };
  }
  const idMatch = String(option?.value || "").match(/^(.*?)-(off|minimal|low|medium|high|xhigh|max|ultra)$/i);
  if (idMatch) {
    const effortKey = idMatch[2].toLowerCase();
    return {
      baseLabel: rawLabel,
      effortKey,
      effortLabel: EMBEDDED_EFFORT_DISPLAY[effortKey] || idMatch[2],
      flyoutTitle: "Thinking effort",
      isEffort: true,
    };
  }
  return null;
}

function groupEmbeddedModelOptions(options) {
  const groups = [];
  const byBase = new Map();
  for (const opt of options) {
    const parsed = parseEmbeddedEffortOption(opt);
    if (!parsed) {
      groups.push({ grouped: false, option: opt });
      continue;
    }
    const key = parsed.baseLabel.toLowerCase();
    let grp = byBase.get(key);
    if (!grp) {
      grp = {
        grouped: true,
        baseLabel: parsed.baseLabel,
        sub: opt.sub || "",
        flyoutTitle: parsed.flyoutTitle,
        isEffort: parsed.isEffort,
        variants: [],
      };
      byBase.set(key, grp);
      groups.push(grp);
    }
    grp.variants.push({ ...opt, effortKey: parsed.effortKey, effortLabel: parsed.effortLabel });
  }
  return groups.map((g) => {
    if (!g.grouped) return g;
    if (g.variants.length <= 1) return { grouped: false, option: g.variants[0] };
    if (g.isEffort) {
      g.variants.sort((a, b) => {
        const ia = EMBEDDED_EFFORT_ORDER.indexOf(a.effortKey);
        const ib = EMBEDDED_EFFORT_ORDER.indexOf(b.effortKey);
        return (ia === -1 ? 99 : ia) - (ib === -1 ? 99 : ib);
      });
    }
    return g;
  });
}

function mountModelThinkingPopover(hostEl, { agent, options, currentModel, currentThinking, onChange }) {
  if (!hostEl) return;
  const cached = catalogFor(agent);
  const cap = getAgentCapabilities(agent);
  const isEmbedded = Boolean(cached?.thinkingEmbedded || cap?.thinkingEmbedded);
  hostEl.innerHTML = `
    <button type="button" class="model-picker-trigger popover-select-trigger is-compact" data-mtp-trigger aria-expanded="false">
      <span class="model-picker-label"></span><span class="mtp-level"></span>
      <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polyline points="6 9 12 15 18 9"/></svg>
    </button>
    <div class="model-popover mtp-menu is-hidden" data-mtp-menu>
      <div class="mtp-search">
        <svg width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" viewBox="0 0 24 24"><circle cx="10" cy="10" r="7"/><path d="m15 15 6 6"/></svg>
        <input type="search" placeholder="搜索模型或服务商" aria-label="搜索模型或服务商" autocomplete="off">
        <span data-mtp-count></span>
      </div>
      <div class="model-popover-list" data-mtp-models></div>
      <div data-mtp-think-section></div>
      <div class="mtp-flyout is-hidden" data-mtp-flyout role="menu" aria-label="Thinking effort"></div>
    </div>`;
  const trigger = hostEl.querySelector("[data-mtp-trigger]");
  trigger.disabled = !cached || cached.source === "pending";
  const menu = hostEl.querySelector("[data-mtp-menu]");
  const search = menu.querySelector("input");
  const list = menu.querySelector("[data-mtp-models]");
  const levelsHost = menu.querySelector("[data-mtp-think-section]");
  const flyout = menu.querySelector("[data-mtp-flyout]");
  let groupedEntries = [];
  let flyoutCloseTimer = null;

  const hideFlyout = () => {
    clearTimeout(flyoutCloseTimer);
    flyout.classList.add("is-hidden");
    flyout.innerHTML = "";
    list.querySelectorAll(".model-option-btn.is-flyout-open").forEach((el) => el.classList.remove("is-flyout-open"));
  };

  const openFlyoutFor = (groupIdx, rowEl) => {
    clearTimeout(flyoutCloseTimer);
    const entry = groupedEntries[groupIdx];
    if (!entry?.grouped) return hideFlyout();
    list.querySelectorAll(".model-option-btn.is-flyout-open").forEach((el) => el.classList.remove("is-flyout-open"));
    rowEl.classList.add("is-flyout-open");
    flyout.innerHTML = `
      <div class="mtp-flyout-head">${escapeHtml(entry.flyoutTitle || "Thinking effort")}</div>
      <div class="mtp-flyout-list">${entry.variants
        .map((v) => {
          const active = v.value === currentModel;
          return `<button type="button" class="mtp-flyout-opt${active ? " is-active" : ""}" role="menuitemradio" aria-checked="${active}" data-mtp-model-val="${escapeHtml(v.value)}" title="${escapeHtml(v.value)}">
            <span>${escapeHtml(v.effortLabel)}</span>
            ${active ? messageIcon("done") : ""}
          </button>`;
        })
        .join("")}</div>`;
    flyout.classList.remove("is-hidden");
    // Position vertically aligned with the hovered row, flipping left if right space is tight.
    const menuRect = menu.getBoundingClientRect();
    const rowRect = rowEl.getBoundingClientRect();
    const flyW = flyout.offsetWidth || 164;
    const flipLeft = menuRect.right + flyW + 14 > window.innerWidth;
    flyout.classList.toggle("is-left", flipLeft);
    const rawTop = rowRect.top - menuRect.top - 6;
    const maxTop = Math.max(6, menu.clientHeight - flyout.offsetHeight - 6);
    flyout.style.top = `${Math.max(6, Math.min(rawTop, maxTop))}px`;
  };

  const paintSelection = () => {
    const selected = options.find((o) => o.value === currentModel);
    const parsedSelected = isEmbedded && selected ? parseEmbeddedEffortOption(selected) : null;
    const { levels } = catalogThinkingFor(agent, currentModel);
    const nativeDefault = cached?.models.find((m) => m.id === currentModel)?.default_thinking;
    trigger.title = currentModel || "使用 Agent 默认模型";
    if (parsedSelected) {
      trigger.querySelector(".model-picker-label").textContent = parsedSelected.baseLabel;
      trigger.querySelector(".mtp-level").textContent = parsedSelected.effortLabel;
    } else {
      trigger.querySelector(".model-picker-label").textContent = selected?.label || currentModel || cached?.configuredLabel ||
        (trigger.disabled ? "读取模型中…" : cached?.source === "error" ? "模型读取失败" : "默认模型");
      trigger.querySelector(".mtp-level").textContent = levels.length ? THINKING_LABELS[currentThinking] || currentThinking || "默认" : "";
    }
    levelsHost.hidden = !levels.length;
    levelsHost.innerHTML = levels.length ? `<span>思考强度</span><div class="mtp-levels">${
      (levels.includes(nativeDefault) ? levels : ["", ...levels]).map((value) => `<button type="button" data-mtp-think-val="${escapeHtml(value)}"
        aria-pressed="${value === (currentThinking || "")}" title="${escapeHtml(value || "跟随模型")}">${
          escapeHtml(THINKING_LABELS[value] || value || "默认")}</button>`).join("")
    }</div>` : "";
  };
  const paintModels = () => {
    hideFlyout();
    const query = search.value.trim().toLowerCase().split(/\s+/).filter(Boolean);
    const matches = options.filter((o) => {
      const haystack = `${o.label} ${o.value} ${o.sub}`.toLowerCase();
      return query.every((token) => haystack.includes(token));
    });
    const message = !options.length && cached?.warning ? cached.warning : cached?.source === "error" ? "读取模型失败，请刷新重试" :
      !options.length ? "使用 Agent 默认模型" : "没有找到匹配的模型";

    if (isEmbedded && matches.length) {
      groupedEntries = groupEmbeddedModelOptions(matches);
      menu.querySelector("[data-mtp-count]").textContent = String(groupedEntries.length);
      list.innerHTML = groupedEntries
        .map((entry, idx) => {
          if (!entry.grouped) {
            const o = entry.option;
            const active = o.value === currentModel;
            const label = shortModelName(o.label);
            return `<button type="button" class="model-option-btn ${active ? "is-active" : ""}" aria-pressed="${active}"
              title="${escapeHtml(o.value)}" data-mtp-model-val="${escapeHtml(o.value)}">
              <span class="mtp-name">${escapeHtml(label)}<small>${escapeHtml(o.sub)}</small></span>
              ${o.value === cached?.configuredModel ? '<span class="mtp-default">默认</span>' : ""}
              ${active ? messageIcon("done") : ""}
            </button>`;
          }
          const activeVariant = entry.variants.find((v) => v.value === currentModel);
          const defaultVariant =
            activeVariant ||
            entry.variants.find((v) => v.value === cached?.configuredModel) ||
            entry.variants.find((v) => v.effortKey === "medium") ||
            entry.variants[0];
          const active = Boolean(activeVariant);
          return `<button type="button" class="model-option-btn is-group ${active ? "is-active" : ""}" aria-pressed="${active}" aria-haspopup="menu"
            title="${escapeHtml(defaultVariant.value)}" data-mtp-group-idx="${idx}" data-mtp-model-val="${escapeHtml(defaultVariant.value)}">
            <span class="mtp-group-main">
              <span class="mtp-group-title">${escapeHtml(entry.baseLabel)}</span>
              <span class="mtp-group-effort">${escapeHtml(defaultVariant.effortLabel)}</span>
            </span>
            ${active ? messageIcon("done") : ""}
            <span class="mtp-group-chevron" aria-hidden="true">›</span>
          </button>`;
        })
        .join("");
    } else {
      groupedEntries = [];
      menu.querySelector("[data-mtp-count]").textContent = String(matches.length);
      list.innerHTML = matches.map((o) => {
        const active = o.value === currentModel;
        const label = shortModelName(o.label);
        const path = o.value.endsWith("/" + label) ? o.value.slice(0, -label.length - 1) : "";
        const context = o.sub.split(" · ").slice(1).join(" · ");
        const sub = path ? [path, context].filter(Boolean).join(" · ") : o.sub;
        return `<button type="button" class="model-option-btn ${active ? "is-active" : ""}" aria-pressed="${active}"
            title="${escapeHtml(o.value)}" data-mtp-model-val="${escapeHtml(o.value)}">
            <span class="mtp-name">${escapeHtml(label)}<small>${escapeHtml(sub)}</small></span>
            ${o.value === cached?.configuredModel ? '<span class="mtp-default">默认</span>' : ""}
            ${active ? messageIcon("done") : ""}
          </button>`;
      }).join("") || `<div class="account-note">${escapeHtml(message)}</div>`;
    }
    if (options.length && cached?.warning) list.insertAdjacentHTML("afterbegin", `<div class="account-note">${escapeHtml(cached.warning)}</div>`);
    list.scrollTop = 0;
  };
  const close = () => {
    hideFlyout();
    menu.classList.add("is-hidden");
    trigger.setAttribute("aria-expanded", "false");
  };
  paintSelection();
  trigger.addEventListener("click", (event) => {
    event.stopPropagation();
    if (!menu.classList.contains("is-hidden")) return close();
    for (const p of document.querySelectorAll(".model-popover, .telemetry-popover")) p.classList.add("is-hidden");
    menu.classList.remove("is-hidden");
    trigger.setAttribute("aria-expanded", "true");
    search.value = "";
    paintModels();
    search.focus({ preventScroll: true });
    const active = list.querySelector(".is-active");
    if (active) list.scrollTop = active.offsetTop - (list.clientHeight - active.offsetHeight) / 2;
  });
  search.addEventListener("input", paintModels);
  list.addEventListener("mouseover", (e) => {
    const groupBtn = e.target.closest("[data-mtp-group-idx]");
    if (groupBtn) {
      openFlyoutFor(Number(groupBtn.dataset.mtpGroupIdx), groupBtn);
    } else if (e.target.closest(".model-option-btn")) {
      hideFlyout();
    }
  });
  list.addEventListener("mouseleave", () => {
    flyoutCloseTimer = setTimeout(() => {
      if (!flyout.matches(":hover")) hideFlyout();
    }, 140);
  });
  flyout.addEventListener("mouseenter", () => clearTimeout(flyoutCloseTimer));
  flyout.addEventListener("mouseleave", () => {
    flyoutCloseTimer = setTimeout(() => {
      if (!list.matches(":hover")) hideFlyout();
    }, 140);
  });
  menu.addEventListener("keydown", (e) => {
    if (e.isComposing) return;
    if (e.key === "Escape") {
      e.preventDefault();
      close();
      trigger.focus();
    } else if (e.key === "ArrowRight") {
      const groupBtn = e.target.closest?.("[data-mtp-group-idx]");
      if (groupBtn) {
        e.preventDefault();
        openFlyoutFor(Number(groupBtn.dataset.mtpGroupIdx), groupBtn);
        flyout.querySelector("button")?.focus();
      }
    } else if (e.key === "ArrowLeft" && e.target.closest?.("[data-mtp-flyout]")) {
      e.preventDefault();
      const openBtn = list.querySelector(".model-option-btn.is-flyout-open");
      hideFlyout();
      openBtn?.focus();
    } else if (e.key === "Enter" && e.target === search) {
      e.preventDefault();
      (search.value.trim() ? list.querySelector("button") : list.querySelector(".is-active"))?.click();
    } else if (["ArrowUp", "ArrowDown"].includes(e.key)) {
      e.preventDefault();
      const next = e.key === "ArrowDown";
      if (e.target === search) (next ? list.firstElementChild : list.lastElementChild)?.focus();
      else (next ? e.target.nextElementSibling : e.target.previousElementSibling)?.focus();
    }
  });
  menu.addEventListener("click", (e) => {
    e.stopPropagation();
    const flyoutOpt = e.target.closest("[data-mtp-flyout] [data-mtp-model-val]");
    if (flyoutOpt) {
      currentModel = flyoutOpt.dataset.mtpModelVal;
      currentThinking = null;
      paintSelection();
      close();
      trigger.focus({ preventScroll: true });
      onChange(currentModel, currentThinking);
      return;
    }
    const groupBtn = e.target.closest("[data-mtp-group-idx]");
    if (groupBtn) {
      const idx = Number(groupBtn.dataset.mtpGroupIdx);
      const entry = groupedEntries[idx];
      const alreadyActive = entry?.variants?.some((v) => v.value === currentModel);
      if (alreadyActive || !flyout.classList.contains("is-hidden")) {
        openFlyoutFor(idx, groupBtn);
        return;
      }
      currentModel = groupBtn.dataset.mtpModelVal;
      currentThinking = null;
      paintSelection();
      close();
      trigger.focus({ preventScroll: true });
      onChange(currentModel, currentThinking);
      return;
    }
    const modelBtn = e.target.closest("[data-mtp-model-val]");
    const thinkBtn = e.target.closest("[data-mtp-think-val]");
    if (!modelBtn && !thinkBtn) return;
    if (modelBtn && modelBtn.dataset.mtpModelVal !== currentModel) {
      currentModel = modelBtn.dataset.mtpModelVal;
      const defaults = agentDefaultModel(agent);
      currentThinking = currentModel === defaults.model ? defaults.thinking : modelChoice(agent, currentModel, null).thinking;
    }
    if (thinkBtn) currentThinking = thinkBtn.dataset.mtpThinkVal || null;
    paintSelection();
    close();
    trigger.focus({ preventScroll: true });
    onChange(currentModel, currentThinking);
  });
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
          <div class="hub-chief-avatar-wrap" id="hub-chief-avatar-wrap">
            <img id="hub-chief-avatar" src="${DEFAULT_CHIEF_AVATAR}" alt="" />
            <span class="hub-chief-pulse"></span>
          </div>
          <div class="hub-chief-meta">
            <div class="hub-chief-name-row">
              <strong id="hub-chief-name">Stella</strong>
              <span class="hub-chief-badge" id="hub-chief-status">就绪</span>
            </div>
            <div class="hub-chief-sub" id="hub-chief-sub">主 Bot · 记忆与 Galaxia</div>
          </div>
          <button class="icon-mini-btn hub-chief-edit-btn" id="hub-chief-edit-btn" type="button" title="修改名称与头像">✎</button>
        </div>

        <div class="swarm-sidebar-sec" id="hub-swarm-section">
          <div class="swarm-sidebar-head">
            <span>群聊</span>
            <button class="icon-mini-btn" id="btn-sidebar-new-swarm" type="button" title="新建群聊">+</button>
          </div>
          <div class="swarm-sidebar-list" id="hub-swarm-list"></div>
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

      <div class="harness-workspace">
      <div class="harness-main">
        <div class="harness-topbar">
          <div class="harness-breadcrumb">
            <strong id="herdr-active-title">未选择会话</strong>
            <span class="tag" id="herdr-active-agent" style="display:none;"></span>
            <span class="tag" id="herdr-ws-tag">STREAM: idle</span>
          </div>
          <span class="status-badge herdr-inline-status" id="herdr-status-badge"><span class="status-dot"></span>等待连接</span>
          <button class="btn btn-sm" id="herdr-refresh-btn" hidden aria-hidden="true">刷新</button>
          <button type="button" class="btn btn-sm lumen-topbar-capsule" id="lumen-session-btn" data-session-lumen hidden title="会话级 Lumen 状态" aria-haspopup="dialog" aria-expanded="false">
            <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="8"/><path d="m14.8 9.2-1.8 4.4-4.4 1.8 1.8-4.4Z"/></svg>
            <span>Lumen</span>
          </button>
          <button type="button" class="btn btn-sm" id="swarm-open" aria-controls="swarm-panel" aria-expanded="false">
            ${icon("members",15)} <span>Galaxia</span><small></small>
          </button>
          <button type="button" class="btn btn-sm" id="chief-starmap-open" hidden aria-expanded="false" title="打开 Stella 总星图">
            <span aria-hidden="true">✦</span>
            <span>总星图</span>
          </button>
          <button type="button" class="btn btn-sm" id="chief-drawer-open" hidden aria-expanded="false" title="展开/收起 Stella 面板">
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3" y="3" width="18" height="18" rx="2"/><line x1="15" y1="3" x2="15" y2="21"/></svg>
            <span>面板</span>
          </button>
        </div>
        <div class="herdr-log-box" id="herdr-chat-pane"></div>
        <div class="subpanel-scroll is-hidden" id="herdr-subpanel-pane"></div>

        <div class="harness-composer-wrap" id="herdr-composer-wrap">
          <section class="herdr-pinned-plan" id="herdr-pinned-plan" hidden aria-label="当前待办列表"></section>
          <div class="legacy-run-note" hidden>
            <span>这段 OMP 对话以 <code>run</code> 开头，续聊可能继续执行旧任务。</span>
            <button type="button" class="btn btn-sm" data-run-continue>保留上下文</button>
            <button type="button" class="btn btn-sm btn-primary" data-run-fresh>同目录新对话</button>
          </div>
          <div class="harness-composer-card">
            <div id="herdr-queue" hidden></div>
            <div class="herdr-prediction-ghost" id="herdr-prediction-ghost" hidden role="button" tabindex="-1" title="按 Tab 或点击采纳为草稿（不会自动发送）"></div>
            <textarea class="harness-textarea" id="herdr-prompt-input" rows="2" placeholder="发送消息..." disabled></textarea>
            <div class="harness-composer-foot" id="chat-composer-foot" data-fit="0">
              <div class="composer-foot-left">
                <div class="model-picker-wrap" id="chat-model-picker"></div>
                <select id="chat-permissions" hidden></select>
              </div>
              <div class="composer-foot-right">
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
      <div class="swarm-resizer" id="swarm-resizer" role="separator" aria-orientation="vertical" aria-label="调整 Galaxia 宽度" tabindex="0"></div>
      <aside id="swarm-panel" hidden aria-label="Galaxia 实时协作"></aside>
      </div>
    </div>
  `;

  let pendingApprovals = new Set();
  const setApprovalSession = mountApprovals(container,ids => {
    pendingApprovals = ids;
    scheduleSidebar();
  });
  const statusBadge = container.querySelector("#herdr-status-badge");
  const offlineBanner = container.querySelector("#herdr-offline-banner");
  const offlineMsg = container.querySelector("#herdr-offline-msg");
  const navListEl = container.querySelector("#harness-nav-list");
  const chiefCardEl = container.querySelector("#hub-chief-card");
  const chiefAvatarWrapEl = container.querySelector("#hub-chief-avatar-wrap");
  const chiefAvatarEl = container.querySelector("#hub-chief-avatar");
  const chiefNameEl = container.querySelector("#hub-chief-name");
  const chiefStatusEl = container.querySelector("#hub-chief-status");
  const chiefSubEl = container.querySelector("#hub-chief-sub");
  const chiefEditBtn = container.querySelector("#hub-chief-edit-btn");
  const swarmListEl = container.querySelector("#hub-swarm-list");
  const newSwarmBtn = container.querySelector("#btn-sidebar-new-swarm");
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
  window.addEventListener("chat-display-saved", () => {
    for (const group of chatPaneEl.querySelectorAll(".tl-tool-group")) {
      group.open = chatDisplay.commands === "expanded";
    }
  });
  const subpanelPaneEl = container.querySelector("#herdr-subpanel-pane");
  const composerWrapEl = container.querySelector("#herdr-composer-wrap");
  const pinnedPlanEl = container.querySelector("#herdr-pinned-plan");
  let pinnedPlanCollapsed = false;
  let pinnedPlanSig = "";
  let pinnedPlanSid = "";
  let pinnedPlanHeadKind = "";
  let pinnedPlanDom = null;
  const ensurePinnedPlanDom = () => {
    if (pinnedPlanDom || !pinnedPlanEl) return pinnedPlanDom;
    pinnedPlanEl.innerHTML = `
      <div class="herdr-pinned-plan-head" role="button" tabindex="0" aria-expanded="${pinnedPlanCollapsed ? "false" : "true"}">
        <span class="tp-status" data-pinned-head-icon></span>
        <span class="herdr-pinned-plan-label">待办</span>
        <span class="herdr-pinned-plan-count" data-pinned-count></span>
        <span class="herdr-pinned-plan-current" data-pinned-current></span>
        <button type="button" class="herdr-pinned-plan-toggle" data-pinned-toggle>${pinnedPlanCollapsed ? "展开" : "收起"}</button>
      </div>
      <div class="herdr-pinned-plan-body"><section class="turn-plan" aria-label="任务步骤"><ul data-pinned-list></ul></section></div>
    `;
    pinnedPlanDom = {
      head: pinnedPlanEl.querySelector(".herdr-pinned-plan-head"),
      headIcon: pinnedPlanEl.querySelector("[data-pinned-head-icon]"),
      count: pinnedPlanEl.querySelector("[data-pinned-count]"),
      current: pinnedPlanEl.querySelector("[data-pinned-current]"),
      toggle: pinnedPlanEl.querySelector("[data-pinned-toggle]"),
      list: pinnedPlanEl.querySelector("[data-pinned-list]"),
    };
    return pinnedPlanDom;
  };
  const togglePinnedPlan = () => {
    pinnedPlanCollapsed = !pinnedPlanCollapsed;
    pinnedPlanEl.classList.toggle("is-collapsed", pinnedPlanCollapsed);
    const dom = ensurePinnedPlanDom();
    dom?.head?.setAttribute("aria-expanded", pinnedPlanCollapsed ? "false" : "true");
    if (dom?.toggle) dom.toggle.textContent = pinnedPlanCollapsed ? "展开" : "收起";
  };
  pinnedPlanEl?.addEventListener("click", (e) => {
    if (e.target.closest(".herdr-pinned-plan-head")) togglePinnedPlan();
  });
  pinnedPlanEl?.addEventListener("keydown", (e) => {
    if ((e.key === "Enter" || e.key === " ") && e.target.closest(".herdr-pinned-plan-head")) {
      e.preventDefault();
      togglePinnedPlan();
    }
  });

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
    for (let i = (rows?.length || 0) - 1; i >= 0; i--) {
      const r = rows[i];
      if (r?.entry) {
        const steps = latestPlanFromEntry(r.entry);
        if (steps) return steps;
      }
      if (r?.turn?.role === "assistant" && Array.isArray(r.turn.blocks)) {
        for (let j = r.turn.blocks.length - 1; j >= 0; j--) {
          const b = r.turn.blocks[j];
          if (b?.block_type === "tool_use" && !b.is_error) {
            const steps = extractPlanSteps(b.tool_name, b.input_preview);
            if (steps) return steps;
          }
        }
      }
    }
    return null;
  }

  function paintPinnedPlan(steps, sid = store.herdr.selectedSessionId) {
    if (!pinnedPlanEl) return;
    const rows = normalizeTodoRows(steps);
    if (!rows.length || activeSubView !== "chat") {
      if (!pinnedPlanEl.hidden || pinnedPlanSig !== "") {
        pinnedPlanSig = "";
        pinnedPlanSid = sid || "";
        pinnedPlanEl.hidden = true;
      }
      return;
    }
    const sig = JSON.stringify(rows);
    pinnedPlanSid = sid || "";
    if (sig === pinnedPlanSig && !pinnedPlanEl.hidden) return;
    pinnedPlanSig = sig;
    const dom = ensurePinnedPlanDom();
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
    pinnedPlanEl.classList.toggle("is-collapsed", pinnedPlanCollapsed);
    dom.head.setAttribute("aria-expanded", pinnedPlanCollapsed ? "false" : "true");
    dom.toggle.textContent = pinnedPlanCollapsed ? "展开" : "收起";
    pinnedPlanEl.hidden = false;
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
    if (queues.has(sid) || controls.active(sid) || drafts.get(sid) || (sid === composerSid && promptInput.value)) return;
    const seq = (predictionReqSeq.get(sid) || 0) + 1;
    predictionReqSeq.set(sid, seq);
    const detail = (sid.startsWith("past:") ? detailsBySessionId : chatHistoryDetailBySessionId).get(sid);
    const recent = visibleMessages(sid, detail)
      .filter((m) => (m.role === "user" || m.role === "assistant") && m.text)
      .slice(-16)
      .map((m) => ({ role: m.role, content: String(m.text).slice(0, 4000) }));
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
  const transcriptRefreshing = new Set();
  const chatHistoryDetailBySessionId = new Map();
  const chatHistoryLoaded = new Set();
  let historySessions = [];
  let swarm;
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
    swarm?.sync();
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
  let loadingDetailId = null;
  let chatPickerSig = "";
  // Local choices are independent of the snapshots returned by background polls.
  const composerChoices = new Map();

  // Keep unsent text in this view only. The same textarea serves live terminals,
  // managed chats and history, so a hidden/background selection is not its owner.
  const drafts = new Map();
  const attachments = createAttachments(container);
  const sendingTerminals = new Set();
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
    for (const room of store.nexus.swarm_rooms || []) {
      for (const m of room.members || []) {
        if (m.agent_session_id) groupSessions.add(catalogKey(m.agent_type)+":"+m.agent_session_id);
      }
    }
    for (const h of historySessions) {
      const sid="past:"+h.id;
      if (inUse(sid) || !groupSessions.has(conversationKey(h,sid))) add(h,sid);
    }
    for (const s of store.herdr.agentSessions) if (!memberIds.has(conversationKey(s, s.id))) add(s, s.id);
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
      r.busy = controls.active(sid) || r.waiting || swarmCalls(store.nexus.swarm_rooms,sid).some(hiveBusy);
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
    return modelChoice(session.agent, choice.model, choice.thinking);
  }
  function deckSelection(agent) {
    return modelChoice(agent, selectedDeckModelByAgent.get(agent), selectedDeckThinkingByAgent.get(agent));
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

  let pluginHostActive = BUILTIN_AGENT_KEYS.some((k) => Boolean(getService("agent:" + k)));

  function isAgentPluginDisabled(agentType) {
    if (!pluginHostActive) return false;
    const key = agentServiceKey(agentType);
    return BUILTIN_AGENT_PLUGIN_SET.has(key) && !getService("agent:" + key);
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
        magpieConnected,
        enabled: true,
        liveGroup,
      });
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
  function quoteReference(text) {
    const box = activeSubView === "new_chat" ? subpanelPaneEl.querySelector("#new-chat-prompt") :
      activeSubView.startsWith("swarm:") ? subpanelPaneEl.querySelector("#swarm-input") :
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
    addFolder:() => openAddFolderModal(),currentPath:selectedLocalProject,controls,expand:expandGroups,
    settings:() => hooks.openSettings?.(),effort:chooseEffort,fork:forkConversation,
    reference:{read:readReference,quote:quoteReference,openNew:openParallel},
  });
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

  const isSwarmPluginActive = () => Boolean(getService("galaxia"));
  const canShowSwarmTopbar = () => Boolean(getService("galaxia")?.showTopbarButton?.());
  const canUseSwarmSlash = () => Boolean(getService("galaxia")?.enableSlashCommand?.());
  function syncLumenTopbarUi() {
    const lumenBtn = container.querySelector("#lumen-session-btn");
    if (!lumenBtn) return;
    const isChat = activeSubView === "chat";
    const hasSid = Boolean(store.herdr.selectedSessionId);
    lumenBtn.hidden = !isChat || !hasSid || !Boolean(getService("lumen"));
  }
  function syncSwarmPluginUi() {
    const isOrch = activeSubView === "chief" || activeSubView.startsWith("swarm:");
    const isProjectHub = activeSubView.startsWith("project:");
    const swarmOpenBtn = container.querySelector("#swarm-open");
    if (swarmOpenBtn) swarmOpenBtn.hidden = isOrch || isProjectHub || !canShowSwarmTopbar();
    syncLumenTopbarUi();
    if (isOrch || isProjectHub || !isSwarmPluginActive()) swarm?.close({ restore: false });
    else swarm?.sync();
  }

  let serviceSet="";
  const currentIrisSig = () => {
    const iris = getService("iris");
    return iris ? `${Boolean(iris.isChatEnabled?.())}|${iris.getTier?.() || "standard"}` : "off";
  };
  let irisStateSig = currentIrisSig();
  subscribeStore((topic) => {
    if (topic === "plugins" || topic === "plugin:galaxia") {
      syncSwarmPluginUi();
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
      } else if (activeSubView.startsWith("swarm:")) {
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
  const workspaceTools = initAgentWorkspace(agentPane, openProject, () => switchSubView("chat"));
  const workspaceButtons = container.querySelectorAll("[data-workspace]");
  for (const button of workspaceButtons) {
    button.onclick = () => switchSubView(button.dataset.workspace);
  }
  let workspaceProject;
  function switchSubView(viewName, explicitProject = "") {
    if (["trees", "hooks"].includes(viewName)) {
      if (explicitProject) workspaceProject = explicitProject;
      else if (!["trees", "hooks"].includes(activeSubView)) workspaceProject = selectedLocalProject();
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
    library.topState();
    const isChat = effectiveView === "chat";
    const isChief = effectiveView === "chief";
    const isProjectHub = effectiveView.startsWith("project:");
    const isOrch = isChief || effectiveView.startsWith("swarm:");
    chatPaneEl.classList.toggle("is-hidden", !isChat);
    composerWrapEl.classList.toggle("is-hidden", !isChat);
    subpanelPaneEl.classList.toggle("is-hidden", isChat);
    subpanelPaneEl.classList.toggle("is-orch-mode", isOrch || isProjectHub);
    chiefCardEl?.classList.toggle("is-active", isChief);
    if (!isProjectHub) {
      for (const el of sessionListEl.querySelectorAll(".folder-header.is-selected")) {
        el.classList.remove("is-selected");
        el.querySelector("[data-open-project]")?.removeAttribute("aria-current");
      }
    }
    const swarmOpenBtn = container.querySelector("#swarm-open");
    const chiefStarmapBtn = container.querySelector("#chief-starmap-open");
    const chiefDrawerBtn = container.querySelector("#chief-drawer-open");
    if (swarmOpenBtn) swarmOpenBtn.hidden = isOrch || isProjectHub || !canShowSwarmTopbar();
    if (chiefStarmapBtn) chiefStarmapBtn.hidden = !isChief;
    if (chiefDrawerBtn) chiefDrawerBtn.hidden = !isChief;
    syncLumenTopbarUi();
    if (isOrch || isProjectHub || !isSwarmPluginActive()) swarm?.close({ restore: false });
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
        activeTitleEl.textContent = store.nexus.chief_name || "Stella";
      } else if (effectiveView.startsWith("swarm:")) {
        for (const btn of navListEl.querySelectorAll(".harness-nav-item")) {
          btn.classList.remove("is-active");
        }
        const rid = effectiveView.slice(6);
        const rm = (store.nexus.swarm_rooms || []).find((r) => r.id === rid);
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
      if (!isOrch && !isProjectHub && isSwarmPluginActive()) swarm?.sync();
    } else {
      for (const btn of navListEl.querySelectorAll(".harness-nav-item")) {
        btn.classList.toggle("is-active", btn.dataset.subview === "chat");
      }
      renderConversation();
    }
  }

  function renderLiveConnections() {
    const groups = getUniqueLiveAgents(store.herdr.sessions.filter((s) => !isShellSession(s)));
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
            activeSubView === "chat" &&
            g.connections.some((c) => c.id === store.herdr.selectedSessionId)
              ? "is-selected"
              : "";
          const countBadge =
            g.connections.length > 1
              ? `<span class="live-conn-count">${g.connections.length}</span>`
              : "";
          return `
            <button class="live-conn-chip ${selected}" data-sid="${escapeHtml(primary.id)}" title="${escapeHtml(`${agentDisplayName(g.agent, agentsCatalog)} · ${g.connections.length} 个已连接会话`)}">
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

  function dispatchIrisPrompt(sid, prompt) {
    const targetSid = sid || composerSid || store.herdr.selectedSessionId;
    if (!targetSid || !prompt) return;
    const canSendNow = Boolean(sessionFor(targetSid)) && !controls.active(targetSid);
    if (canSendNow) {
      void sendChatMessage(targetSid, prompt);
    } else if (promptInput && !promptInput.disabled) {
      promptInput.value = prompt;
      drafts.set(composerSid || targetSid, prompt);
      promptInput.focus();
      controls.setNotice(composerSid || targetSid, "当前会话忙或只读，已将 Iris 交互内容填入输入框");
    }
  }

  function makeIrisHydrateOptions(sid) {
    return {
      sessionId: sid || "",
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
          dispatchIrisPrompt(info.sessionId || sid, msg);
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
    const list = Array.isArray(parts) ? [...parts] : [];
    const idx = widgetPart.id ? list.findIndex((p) => p.kind === "ui_widget" && p.id === widgetPart.id) : -1;
    if (idx >= 0) {
      const prev = list[idx];
      list[idx] = { ...widgetPart, rev: (prev.rev || 0) + 1 };
    } else {
      list.push(widgetPart);
    }
    return list;
  }

  const seenHiveBusy = new Map();
  function mergeHiveRoomsSnapshot(rooms) {
    if (!Array.isArray(rooms)) return;
    const priorHive = new Map((store.nexus.swarm_rooms || []).filter((r) => r.hive).map((r) => [r.id, r]));
    store.nexus.swarm_rooms = rooms.map((r) => {
      const old = priorHive.get(r.id);
      if (!old) return r;
      const oldTime = Number(old.updated_at_ms || 0);
      const nextTime = Number(r.updated_at_ms || 0);
      if (nextTime > oldTime) return r;
      return (old.messages || []).length > (r.messages || []).length ? old : r;
    });
  }

  function highlightActiveHiveFromUpdate() {
    for (const r of store.nexus.swarm_rooms || []) {
      if (!r?.hive) continue;
      seenHiveBusy.set(r.id, hiveBusy(r));
    }
    swarm?.sync();
  }

  function applyNexusSnapshot(next) {
    if (!next) return;
    store.nexus.chief_name = next.chief_name || "Stella";
    store.nexus.chief_avatar = next.chief_avatar || DEFAULT_CHIEF_AVATAR;
    store.nexus.brain_model = next.brain_model || store.nexus.brain_model || "agy-cli/gemini-4-hydrogen";
    store.nexus.brain_reasoning_effort = next.brain_reasoning_effort || null;
    store.nexus.brain_agent = next.brain_agent || "antigravity";
    store.nexus.brain_connection_id = next.brain_connection_id || null;
    store.nexus.messages = Array.isArray(next.messages) ? next.messages : [];
    store.nexus.missions = Array.isArray(next.missions) ? next.missions : [];
    store.nexus.memories = Array.isArray(next.memories) ? next.memories : [];
    store.nexus.schedules = Array.isArray(next.schedules) ? next.schedules : [];
    mergeHiveRoomsSnapshot(Array.isArray(next.swarm_rooms) ? next.swarm_rooms : []);
    for (const r of store.nexus.swarm_rooms) {
      const map = store.nexus.swarmStreaming?.[r.id];
      if (!map) continue;
      for (const key of Object.keys(map)) {
        const stillWorking = (r.members || []).some(
          (m) => m.agent_type === key && m.status === "working"
        );
        if (!stillWorking) delete map[key];
      }
    }
    if (next.docs) store.nexus.docs = next.docs;
    store.nexus.online = true;
    store.nexus.error = "";
    swarm?.sync();
  }

  function renderOrchestratorSidebar() {
    if (!chiefCardEl || !swarmListEl) return;
    const chiefName = store.nexus.chief_name || "Stella";
    const chiefAvatar = store.nexus.chief_avatar || DEFAULT_CHIEF_AVATAR;
    if (chiefAvatarEl && chiefAvatarEl.getAttribute("src") !== chiefAvatar) {
      chiefAvatarEl.setAttribute("src", chiefAvatar);
    }
    if (chiefNameEl) chiefNameEl.textContent = chiefName;
    if (chiefStatusEl) {
      chiefStatusEl.textContent = store.nexus.thinking ? "思考中" : "就绪";
      chiefStatusEl.classList.toggle("is-busy", Boolean(store.nexus.thinking));
    }
    if (chiefSubEl) {
      chiefSubEl.textContent = `${(store.nexus.memories || []).length} 记忆 · ${(store.nexus.missions || []).length} 任务`;
    }
    chiefCardEl.classList.toggle("is-active", activeSubView === "chief");
    chiefCardEl.classList.toggle("is-busy", Boolean(store.nexus.thinking));

    const rooms = (store.nexus.swarm_rooms || []).filter(r => !r.hive);
    const swarmSecEl = container.querySelector("#hub-swarm-section");
    if (swarmSecEl) swarmSecEl.classList.toggle("is-empty", rooms.length === 0);
    swarmListEl.innerHTML = rooms.length
      ? rooms
          .map((r) => {
            const rid = String(r.id || "");
            const active = activeSubView === `swarm:${rid}` ? "is-active" : "";
            const workingCount = (r.members || []).filter((m) => m.status === "working").length;
            const avatars = (r.members || [])
              .slice(0, 4)
              .map(
                (m) =>
                  `<span class="swarm-mini-ava ${m.status === "working" ? "is-working" : ""}">${m.avatar ? `<img class="swarm-avatar-img" src="${escapeHtml(m.avatar)}" alt="" />` : agentSvg(m.agent_type, customAgentIconByType)}</span>`
              )
              .join("");
            return `
              <div class="swarm-room-row ${active}" data-swarm-room="${escapeHtml(rid)}" title="${escapeHtml(r.title)}">
                <div class="swarm-room-main">
                  <div class="swarm-room-avatars">${avatars}</div>
                  <span class="swarm-room-title">${escapeHtml(r.title)}</span>
                </div>
                <span class="swarm-room-meta">
                  ${r.hive ? `<span class="conv-age">${hiveProgress(r)}</span>` : workingCount > 0 ? `<span class="swarm-working-dot"></span>` : `<span class="conv-age">${(r.messages || []).length}</span>`}
                  <button class="icon-mini-btn swarm-room-del" type="button" data-swarm-del="${escapeHtml(rid)}" ${hiveBusy(r) ? "disabled" : ""} title="${hiveBusy(r) ? "蜂巢运行中" : "删除群聊"}">×</button>
                </span>
              </div>
            `;
          })
          .join("")
      : "";
  }

  const toggleFoldersBtn = container.querySelector("#btn-toggle-folders");

  function folderBlock({ id, label, icon, title = label, path = "", parent = "", action = "", rows, project=false, section=false }) {
    const collapsed = collapsedFolders.has(id);
    const selected = project && activeSubView === `project:${id}`;
    return `<div class="folder-group${collapsed ? " is-collapsed" : ""}${section ? " library-section" : ""}" data-fid="${escapeHtml(id)}" ${project ? `data-library-key="${escapeHtml(id)}" draggable="true"` : ""}>
      <div class="folder-header${selected ? " is-selected" : ""}">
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
    const { online, error, failedChecks, terminalError, heartbeatError, eventsError } = store.herdr;
    const issues = [];
    if (terminalError) issues.push("列表未更新");
    if (eventsError) issues.push("通知重连中");
    const label = error ? "离线" : failedChecks ? "重连中" : !online ? "连接中"
      : ["在线", ...issues].join(" · ");
    const state = error ? "is-offline" : failedChecks || issues.length ? "is-retrying"
      : online ? "is-online" : "";
    statusBadge.className = `status-badge herdr-inline-status ${state}`;
    statusBadge.innerHTML = `<span class="status-dot"></span>${label}`;
    statusBadge.title = [
      terminalError && `终端列表：${terminalError}`,
      heartbeatError && `服务心跳：${heartbeatError}`,
      eventsError && `实时通知：${eventsError}`,
    ].filter(Boolean).join("\n");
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
      (store.nexus.swarm_rooms || []).filter(r => !r.hive).map(r => [r.id, r.title, r.messages.length]),
      rows.map(r => [r.sid,r.key,r.time,r.created,r.session.title,r.session.cwd,r.session.model,r.session.branch,
        r.unread,r.attention,r.busy,r.waiting,r.draft,r.archived,r.memberCount]),
      sessions.map((s) => [s.id, s.agent, s.title, s.is_live, s.status, s.activity, s.updated_at]),
    ]);
    if (sig === sidebarSig) return;
    sidebarSig = sig;
    renderOrchestratorSidebar();
    renderLiveConnections();

    // The sidebar, new-chat picker and swarm dialogs share one directory list.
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
      syncFolderPicker?.();
    }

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
      lib,filter,rows,folders,block:folderBlock,more,agentName:agent => agentDisplayName(agent,agentsCatalog),
      newIcon:NEW_CHAT_ICON,chat:(r,showProject) => renderChat(r,{
        selected:activeSubView === "chat" && r.sid === selectedSessionId,stamp:formatSessionStamp(r.time),
        avatar:agentSvg(r.session.agent,customAgentIconByType),agent:agentDisplayName(r.session.agent,agentsCatalog),showProject,
      }),
    });
    const liveTerms = sessions.filter(s => s.is_live && (filter === "all" ?
      lib.prefs.view !== "activity" || ["needs_input","working"].includes(s.activity) :
      filter === "busy" ? s.activity === "working" : filter === "attention" ? s.activity === "needs_input" : false));
    const doneTerms = sessions.filter((s) => !s.is_live);

    const renderTermRow = (s, mode) => {
      const selected = activeSubView === "chat" && s.id === selectedSessionId ? "is-selected" : "";
      const st = String(s.status || "").toLowerCase();
      const act = String(s.activity || "");
      const dotCls =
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

    if (filter === "all" && lib.prefs.view !== "activity" && (lib.prefs.view === "folders" || doneTerms.length)) folderBlocks.push(folderBlock({
      id: "hist-terminals",
      label: "历史终端",
      icon: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><circle cx="12" cy="12" r="9"/><polyline points="12 7 12 12 15.5 14"/></svg>`,
      rows: more("hist-terminals", doneTerms, (s) => renderTermRow(s, "history")) ||
        `<div class="account-note" style="padding:4px 8px;">暂无历史终端</div>`,
    }));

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
      const parts = entry.raw?.agent_meta?.parts;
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
      const content = buildUiRenderBlock(w);
      if (!content) continue;
      const ts = Number(w.timestamp_ms) || 0;
      const widgetPart = {
        kind: "ui_widget",
        id: wid,
        title: String(w.title || "").trim(),
        tier: String(w.tier || (w.html ? "boost" : "light")).toLowerCase(),
        content,
        spec: w.spec ?? null,
        markup: typeof w.markup === "string" ? w.markup : "",
        html: typeof w.html === "string" ? w.html : "",
        timestamp_ms: ts,
        rev: 0,
      };
      const entry = {
        kind: "assistant",
        content: "",
        timestamp_ms: ts,
        raw: { agent_meta: { tools: [], parts: [widgetPart] } },
      };
      const at = ts
        ? rows.findIndex((r) => (r.entry?.timestamp_ms || Date.parse(r.turn?.timestamp)) > ts)
        : -1;
      rows.splice(at < 0 ? rows.length : at, 0, { entry, index: -1, content: `ui:${wid}` });
    }
    for (const call of swarmCalls(store.nexus.swarm_rooms, terminalHasTranscript!==null ? "terminal:"+sid : sid)) {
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
    el.classList.toggle("is-sending", controls.active(sid) || legacyRun(sid));
    // Keep the common prefix, including open details, text selections and edits.
    let start = 0;
    while (start < rows.length && start < old.length) {
      const prev = old[start];
      const row = rows[start];
      if (row.call?.id !== prev.call?.id || row.entry !== prev.entry || row.content !== prev.content || row.index !== prev.index ||
          row.note !== prev.note || row.earlier !== prev.earlier || !sameTurn(row.turn, prev.turn)) break;
      row.el = prev.el;
      start++;
    }
    if (start === old.length && start === rows.length) {
      if (activeStreams.has(sid)) streamRender(sid);
      return;
    }
    const lastEntry = rows.at(-1).entry;
    const follow = fresh || nearBottom() || (lastEntry?._pending && lastEntry !== old.at(-1)?.entry);
    const bodies = [];
    const parts = [];
    for (let i = start; i < rows.length; i++) {
      const row = rows[i];
      const prevRow = i > 0 ? rows[i - 1] : null;
      const prevText = prevRow?.turn?.role === "user"
        ? turnText(prevRow.turn)
        : prevRow?.entry?.kind === "prompt" ? prevRow.entry.content : "";
      const afterSkillCommand = Boolean(prevText && isSkillCommandText(prevText));
      const html = row.call ? swarmResult(row.call, renderSafeMarkdown)
        : row.turn ? renderTurnHtml(row.turn, bodies, terminalHasTranscript === null, { afterSkillCommand, sessionId: sid })
        : row.entry ? renderChatEntryHtml(row.entry, row.index, bodies, terminalHasTranscript === null, { afterSkillCommand, sessionId: sid })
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
        if (r?.entry?.kind === "assistant" && (r.entry.tools?.length || r.entry.raw?.agent_meta?.tools?.length)) {
          turnTools = r.entry.raw?.agent_meta?.tools || r.entry.tools || [];
          turnText = r.entry.content || "";
          break;
        }
        if (r?.turn?.role === "assistant" && Array.isArray(r.turn.blocks)) {
          const blocks = r.turn.blocks;
          const resById = new Map(blocks.filter(b => b.block_type === "tool_result" && b.tool_use_id).map(b => [b.tool_use_id, b]));
          const comp = blocks
            .filter(b => b.block_type === "tool_use" && !b.is_error && (!b.tool_use_id || resById.get(b.tool_use_id)?.is_error === false))
            .map(b => ({ name: b.tool_name, input: b.input_preview, is_error: false }));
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
    hydrateIris(fragment, makeIrisHydrateOptions(sid));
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
    for (let i = start; i < rows.length; i++) {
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
    for (let i = start; i < old.length; i++) old[i].el?.remove();
    el.append(fragment);
    feed.rows = rows;
    if (fresh) chatPaneEl.replaceChildren(el);
    if (activeStreams.has(sid)) streamRender(sid);
    if (follow) chatPaneEl.scrollTop = chatPaneEl.scrollHeight;
  }

  const oldRunNote = container.querySelector(".legacy-run-note");
  const acknowledgedRuns = new Set();
  function legacyRun(sid) {
    if (acknowledgedRuns.has(sid) || !sid?.startsWith("past:")) return false;
    const entry = historySessions.find((h) => `past:${h.id}` === sid);
    return catalogKey(entry?.agent) === "omp" && entry.title?.trim().toLowerCase() === "run";
  }

  oldRunNote.querySelector("[data-run-continue]").addEventListener("click", () => {
    acknowledgedRuns.add(store.herdr.selectedSessionId);
    renderConversation();
    promptInput.focus();
  });
  oldRunNote.querySelector("[data-run-fresh]").addEventListener("click", async (event) => {
    const sid = store.herdr.selectedSessionId;
    const entry = historySessions.find((h) => `past:${h.id}` === sid);
    if (!entry) return;
    const btn = event.currentTarget;
    btn.disabled = true;
    try {
      const state = { id: sid, agent: entry.agent, model: detailsBySessionId.get(sid)?.model || entry.model };
      const { model, thinking } = composerSelection(state);
      const session = await api.herdrAgentCreate(entry.agent, entry.cwd, null, model, thinking);
      if (!session?.id) throw new Error("创建会话失败");
      registerChat(session);
      if (store.herdr.selectedSessionId === sid && activeSubView === "chat") {
        // The explicit “同目录新对话” action moves the unsent prompt, never sends it.
        attachments.move(sid, session.id);
        setDraft(session.id, drafts.get(sid) || "");
        setDraft(sid, "");
        await selectSession(session.id);
        promptInput.focus();
      }
    } catch (err) {
      appendLog(sid, { kind: "error", content: String(err?.message || err), timestamp_ms: Date.now() });
      renderConversation();
    } finally {
      btn.disabled = false;
    }
  });

  function registerChat(session) {
    if (!store.herdr.agentSessions.some((s) => s.id === session.id)) store.herdr.agentSessions.unshift(session);
    sessionRevision++;
    chatHistoryLoaded.add(session.id);
    notifyStore("herdr");
  }

  function confirmBareRun() {
    const dialog = document.createElement("dialog");
    dialog.className = "run-confirm";
    dialog.innerHTML = `<form method="dialog">
      <strong>要让 OMP 执行任务吗？</strong>
      <p>单独发送 <code>run</code> 可能会让 OMP 自行决定运行什么。可以返回补充具体任务。</p>
      <div><button class="btn btn-sm btn-primary" value="cancel" autofocus>返回编辑</button>
      <button class="btn btn-sm" value="send">仍然发送 run</button></div>
    </form>`;
    container.appendChild(dialog);
    return new Promise((resolve) => {
      dialog.addEventListener("close", () => {
        dialog.remove();
        resolve(dialog.returnValue === "send");
      }, { once: true });
      dialog.showModal();
    });
  }

  function renderConversation() {
    if (activeSubView !== "chat") return;
    if (document.hidden || !store.windowVisible || store.activeView !== "herdr") return;
    const sid = store.herdr.selectedSessionId;
    const isChatSid = String(sid || "").startsWith("chat-");
    const isPastSid = String(sid || "").startsWith("past:");
    const chatSession = isChatSid ? store.herdr.agentSessions.find((s) => s.id === sid) : null;
    const termSession = !isChatSid && !isPastSid ? store.herdr.sessions.find((s) => s.id === sid) : null;
    const pastEntry = isPastSid ? historySessions.find((h) => `past:${h.id}` === sid) : null;

    bindComposer(chatSession || termSession || pastEntry ? sid : null);
    attachments.bind(promptInput, composerSid, (chatSession || pastEntry || termSession)?.agent,
      termSession ? (termSession.is_live ? "terminal" : "readonly") : "chat");
    oldRunNote.hidden = !legacyRun(sid);
    const displaySession = chatSession || (pastEntry && {id: sid, agent: pastEntry.agent, model: detailsBySessionId.get(sid)?.model || pastEntry.model});
    swarm?.sync();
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
    promptInput.disabled = !termSession.is_live;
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

  function clearComposerModelPicker() {
    const modelHost = container.querySelector("#chat-model-picker");
    if (!modelHost) return;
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
    const sig = `${session.id}|${session.agent}|${effectiveModel}|${effectiveThinking}|${options.length}|${cached?.configuredModel || ""}|${(cap?.thinkingLevels || []).join(",")}|${cap?.thinkingEmbedded ? 1 : 0}`;
    if (sig === chatPickerSig && modelHost.childElementCount) return;
    chatPickerSig = sig;
    mountModelThinkingPopover(modelHost, {
      options,
      agent: session.agent,
      currentModel: effectiveModel,
      currentThinking: effectiveThinking,
      onChange: (model, think) => {
        composerChoices.set(session.id, { model, thinking: think });
        chatPickerSig = "";
        renderConversation();
      },
    });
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
          <label><input type="checkbox" id="create-proj-git" checked /> 初始化 Git 仓库</label>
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
      const initGit = backdrop.querySelector("#create-proj-git")?.checked ?? true;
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
        openSession: (sid) => {
          if (sid) selectSession(sid);
        },
        openRoom: (rid) => {
          if (rid) openSwarmRoom(rid);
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
    if (viewName === "trees" || viewName === "hooks") {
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
        openHerdrSession: (sid) => selectSession(sid),
        openSwarmRoom: (rid) => switchSubView(`swarm:${rid}`),
        openPlugins: hooks.openPlugins,
        onStateChange: () => {
          renderOrchestratorSidebar();
          if (activeSubView === "chief") {
            activeTitleEl.textContent = store.nexus.chief_name || "Stella";
            renderSubpanel("chief");
          }
        },
      });
      return;
    }

    if (viewName.startsWith("swarm:")) {
      const roomId = viewName.slice(6);
      if (store.nexus.swarm_rooms?.find(r => r.id === roomId)?.hive) {
        renderHive(subpanelPaneEl, roomById(roomId), {
          markdown: renderSafeMarkdown,
          avatar: type => agentSvg(type, customAgentIconByType),
          onUpdate: next => {
            if (next && roomById(roomId)) mergeHive(next);
            return roomById(roomId);
          },
        });
        return;
      }
      renderSwarmWorkspace(subpanelPaneEl, roomId, {
        onSwarm: (goal, input) => launchHive(goal, input, viewName),
        renderSafeMarkdown,
        agentSvg: (t) => agentSvg(t, customAgentIconByType),
        getProjectFolders: () => projectFolders,
        getAgentModelOptions: (agentType) => catalogModelOptions(agentType),
        getAgentReasoningOptions,
        ensureAgentCatalog: (agentType) => ensureAgentCatalog(agentType),
        isAgentCatalogLoaded: (agentType) => isAgentCatalogLoaded(agentType),
        onRoomDeleted: (rid) => {
          if (activeSubView === `swarm:${rid}`) {
            activeSubView = "chief";
          }
        },
        onStateChange: () => {
          renderOrchestratorSidebar();
          if (activeSubView === viewName) {
            const rm = (store.nexus.swarm_rooms || []).find((r) => r.id === roomId);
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
                const statusTip = isLive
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
                </div>
                <div class="composer-foot-right">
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
                <button type="button" class="meta-action-btn" id="new-chat-trees" title="管理 Git 工作树">工作树</button>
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
        attachments.bind(promptEl, NEW_FILES, selectedNewChatAgent);
        const agent = enabledAgents.find((a) => a.agent_type === selectedNewChatAgent);
        if (!agent) return;
        const identitySub = agent.liveGroup
          ? "终端已就绪"
          : agent.available
            ? "发送时启动终端"
            : agent.magpieConnected
              ? "Magpie 已接入 · 请确认本地 CLI 或路径"
              : "未检测到本地 CLI · 可在设置中关闭或指定路径";
        subpanelPaneEl.querySelector(".new-chat-identity").innerHTML = `
          <strong>${escapeHtml(agent.name)}</strong>
          <span class="${agent.liveGroup ? "is-live" : ""}">${identitySub}</span>`;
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
        if (!newChatPickerHost) return;
        const agentType = selectedNewChatAgent;
        const options = catalogModelOptions(agentType);
        const { model: effectiveModel, thinking: effectiveThinking } = deckSelection(agentType);
        mountModelThinkingPopover(newChatPickerHost, {
          options,
          agent: agentType,
          currentModel: effectiveModel,
          currentThinking: effectiveThinking,
          onChange: (model, think) => {
            selectedDeckModelByAgent.set(agentType, model || null);
            selectedDeckThinkingByAgent.set(agentType, think || null);
            renderTelemetryCapsule(subpanelPaneEl.querySelector("#new-chat-telemetry-capsule"), agentType, model);
          },
        });
        if (!isAgentCatalogLoaded(agentType)) {
          loadAgentCatalog(agentType).then(() => {
            if (!newChatPickerHost.isConnected || selectedNewChatAgent !== agentType) return;
            mountNewChatPicker();
          });
        }
      }

      function selectNewChatAgent(nextAgentType) {
        if (!nextAgentType || nextAgentType === selectedNewChatAgent) return;
        selectedNewChatAgent = nextAgentType;
        const agentFolderId = resolveFolderForAgent(nextAgentType);
        if (agentFolderId && agentFolderId !== selectedNewChatFolderId) {
          if (folderPickerCtrl) folderPickerCtrl.setValue(agentFolderId);
          applyFolderSelectionUi(agentFolderId, { persist: false });
        }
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
        if (persist && selectedNewChatAgent && id) {
          saveAgentFolderChoice(selectedNewChatAgent, id);
        }
        const folder = projectFolders.find((f) => f.id === id);
        const isTemp = id === TEMP_CHAT_FOLDER_ID;
        branchEl.textContent = isTemp ? "临时会话 · 独立目录" : folder?.path || "请选择文件夹";
        branchEl.title = branchEl.textContent;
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
          const checkRun = catalogKey(agent) === "omp" && /^run$/i.test(text);
          if (checkRun && !(await confirmBareRun())) {
            msgEl.textContent = "";
            promptEl.focus();
            return;
          }
          const folderIdAtSubmit = selectedNewChatFolderId;
          const isTemp = selectedNewChatFolderId === TEMP_CHAT_FOLDER_ID;
          const folder = isTemp ? null : projectFolders.find((f) => f.id === selectedNewChatFolderId);
          // Do not block new-chat submission on slow CLI catalog probing; warm it in background.
          if (!isAgentCatalogLoaded(agent)) void loadAgentCatalog(agent);
          const { model, thinking } = deckSelection(agent);
          const targetDir = await resolveTargetWorkingDir(isTemp, folder);
          const session = await api.herdrAgentCreate(agent, targetDir || null, Array.from(text.split(/\r?\n/)[0] || files[0]?.name || "").slice(0,60).join("") || null, model, thinking);
          if (!session?.id) throw new Error("创建会话失败");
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
          const sendPromise = sendChatMessage(session.id, text, null, { checked: checkRun, files, approvalMode });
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
  async function loadTerminalDetail(sessionId) {
    if (transcriptRefreshing.has(sessionId)) return;
    transcriptRefreshing.add(sessionId);
    try {
      const info = await api.getHerdrTranscript(sessionId);
      if (info?.available && info.detail) {
        transcriptInfoBySessionId.set(sessionId, info);
        detailsBySessionId.set(sessionId, info.detail);
        const session = store.herdr.sessions.find((s) => s.id === sessionId);
        if (session) {
          session.activity = info.activity || session.activity || "";
          if (info.detail.model) session.model = info.detail.model;
        }
        return;
      }
      transcriptInfoBySessionId.set(sessionId, info || { available: false });
      if (!detailsBySessionId.has(sessionId)) {
        detailsBySessionId.set(sessionId, await api.getHerdrConversation(sessionId));
      }
    } catch (err) {
      transcriptInfoBySessionId.set(sessionId, { available: false });
      if (!detailsBySessionId.has(sessionId)) {
        try {
          detailsBySessionId.set(sessionId, await api.getHerdrConversation(sessionId));
        } catch {
          appendLog(sessionId, {
            kind: "error",
            content: `加载会话记录失败: ${String(err?.message || err)}`,
            timestamp_ms: Date.now(),
          });
        }
      }
    } finally {
      transcriptRefreshing.delete(sessionId);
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

  async function selectSession(sessionId,automatic=false) {
    if (sessionId?.startsWith("past:")) return selectPastSession(sessionId,automatic);
    store.herdr.selectedSessionId = sessionId;
    visitSession(sessionId,automatic);
    switchSubView("chat");
    renderSidebar();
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

    if (session?.is_live) await watchTerminal(sessionId);
  }

  async function watchTerminal(sessionId) {
    if (store.herdr.selectedSessionId === sessionId && subscribedSessionId !== sessionId) {
      subscribedSessionId = sessionId;
      store.herdr.wsStatus = "connecting";
      wsTagEl.textContent = "STREAM: connecting";
      renderConversation();
      try {
        await api.subscribeHerdrStream(sessionId);
      } catch (err) {
        if (subscribedSessionId !== sessionId) return;
        subscribedSessionId = null;
        store.herdr.wsStatus = "error";
        wsTagEl.textContent = "STREAM: error";
        appendLog(sessionId, {
          kind: "error",
          content: String(err?.message || err),
          timestamp_ms: Date.now(),
        });
        renderConversation();
      }
    }
  }

  async function selectPastSession(sessionId,automatic=false) {
    store.herdr.selectedSessionId = sessionId;
    visitSession(sessionId,automatic);
    switchSubView("chat");
    renderSidebar();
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
  async function sendChatMessage(sid, text, editedEntry = null, { checked = false, onAccepted, selection, approvalMode, files = editedEntry?.files || [] } = {}) {
    if (controls.active(sid) || (!text.trim() && !files.length)) return;
    if (!text.trim()) text = "请查看附件。";
    const past = sid.startsWith("past:");
    const session = past ? historySessions.find((h) => `past:${h.id}` === sid)
      : store.herdr.agentSessions.find((s) => s.id === sid);
    if (!session || legacyRun(sid) || (past && !detailsBySessionId.has(sid))) return;
    if (!checked && catalogKey(session.agent) === "omp" && /^run$/i.test(text.trim())) {
      if (!(await confirmBareRun()) || store.herdr.selectedSessionId !== sid || controls.active(sid)) return;
    }
    onAccepted?.();
    const logs = store.herdr.logsBySession.get(sid) || [];
    // Retry a failed prompt in place, without stacking identical errors.
    const retrying = editedEntry && editedEntry === logs.at(-2) &&
      logs.at(-1)?.retryPrompt === editedEntry && text === editedEntry.content && files === editedEntry.files;
    const prompt = retrying ? editedEntry : { kind: "prompt", content: text, files, timestamp_ms: Date.now() };
    const pending = { kind: "assistant", content: "", speed: "", thinking: "", tools: [], parts: [], _pending: true, timestamp_ms: Date.now() };
    const stream = { entry: pending, staging: files.length > 0 };
    activeStreams.set(sid, stream);
    scheduleSidebar();
    controls.badges();
    if (retrying) logs.pop();
    else appendLog(sid, prompt);
    appendLog(sid, pending);
    if (store.herdr.selectedSessionId === sid && activeSubView === "chat") renderConversation();
    try {
      const state = past ? { id: sid, agent: session.agent, model: detailsBySessionId.get(sid)?.model || session.model } : session;
      if (!isAgentCatalogLoaded(session.agent)) await loadAgentCatalog(session.agent);
      const { model, thinking } = selection || composerSelection(state);
      const extra = files.length ? [await stageFiles(files, session.agent, false, () => stream.cancelled)] : [];
      approvalMode ??= permissionFor(session.agent);
      if (approvalMode !== "inherit") {
        if (!extra.length) extra.push(null);
        extra.push(approvalMode);
      }
      stream.staging = false;
      if (stream.cancelled) throw new Error("本轮已停止。附件准备已取消，未向代理发送消息。");
      if (files.length) controls.paint();
      const res = past ? await api.continueAgentSession(session.path, text, model, thinking, ...extra)
        : await api.herdrAgentSend(sid, text, model, thinking, ...extra);
      if (res?.mode === "approval-denied" && queues.has(sid)) paused.add(sid);
      const reply = String(res?.reply ?? "");
      if (!reply.trim()) throw new Error("没有收到回复，请检查模型和连接后重试。");
      removePendingEntry(sid, pending);
      // Commit a replacement only after success. Never truncate later turns.
      const index = logs.indexOf(editedEntry);
      if (index >= 0 && editedEntry.kind === "prompt" && logs[index + 2] === prompt &&
          ["assistant", "error"].includes(logs[index + 1]?.kind)) logs.splice(index, 2);
      const meta = {
        model: res.actual_model || model,
        thinking: res.actual_thinking || thinking,
        thinking_text: res.thinking_text || pending.thinking,
        cost: res.cost_usd,
        tools: pending.tools.length ? pending.tools : (res.tools || []).filter(Boolean),
        tokens: res.tokens_out,
        tps: res.tok_per_sec,
      };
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
        predictionTarget = current;
      }
      if (res?.mode !== "approval-denied") {
        queueMicrotask(() => {
          void requestComposerPrediction(sid, predictionTarget, meta);
        });
      }
    } catch (err) {
      if (queues.has(sid)) paused.add(sid);
      removePendingEntry(sid, pending);
      appendLog(sid, {
        kind: "error", content: String(err?.message || err), retryPrompt: prompt, timestamp_ms: Date.now(),
        partial: pending.content || "",
        parts: pending.parts.filter(p => p.kind !== "tool" || pending.tools[p.index].phase === "end"),
        finishedTools: pending.tools.map(t => t.phase === "end" ? t : null),
      });
    } finally {
      activeStreams.delete(sid);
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
    const run = controls.run(sid);
    if (!run || run.stopping) return false;
    const agent = sessionFor(sid)?.agent;
    return agentSupportsSteer(agent, currentCapabilities(agent));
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
    const freshAccess = subpanelPaneEl.querySelector(".new-chat-access");
    if (freshAccess) paintAccess(freshAccess, selectedNewChatAgent);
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
      legacyRun(sid) || (!!past && !detailsBySessionId.has(sid)));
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
        if (promptInput.value || attachments.has(sid)) return controls.setNotice(sid, "请先处理输入框中的草稿");
        removeQueued(sid, item);
        attachments.restore(sid, item.files);
        setDraft(sid, item.text);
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
    void sendChatMessage(sid, item.text, null, {checked:true, files:item.files, selection:item.selection, approvalMode:item.approvalMode,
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
      await api.steerHerdrTurn(sid, controls.run(sid).run_id, text);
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
      if (!termSession || !termSession.is_live) {
        appendLog(sid, {
          kind: "error",
          content: "历史终端只读，无法发送",
          timestamp_ms: Date.now(),
        });
        renderConversation();
        return;
      }
      if (files.length) {
        // terminal.put returns an on-machine path, never a chat turn. Do not
        // paste paths or press Enter, even when the text draft is nonempty.
        sendingTerminals.add(sid);
        renderConversation();
        try {
          const ids = await stageFiles(files, termSession.agent, true);
          for (const [i, id] of ids.entries()) {
            const result = await api.putAttachment(sid, id);
            if (!result?.path || result.bytes !== files[i].size) throw new Error("终端未确认附件上传成功。");
            appendLog(sid, {
              kind: "prompt", content: "已上传到终端，未输入命令：\n" + result.path,
              files: [files[i]], terminalPath: result.path, timestamp_ms: Date.now(),
            });
            attachments.consume(sid, [files[i]]);
          }
        } catch (err) {
          appendLog(sid, { kind: "error", content: "附件上传中断：" + String(err?.message || err), timestamp_ms: Date.now() });
        } finally {
          sendingTerminals.delete(sid);
          if (store.herdr.selectedSessionId === sid && activeSubView === "chat") renderConversation();
        }
        return;
      }
      if (catalogKey(termSession.agent) === "omp" && /^run$/i.test(text) && !(await confirmBareRun())) return;
      if (sid !== store.herdr.selectedSessionId || composerSid !== sid || sendingTerminals.has(sid)) return;
      sendingTerminals.add(sid);
      setDraft(sid, "");
      appendLog(sid, { kind: "prompt", content: text, timestamp_ms: Date.now() });
      renderConversation();
      try {
        await api.sendHerdrPrompt(sid, text, false);
      } catch (err) {
        if (!drafts.has(sid)) setDraft(sid, original);
        appendLog(sid, {
          kind: "error",
          content: `发送失败: ${String(err?.message || err)}`,
          timestamp_ms: Date.now(),
        });
      } finally {
        sendingTerminals.delete(sid);
        if (store.herdr.selectedSessionId === sid && activeSubView === "chat") {
          renderConversation();
          if (!promptInput.value) promptInput.focus();
        }
      }
      return;
    }

    if (controls.active(sid) || queues.has(sid)) {
      const session = sessionFor(sid);
      if (!session || legacyRun(sid)) return;
      if (!literal && !text.startsWith("/") && chatDisplay.busy === "steer" && !files.length && canSteer(sid)) return steer();
      if (catalogKey(session.agent) === "omp" && /^run$/i.test(text) &&
          (!(await confirmBareRun()) || sid !== composerSid || promptInput.value !== original)) return;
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
    if (btn.dataset.subview === "temp_chat") openFolderChat(TEMP_CHAT_FOLDER_ID);
    else openCurrentFolderChat();
  });

  liveConnsStripEl.addEventListener("click", (e) => {
    const chip = e.target.closest(".live-conn-chip[data-sid]");
    if (chip) selectSession(chip.dataset.sid);
  });

  sessionListEl.addEventListener("click", (e) => {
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
      if (showMembers && swarm.isOpen() && activeSubView==="chat" && store.herdr.selectedSessionId===sid) {
        swarm.close();
        return;
      }
      selectSession(sid);
      if (showMembers) {
        const session=sessionFor(sid);
        swarm.open(session ? "native:"+conversationKey(session,sid) : null,"members");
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
    for (const p of container.querySelectorAll(".model-popover:not(.popover-select-menu):not(#herdr-slash-menu):not(#herdr-mention-menu), .telemetry-popover")) {
      p.classList.add("is-hidden");
      p.parentElement?.querySelector("[data-mtp-trigger]")?.setAttribute("aria-expanded", "false");
    }
    if (!slashMenuEl.contains(e.target) && e.target !== slashInput) closeSlashMenu();
    if (!mentionMenuEl.contains(e.target) && e.target !== mentionInput) closeMentionMenu();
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
        historyRequest++;
        historyLoadedAt = 0;
        detailsBySessionId.delete(sid);
      } else {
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
      if (termSession.is_live) {
        termItems.push({
          label: "在终端打开",
          onSelect: () => api.openHerdrNative(termSession.id).catch(() => {}),
        });
      } else {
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

  const slashMenuEl = container.querySelector("#herdr-slash-menu");
  const mentionMenuEl = container.querySelector("#herdr-mention-menu");
  let slashInput, slashItems = [], slashActive = 0, slashRenderedSig = "", slashDismissed = false;
  let mentionInput, mentionItems = [], mentionActive = 0, mentionToken = null, mentionRenderedSig = "", mentionDismissed = false;
  const agentSlashCache = new Map();
  const agentSlashPending = new Set();
  const agentMentionCache = new Map();
  const agentMentionPending = new Set();
  const hubPluginEnabledCache = { at: 0, ids: null };

  const SLASH_SOURCE_LABELS = {
    panel: "面板",
    skill: "技能",
    command: "命令",
    builtin: "内置",
  };

  const MENTION_KIND_META = {
    plugin: { group: "插件", label: "插件", order: 0 },
    mcp: { group: "MCP 服务", label: "MCP", order: 1 },
    extension: { group: "扩展", label: "扩展", order: 2 },
    skill: { group: "技能", label: "技能", order: 3 },
    agent: { group: "代理", label: "代理", order: 4 },
    file: { group: "项目文件", label: "文件", order: 5 },
  };

  function closeSlashMenu(dismiss = false) {
    slashItems = [];
    slashRenderedSig = "";
    if (dismiss) slashDismissed = true;
    slashMenuEl.classList.add("is-hidden");
  }

  function closeMentionMenu(dismiss = false) {
    mentionItems = [];
    mentionToken = null;
    mentionRenderedSig = "";
    if (dismiss) mentionDismissed = true;
    mentionMenuEl.classList.add("is-hidden");
  }

  function composerAgentContext(input) {
    const fresh = input !== promptInput;
    const sid = composerSid;
    if (fresh) {
      return {
        fresh: true,
        sid: null,
        terminal: null,
        agent: selectedNewChatAgent || "",
        cwd: selectedLocalProject() || "",
      };
    }
    const terminal = store.herdr.sessions.find((s) => s.id === sid && s.is_live) || null;
    const sess = sessionFor(sid);
    return {
      fresh: false,
      sid,
      terminal,
      agent: terminal?.agent || sess?.agent || "",
      cwd: terminal?.project || sess?.cwd || selectedLocalProject() || "",
    };
  }

  function ensureAgentSlashCommands(agent, cwd, input, sid) {
    const key = catalogKey(agent) || String(agent || "").trim().toLowerCase();
    if (!key) return [];
    const cacheKey = `${key}\0${cwd || ""}`;
    if (agentSlashCache.has(cacheKey)) return agentSlashCache.get(cacheKey);
    if (!agentSlashPending.has(cacheKey)) {
      agentSlashPending.add(cacheKey);
      api.herdrAgentSlashCommands(key, cwd || null)
        .then((rows) => {
          const clean = (Array.isArray(rows) ? rows : [])
            .filter((row) => row && row.cmd && !row.panel)
            .map((row) => ({
              cmd: String(row.cmd).replace(/^\/+/, "").trim(),
              desc: String(row.desc || "").trim(),
              source: row.source === "skill" || row.source === "command" || row.source === "builtin" ? row.source : "builtin",
              usage: row.usage || "",
            }))
            .filter((row) => row.cmd);
          agentSlashCache.set(cacheKey, clean);
          if (slashInput === input && !slashDismissed && (input !== promptInput || composerSid === sid) && /^\/[\w-]*$/.test(input.value)) {
            maybeShowSlashMenu(input);
          }
        })
        .catch(() => {
          agentSlashCache.set(cacheKey, []);
        })
        .finally(() => {
          agentSlashPending.delete(cacheKey);
        });
    }
    return [];
  }

  function slashCommands(input) {
    const ctx = composerAgentContext(input);
    const { fresh, sid, terminal, agent, cwd } = ctx;
    const list = [
      ["help", "显示可用命令", () => fillSlash(input, "/"), false, "panel"],
      ["search", "搜索会话 · Ctrl+Shift+F", () => controls.openSearch(), false, "panel"],
      ["shortcuts", "键盘快捷键 · Ctrl+/", library.help, false, "panel"],
      ["archived", "查看已归档的对话", library.showArchive, false, "panel"],
    ];
    if (!terminal) {
      const picker = input.closest(".harness-composer-card")?.querySelector(".model-picker-wrap");
      const choose = (thinking) => {
        const trigger = picker?.querySelector("[data-mtp-trigger]");
        if (trigger?.getAttribute("aria-expanded") !== "true") trigger?.click();
        if (thinking) picker?.querySelector("[data-mtp-think-val].is-active, [data-mtp-think-val]")?.focus();
      };
      list.push(
        ["model", "选择模型", () => choose(false), false, "panel"],
        ["thinking", "选择思考强度", () => choose(true), false, "panel"],
      );
    }
    const dir = cwd || selectedLocalProject();
    if (dir && !terminal) list.push(["files", "浏览当前文件夹", () => openProjectFiles(dir), false, "panel"]);
    if (!terminal) list.push(["galaxia", "发起 Galaxia / Dispersion 多 Agent 协作", (goal) => launchHive(goal, input, fresh ? null : sid), false, "panel"]);
    if (!terminal) list.push(["swarm", "（兼容）同 /galaxia 多 Agent 协作", (goal) => launchHive(goal, input, fresh ? null : sid), false, "panel"]);
    if (!fresh) {
      list.push(
        ["new", "在当前文件夹新建对话", openCurrentFolderChat, false, "panel"],
        ["find", "查找对话内容 · Ctrl+F", controls.openFind, false, "panel"],
        ["status", "查看会话信息", controls.openInfo, false, "panel"],
      );
      if (!terminal && sessionFor(sid)) {
        list.push(
          ["pin", "置顶或取消置顶", library.pin, false, "panel"],
          ["rename", "重命名对话", library.rename, false, "panel"],
          ["archive", "归档当前对话", library.archive, false, "panel"],
        );
      }
      if (controls.run(sid) || activeStreams.get(sid)?.staging || terminal) {
        list.push(["stop", "停止当前轮次", controls.stop, false, "panel"]);
      }
      if (canSteer(sid)) list.push(["steer", "直接插话 · Alt+Enter", () => fillSlash(input, "/steer "), false, "panel"]);
      if (controls.active(sid) || queues.has(sid)) list.push(["queue", "加入消息队列", () => fillSlash(input, "/queue "), false, "panel"]);
    }

    const seen = new Set(list.map((row) => row[0].toLowerCase()));
    const remoteRows = ensureAgentSlashCommands(agent, cwd, input, sid);
    for (const row of remoteRows) {
      const lower = row.cmd.toLowerCase();
      if (seen.has(lower)) continue;
      seen.add(lower);
      list.push([row.cmd, row.desc || row.usage || "Agent 命令", null, true, row.source || "builtin"]);
    }
    return list;
  }

  function fillSlash(input, value) {
    input.value = value;
    input.dispatchEvent(new Event("input", { bubbles: true }));
    input.focus();
  }

  function sendRawSlashCommand(input, rawCmd) {
    closeSlashMenu();
    closeMentionMenu();
    const cmdText = rawCmd.startsWith("/") ? rawCmd : `/${rawCmd}`;
    if (input === promptInput) {
      promptInput.value = cmdText;
      setDraft(composerSid, cmdText);
      controls.paint();
      handleSendPrompt(true);
    } else {
      const form = input.closest("form");
      input.value = cmdText;
      newChatDraft = cmdText;
      if (form) {
        form.dataset.bypassSlash = "1";
        form.requestSubmit();
      }
    }
  }

  function renderSlashMenu() {
    if (!slashItems.length) return closeSlashMenu();
    const card = slashInput?.closest(".harness-composer-card");
    if (card && slashMenuEl.parentElement !== card) card.append(slashMenuEl);
    const sig = JSON.stringify([slashActive, slashItems.map((it) => [it[0], it[1], it[4]])]);
    if (sig !== slashRenderedSig) {
      slashRenderedSig = sig;
      slashMenuEl.innerHTML = slashItems
        .map(([cmd, desc, , agentCmd, source], i) => {
          const srcKey = source || (agentCmd ? "builtin" : "panel");
          const badge = SLASH_SOURCE_LABELS[srcKey] || "命令";
          return `<button type="button" class="slash-item ${i === slashActive ? "is-active" : ""}" role="option" aria-selected="${i === slashActive}" data-slash-idx="${i}">
            <span class="slash-cmd">/${escapeHtml(cmd)}</span>
            <span class="slash-badge slash-badge--${escapeHtml(srcKey)}">${escapeHtml(badge)}</span>
            <span class="slash-desc">${escapeHtml(desc)}</span>
          </button>`;
        })
        .join("");
    }
    slashMenuEl.classList.remove("is-hidden");
    slashMenuEl.querySelector(".is-active")?.scrollIntoView({ block: "nearest" });
  }

  function maybeShowSlashMenu(input) {
    slashInput = input;
    slashDismissed = false;
    if (!/^\/[\w-]*$/.test(input.value)) return closeSlashMenu();
    closeMentionMenu();
    const query = input.value.slice(1).toLowerCase();
    const all = slashCommands(input);
    slashItems = all.filter(([cmd, desc]) => cmd.toLowerCase().includes(query) || String(desc || "").toLowerCase().includes(query));
    slashItems.sort((a, b) => {
      const as = a[0].toLowerCase().startsWith(query) ? 0 : 1;
      const bs = b[0].toLowerCase().startsWith(query) ? 0 : 1;
      return as - bs;
    });
    if (slashActive >= slashItems.length) slashActive = 0;
    renderSlashMenu();
  }

  function executeSlash(input, picked, { tabComplete = false } = {}) {
    if (!picked && input.value.trim() === "/") {
      maybeShowSlashMenu(input);
      return true;
    }
    const match = /^\/([\w-]+)(?:\s+([\s\S]*))?$/.exec(input.value.trim());
    if (!match && !picked) return false;
    if (picked && slashInput !== input) return true;
    const command = picked || slashCommands(input).find(([cmd]) => cmd.toLowerCase() === match[1].toLowerCase());
    const args = picked ? "" : match?.[2]?.trim();

    if (tabComplete && picked) {
      closeSlashMenu();
      fillSlash(input, `/${picked[0]} `);
      return true;
    }

    // Non-panel Agent command (e.g. /compact, /review, /workflow-authoring):
    // send directly through the normal pipeline.
    if (command?.[3]) {
      if (picked) {
        sendRawSlashCommand(input, `/${command[0]}`);
        return true;
      }
      closeSlashMenu();
      return false;
    }
    if (command?.[0] === "swarm") {
      closeSlashMenu();
      command[2](args || "");
      return true;
    }
    if (!command) {
      closeSlashMenu();
      return false;
    }
    closeSlashMenu();
    if (args && command[0] === "steer") {
      steer(null, args);
      return true;
    }
    if (args && command[0] === "queue") {
      fillSlash(input, args);
      handleSendPrompt(true);
      return true;
    }
    if (args) {
      if (input === promptInput) controls.setNotice(composerSid, "此命令不接受参数");
      else {
        const msgEl = subpanelPaneEl.querySelector("#new-chat-msg");
        if (msgEl) msgEl.textContent = "此命令不接受参数";
      }
      return true;
    }
    fillSlash(input, "");
    command[2]();
    return true;
  }

  function slashKey(input, e) {
    if (slashInput !== input || !slashItems.length || e.shiftKey) return false;
    if (!["ArrowDown", "ArrowUp", "Enter", "Tab", "Escape"].includes(e.key)) return false;
    e.preventDefault();
    e.stopPropagation();
    if (e.key === "Escape") closeSlashMenu(true);
    else if (e.key === "Enter") executeSlash(input, slashItems[slashActive]);
    else if (e.key === "Tab") executeSlash(input, slashItems[slashActive], { tabComplete: true });
    else {
      slashActive = (slashActive + (e.key === "ArrowDown" ? 1 : -1) + slashItems.length) % slashItems.length;
      renderSlashMenu();
    }
    return true;
  }

  // ===== @ Mention Menu (Real Agent plugins / MCP / extensions / skills + Hub plugins + agents + cached files) =====
  function ensureHubPluginsList() {
    if (hubPluginEnabledCache.ids && Date.now() - hubPluginEnabledCache.at < 30000) return;
    hubPluginEnabledCache.at = Date.now();
    api.pluginList?.()
      .then((rows) => {
        if (!Array.isArray(rows)) return;
        hubPluginEnabledCache.ids = new Set(rows.filter((r) => r && r.enabled !== false).map((r) => r.id));
        if (mentionInput && !mentionMenuEl.classList.contains("is-hidden")) maybeShowMentionMenu(mentionInput);
      })
      .catch(() => {});
  }

  function ensureAgentMentions(agent, cwd, input, sid) {
    const key = catalogKey(agent) || String(agent || "").trim().toLowerCase();
    if (!key) return [];
    const cacheKey = `${key}\0${cwd || ""}`;
    if (agentMentionCache.has(cacheKey)) return agentMentionCache.get(cacheKey);
    if (!agentMentionPending.has(cacheKey)) {
      agentMentionPending.add(cacheKey);
      api.herdrAgentMentions?.(key, cwd || null)
        .then((res) => {
          const rawItems = Array.isArray(res?.items) ? res.items : Array.isArray(res) ? res : [];
          const clean = rawItems
            .filter((it) => it && it.id)
            .map((it) => ({
              id: String(it.id).trim(),
              label: String(it.label || it.id).trim(),
              kind: MENTION_KIND_META[it.kind] ? it.kind : "plugin",
              desc: String(it.desc || "").trim(),
              source: String(it.source || "").trim(),
            }))
            .filter((it) => it.id);
          agentMentionCache.set(cacheKey, clean);
          if (mentionInput === input && !mentionDismissed && (input !== promptInput || composerSid === sid) && detectMentionToken(input)) {
            maybeShowMentionMenu(input);
          }
        })
        .catch(() => {
          agentMentionCache.set(cacheKey, []);
        })
        .finally(() => {
          agentMentionPending.delete(cacheKey);
        });
    }
    return [];
  }

  function cachedProjectFileMentions(cwd) {
    const files = new Set();
    const sid = composerSid;
    const addPath = (raw) => {
      if (typeof raw !== "string" || !raw.trim()) return;
      const rel = cwd ? changeRelativePath(cwd, raw) : raw.replace(/\\/g, "/");
      if (rel && rel.length <= 160 && !rel.includes("..")) files.add(rel);
    };
    if (sid) {
      const logs = store.herdr.logsBySession.get(sid) || [];
      for (const entry of logs) {
        if (Array.isArray(entry.tools)) {
          for (const t of entry.tools) {
            const args = t?.args || t?.input;
            if (args?.path) addPath(args.path);
            if (args?.file_path) addPath(args.file_path);
            if (Array.isArray(args?.files)) for (const f of args.files) if (f?.path) addPath(f.path);
          }
        }
        if (Array.isArray(entry.files)) for (const f of entry.files) if (f?.name) addPath(f.name);
      }
      const detail = (sid.startsWith("past:") ? detailsBySessionId : chatHistoryDetailBySessionId).get(sid);
      for (const turn of detail?.turns || []) {
        for (const b of turn.blocks || []) {
          if (b.block_type === "tool_use" && b.input_preview) {
            try {
              const obj = JSON.parse(b.input_preview);
              if (obj?.path) addPath(obj.path);
              if (obj?.file_path) addPath(obj.file_path);
              if (obj?.Path) addPath(obj.Path);
            } catch {
              // Ignore non-JSON previews.
            }
          }
        }
      }
    }
    return [...files].slice(0, 30).map((rel) => ({
      id: rel,
      label: rel,
      kind: "file",
      desc: "项目文件",
      source: "workspace",
    }));
  }

  function mentionCandidates(input) {
    const ctx = composerAgentContext(input);
    ensureHubPluginsList();
    const out = [];
    const seen = new Set();
    const push = (item) => {
      const k = `${item.kind}:${item.id.toLowerCase()}`;
      if (seen.has(k)) return;
      seen.add(k);
      out.push(item);
    };

    // 1. Real Agent plugins / MCP / extensions / skills first
    for (const item of ensureAgentMentions(ctx.agent, ctx.cwd, input, ctx.sid)) {
      push(item);
    }

    // 2. Enabled Astrism non-agent plugins (e.g. iris, magpie, aria2)
    for (const p of BUNDLED_PLUGINS || []) {
      const m = p?.manifest;
      if (!m || m.id.startsWith("agent-")) continue;
      if (hubPluginEnabledCache.ids && !hubPluginEnabledCache.ids.has(m.id)) continue;
      push({
        id: m.id,
        label: m.name || m.id,
        kind: "plugin",
        desc: m.description || "Hub 插件",
        source: "panel",
      });
    }

    // 3. Enabled Agents
    const enabledAgents = (agentsCatalog || []).filter((a) => a.enabled !== false);
    if (enabledAgents.length) {
      for (const a of enabledAgents) {
        const raw = String(a.agent_type || "").trim();
        const shortId = agentServiceKey(raw);
        if (!shortId) continue;
        push({
          id: shortId,
          label: agentDisplayName(raw, agentsCatalog),
          kind: "agent",
          desc: a.configured_model || "已启用代理",
          source: "agent",
        });
      }
    } else {
      for (const key of BUILTIN_AGENT_KEYS) {
        push({ id: key, label: agentDisplayName(key, agentsCatalog), kind: "agent", desc: "内置代理", source: "agent" });
      }
    }

    // 4. Cached project files
    for (const f of cachedProjectFileMentions(ctx.cwd)) {
      push(f);
    }

    return out;
  }

  function detectMentionToken(input) {
    const pos = typeof input.selectionStart === "number" ? input.selectionStart : input.value.length;
    const before = input.value.slice(0, pos);
    const m = /(^|\s)@([^\s@]*)$/.exec(before);
    if (!m) return null;
    const start = before.length - m[2].length - 1;
    return { start, end: pos, query: m[2] };
  }

  function renderMentionMenu() {
    if (!mentionItems.length || !mentionToken) return closeMentionMenu();
    const card = mentionInput?.closest(".harness-composer-card");
    if (card && mentionMenuEl.parentElement !== card) card.append(mentionMenuEl);
    const sig = JSON.stringify([mentionActive, mentionItems.map((it) => [it.kind, it.id, it.label, it.desc])]);
    if (sig !== mentionRenderedSig) {
      mentionRenderedSig = sig;
      let lastKind = "";
      const parts = [];
      mentionItems.forEach((item, i) => {
        const meta = MENTION_KIND_META[item.kind] || MENTION_KIND_META.plugin;
        if (item.kind !== lastKind) {
          lastKind = item.kind;
          parts.push(`<div class="mention-group-label">${escapeHtml(meta.group)}</div>`);
        }
        parts.push(
          `<button type="button" class="slash-item mention-item ${i === mentionActive ? "is-active" : ""}" role="option" aria-selected="${i === mentionActive}" data-mention-idx="${i}">
            <span class="slash-cmd">@${escapeHtml(item.id)}</span>
            <span class="slash-badge mention-badge--${escapeHtml(item.kind)}">${escapeHtml(meta.label)}</span>
            <span class="slash-desc">${escapeHtml(item.desc || item.source || item.label)}</span>
          </button>`,
        );
      });
      mentionMenuEl.innerHTML = parts.join("");
    }
    mentionMenuEl.classList.remove("is-hidden");
    mentionMenuEl.querySelector(".is-active")?.scrollIntoView({ block: "nearest" });
  }

  function maybeShowMentionMenu(input) {
    mentionInput = input;
    mentionDismissed = false;
    const token = detectMentionToken(input);
    if (!token) return closeMentionMenu();
    closeSlashMenu();
    mentionToken = token;
    const q = token.query.toLowerCase();
    mentionItems = mentionCandidates(input)
      .filter((it) => !q || it.id.toLowerCase().includes(q) || it.label.toLowerCase().includes(q) || it.desc.toLowerCase().includes(q))
      .sort((a, b) => {
        const ao = (MENTION_KIND_META[a.kind]?.order ?? 9) - (MENTION_KIND_META[b.kind]?.order ?? 9);
        if (ao !== 0) return ao;
        const ap = q ? (a.id.toLowerCase().startsWith(q) ? 0 : 1) - (b.id.toLowerCase().startsWith(q) ? 0 : 1) : 0;
        return ap;
      });
    if (mentionActive >= mentionItems.length) mentionActive = 0;
    renderMentionMenu();
  }

  function applyMention(input, item) {
    if (!input || !item) return;
    const token = mentionToken || detectMentionToken(input);
    if (!token) return closeMentionMenu();
    const insertion = `@${item.id} `;
    const before = input.value.slice(0, token.start);
    const after = input.value.slice(token.end);
    input.value = before + insertion + after;
    const caret = before.length + insertion.length;
    closeMentionMenu();
    input.focus();
    try {
      input.setSelectionRange(caret, caret);
    } catch {
      // Ignore if element cannot set selection.
    }
    if (input === promptInput) {
      setDraft(composerSid, input.value);
      controls.paint();
    } else {
      newChatDraft = input.value;
    }
  }

  function mentionKey(input, e) {
    if (mentionInput !== input || !mentionItems.length || e.shiftKey) return false;
    if (!["ArrowDown", "ArrowUp", "Enter", "Tab", "Escape"].includes(e.key)) return false;
    e.preventDefault();
    e.stopPropagation();
    if (e.key === "Escape") closeMentionMenu(true);
    else if (e.key === "Enter" || e.key === "Tab") applyMention(input, mentionItems[mentionActive]);
    else {
      mentionActive = (mentionActive + (e.key === "ArrowDown" ? 1 : -1) + mentionItems.length) % mentionItems.length;
      renderMentionMenu();
    }
    return true;
  }

  slashMenuEl.addEventListener("mousedown", (e) => e.preventDefault());
  slashMenuEl.addEventListener("click", (e) => {
    e.stopPropagation();
    const item = e.target.closest("[data-slash-idx]");
    if (item) executeSlash(slashInput, slashItems[Number(item.dataset.slashIdx)]);
  });
  mentionMenuEl.addEventListener("mousedown", (e) => e.preventDefault());
  mentionMenuEl.addEventListener("click", (e) => {
    e.stopPropagation();
    const item = e.target.closest("[data-mention-idx]");
    if (item) applyMention(mentionInput, mentionItems[Number(item.dataset.mentionIdx)]);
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

  // Live streaming turns: chat session id → pending entry being filled by
  // backend delta/progress events.
  function upsertStreamTool(entry, payload) {
    if (!Array.isArray(entry.tools)) entry.tools = [];
    const raw = payload.raw || {};
    const planSteps = !raw.isError && extractPlanSteps(raw.toolName, raw.args);
    if (planSteps) {
      const existingPlan = entry.parts.find((p) => p.kind === "plan");
      if (existingPlan) existingPlan.steps = planSteps;
      else entry.parts.push({ kind: "plan", steps: planSteps });
      return;
    }
    const id = String(raw.toolCallId || "");
    const phase = raw.phase === "end" ? "end" : raw.phase === "update" ? "update" : "start";
    const index = id ? entry.tools.findIndex((t) => t.toolCallId === id) : -1;
    let tool = index < 0 ? null : { ...entry.tools[index] };
    if (!tool) {
      tool = {
        toolCallId: id,
        toolName: String(raw.toolName || "tool"),
        args: raw.args ?? null,
        phase: "start",
        text: "",
      };
      entry.parts.push({kind:"tool", index:entry.tools.length});
      entry.tools.push(tool);
    } else {
      entry.tools[index] = tool;
    }
    tool.phase = phase;
    if (raw.args != null) tool.args = raw.args;
    if (Array.isArray(raw.files)) tool.files = raw.files;
    if (raw.toolName) tool.toolName = String(raw.toolName);
    if (phase !== "start") tool.text = String(payload.content ?? raw.text ?? tool.text);
    if (raw.durationMs != null) tool.durationMs = Number(raw.durationMs) || 0;
    if (raw.isError != null) tool.is_error = Boolean(raw.isError);
    if (typeof raw.diff === "string" && raw.diff) tool.diff = raw.diff;
  }

  function paintStream(stream, bubble) {
    const { entry } = stream;
    if (stream.view?.bubble !== bubble) {
      stream.view = {
        bubble,
        parts: bubble.querySelector("[data-stream-parts]"),
        body: bubble.querySelector("[data-stream-body]"),
        speed: bubble.querySelector("[data-stream-speed]"),
        nodes: [],
      };
    }
    const view = stream.view;
    view.body.hidden = !!entry.parts.length;
    let changesUpdated = false;
    const groups = new Set();
    entry.parts.forEach((part, i) => {
      const value = part.kind === "tool"
        ? entry.tools[part.index]
        : part.kind === "ui_widget"
          ? `${part.content}|${part.rev || 0}`
          : part.kind === "plan"
            ? JSON.stringify(normalizeTodoRows(part.steps))
            : part.text ?? part.steps;
      const old = view.nodes[i];
      if (old?.value === value) return;
      const bodies = [];
      const html = partHtml(part, entry.tools, bodies, true, sid);
      const fragment = timelineFragment(html || "<div></div>", bodies);
      const node = fragment.firstElementChild;
      if (old) {
        const details = node.querySelector("details");
        const previous = old.node.querySelector("details");
        if (details && previous) {
          details.open = previous.open;
          if (details.open) {
            showTimelineBody(details);
            const prevLog = previous.querySelector(".tl-log-collapse");
            const nextLog = details.querySelector(".tl-log-collapse");
            if (prevLog && nextLog) nextLog.open = prevLog.open;
          }
        }
        old.node.replaceWith(node);
      } else view.parts.append(node);
      hydrateIris(node, makeIrisHydrateOptions(sid));
      const command = part.kind === "tool" && node.querySelector(".tl-command");
      if (command) groupCommand(command, groups);
      view.nodes[i] = {value, node};
      if (part.kind === "tool" && value.phase === "end") changesUpdated = true;
    });
    groups.forEach(updateCommandSummary);
    const toolGroups = new Set();
    groupToolSteps(view.parts, toolGroups);
    view.parts.querySelectorAll(".tl-tool-group").forEach(g => toolGroups.add(g));
    toolGroups.forEach(updateToolGroupSummary);
    if (changesUpdated) {
      const changes = bubble.querySelector(".herdr-stream-changes");
      const cwd = projectForChanges(feed?.sid);
      changes.innerHTML = changeCards(entry.tools);
      prepareChangeButtons(changes, cwd);
      if (cwd) updateTurnChanges(cwd, extractTurnChanges(entry.tools, cwd, entry.content || ""), { autoFollow: true });
    }
    const livePlan = latestPlanFromEntry(entry);
    if (livePlan) paintPinnedPlan(livePlan, feed?.sid || store.herdr.selectedSessionId);
    if (view.speed.textContent !== entry.speed) view.speed.textContent = entry.speed;
  }

  // Accumulate deltas immediately, but perform at most one DOM/layout pass per frame.
  let logFrame = null;
  function streamRender(sid) {
    if (sid !== store.herdr.selectedSessionId || activeSubView !== "chat" || document.hidden ||
        !store.windowVisible || store.activeView !== "herdr" || logFrame !== null) return;
    logFrame = requestAnimationFrame(() => {
      logFrame = null;
      if (activeSubView !== "chat" || store.activeView !== "herdr" || !store.windowVisible) return;
      const current = store.herdr.selectedSessionId;
      if (!current || feed?.sid !== current) {
        renderConversation();
        return;
      }
      const stream = activeStreams.get(current);
      if (!stream) {
        if (!current.startsWith("chat-")) renderConversation();
        return;
      }
      const bubble = feed.rows.find((row) => row.entry === stream.entry)?.el;
      if (!bubble) return;
      const follow = nearBottom();
      paintStream(stream, bubble);
      if (follow) chatPaneEl.scrollTop = chatPaneEl.scrollHeight;
    });
  }

  api.listen("herdr-session-bound", ({payload}) => {
    if (bindNativeSession(payload?.session_id,payload?.agent_session_id)) {
      swarm?.sync();
      renderSidebar();
      notifyStore("herdr");
    }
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
        if (store.herdr.selectedSessionId === sidStr) controls.paint();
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
    if (!session || !payload.activity) return;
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

  async function refreshWorkspace(sequence) {
    const revision = sessionRevision;
    // Preload each agent's own CLI catalog; cached for the view lifetime.
    for (const agentType of agentCatalogPreloadKeys()) {
      if (!AGENT_CATALOG_CACHE.has(catalogKey(agentType))) {
        loadAgentCatalog(agentType).catch(() => {});
      }
    }
    agentSlashCache.clear();
    agentMentionCache.clear();
    if (slashInput && !slashInput.isConnected) closeSlashMenu();
    if (mentionInput && !mentionInput.isConnected) closeMentionMenu();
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
    const [sessionsRes, agentSessionsRes, nexusRes, activityRes, agentsRes] = await Promise.allSettled([
      checkConnection(sequence),
      api.herdrAgentList(),
      api.nexusLoadState(),
      api.scanHerdrActivity(),
      api.listAgents(),
    ]);
    if (sequence < appliedConnection) return;
    if (agentsRes.status === "fulfilled" && Array.isArray(agentsRes.value) && agentsRes.value.length) {
      agentsCatalog = agentsRes.value;
      store.herdr.agents = agentsRes.value;
    }
    if (nexusRes.status === "fulfilled" && nexusRes.value) applyNexusSnapshot(nexusRes.value);
    const freshTerminals = sessionsRes.status === "fulfilled" && Array.isArray(sessionsRes.value);
    if (freshTerminals) {
      store.herdr.sessions = sessionsRes.value;
      if (subscribedSessionId && !sessionsRes.value.some((s) => s.id === subscribedSessionId && s.is_live)) {
        subscribedSessionId = null;
        store.herdr.wsStatus = "idle";
        api.unsubscribeHerdrStream().catch(() => {});
      }
    }
    if (revision === sessionRevision && agentSessionsRes.status === "fulfilled" && Array.isArray(agentSessionsRes.value)) {
      const previous = new Map(store.herdr.agentSessions.map(s => [s.id,s]));
      store.herdr.agentSessions = agentSessionsRes.value.map(s => {
        const old = previous.get(s.id);
        // Once the CLI has identified this chat, a delayed registry
        // snapshot can never move it back to its startup placeholder.
        if (old && old.agent === s.agent && old.created_ms === s.created_ms &&
            old.agent_session_id && !old.agent_session_id.startsWith("hub-") &&
            (!s.agent_session_id || s.agent_session_id.startsWith("hub-"))) {
          return {...s, agent_session_id:old.agent_session_id};
        }
        migrateSession(old,s);
        return s;
      });
    }
    if (freshTerminals && activityRes.status === "fulfilled" && Array.isArray(activityRes.value)) {
      const activityById = new Map(activityRes.value.map((row) => [row.terminal, row]));
      for (const session of store.herdr.sessions) {
        const row = activityById.get(session.id);
        session.activity = row?.activity || "";
        if (row?.agent) session.agent = row.agent;
        if (row?.model) session.model = row.model;
      }
    }

    const hasOpenSubPopover = Boolean(
      subpanelPaneEl.querySelector(
        ".popover-select-menu:not(.is-hidden), .model-popover:not(.is-hidden), .telemetry-popover:not(.is-hidden)"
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
      (activeSubView === "chief" || activeSubView.startsWith("swarm:")) &&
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
    registryReady = true;
    const available = libraryRows().filter(r => !r.archived);
    const saved = resumeKey && !drafts.size && !activeStreams.size && !attachments.has(selId) &&
      available.find(r => r.key === resumeKey);
    const visible = new Set(available.map(r => r.sid));
    const firstChoice = saved?.sid || store.herdr.agentSessions.find(s => visible.has(s.id))?.id ||
      store.herdr.sessions.find(s => !isShellSession(s))?.id || null;

    if (firstChoice && (!selValid || saved && activeSubView === "chat")) {
      if (activeSubView === "chat") {
        await selectSession(firstChoice,true);
      } else {
        store.herdr.selectedSessionId = firstChoice;
        renderSidebar();
        if (refreshNewChatPicker) {
          renderSubpanel(activeSubView);
        } else if (
          (activeSubView === "chief" || activeSubView.startsWith("swarm:")) &&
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
        (activeSubView === "chief" || activeSubView.startsWith("swarm:")) &&
        !isOrchMounted
      ) {
        renderSubpanel(activeSubView);
      }
    }
    if (activeSubView.startsWith("swarm:") && (roomById(activeSubView.slice(6))?.hive || swarmCalls(store.nexus.swarm_rooms,activeSubView).length)) {
      subpanelPaneEl.__orchPaintSwarmFeed?.(true);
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

  function openChief() {
    if (chiefAvatarWrapEl) {
      chiefAvatarWrapEl.classList.remove("is-zooming");
      void chiefAvatarWrapEl.offsetWidth;
      chiefAvatarWrapEl.classList.add("is-zooming");
      setTimeout(() => chiefAvatarWrapEl.classList.remove("is-zooming"), 320);
    }
    switchSubView("chief");
    renderSidebar();
  }

  function openSwarmRoom(roomId) {
    if (!roomId) return;
    switchSubView(`swarm:${roomId}`);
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
          activeTitleEl.textContent = store.nexus.chief_name || "Stella";
          renderSubpanel("chief");
        }
        notifyStore("nexus");
      },
    });
  });

  function roomById(id) { return store.nexus.swarm_rooms?.find(r => r.id === id); }
  function mergeHive(room) {
    const old = roomById(room.id);
    if (!old) store.nexus.swarm_rooms.unshift(room);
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
    const session = origin && origin !== "chief" && !origin.startsWith("swarm:") ? sessionFor(origin) : null;
    const enabled = getEnabledAgents();
    const match = session?.agent && enabled.find(a => a.agent_type === session.agent || a.agent_type === catalogKey(session.agent));
    return match?.agent_type || selectedNewChatAgent || enabled[0]?.agent_type || session?.agent || "";
  }
  function defaultHiveDir(origin) {
    const group = origin?.startsWith("swarm:");
    if (group) return roomById(origin.slice(6))?.project_dir || projectFolders[0]?.path || "";
    const session = origin && origin !== "chief" ? sessionFor(origin) : null;
    return session?.cwd || selectedLocalProject() || projectFolders[0]?.path || "";
  }
  async function runAutonomousLaunch({ goal, cwd, leadAgent, origin, input, original }) {
    const cleanGoal = String(goal || "").trim();
    const cleanCwd = String(cwd || "").trim();
    if (!cleanGoal) throw new Error("请输入任务目标。");
    if (!cleanCwd) throw new Error("请先选择项目目录。");
    const group = origin?.startsWith("swarm:");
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
        ? (roomById(origin.slice(6))?.title || "群聊")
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
      swarm.open(room.id, "board");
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
    if (origin.startsWith("swarm:")) {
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
    if (!isSwarmPluginActive() || !canUseSwarmSlash()) {
      notifyHiveLaunch(origin, input, "Galaxia 插件已停用或未启用 /galaxia 命令，请在插件面板中开启。");
      return;
    }
    const original = input?.value;
    const cleanGoal = String(initial || "").trim();
    const group = origin?.startsWith("swarm:");
    const fresh = !origin;
    const sid = fresh ? NEW_FILES : origin;
    if (input && !group && attachments.has(sid)) {
      return attachments.warn(sid, "蜂巢不接收聊天附件，请先移除或发到单人对话。");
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

  newSwarmBtn?.addEventListener("click", () => {
    openNewSwarmModal({
      agentSvgFn: (t) => agentSvg(t, customAgentIconByType),
      projectFolders,
      getAgentModelOptions: (agentType) => catalogModelOptions(agentType),
      ensureAgentCatalog: (agentType) => ensureAgentCatalog(agentType),
      isAgentCatalogLoaded: (agentType) => isAgentCatalogLoaded(agentType),
      onCreated: (roomId) => {
        renderOrchestratorSidebar();
        if (roomId) openSwarmRoom(roomId);
      },
    });
  });

  swarmListEl?.addEventListener("click", async (e) => {
    const delBtn = e.target.closest("[data-swarm-del]");
    if (delBtn) {
      e.stopPropagation();
      const rid = delBtn.dataset.swarmDel;
      const room = roomById(rid);
      if (room?.hive && (hiveBusy(room) || !(await showConfirmDialog({
        title: "删除蜂巢记录",
        message: "删除此蜂巢的任务与看板记录？不会撤销项目改动。",
        confirmLabel: "删除",
        danger: true,
      })))) return;
      const nextState = await api.swarmDeleteRoom(rid);
      applyNexusSnapshot(nextState);
      if (activeSubView === `swarm:${rid}`) {
        switchSubView("chief");
      } else {
        renderOrchestratorSidebar();
      }
      notifyStore("nexus");
      return;
    }
    const row = e.target.closest("[data-swarm-room]");
    if (row) openSwarmRoom(row.dataset.swarmRoom);
  });

  api.listen("nexus-brain-delta", ({ payload }) => {
    if (!store.nexus.thinking || !payload) return;
    if (payload.reset) {
      store.nexus.streamingText = "";
    } else if (typeof payload.accumulated === "string") {
      store.nexus.streamingText = payload.accumulated;
    } else if (typeof payload.delta === "string") {
      store.nexus.streamingText += payload.delta;
    }
    if (activeSubView === "chief") {
      if (typeof subpanelPaneEl.__orchPaintFeed === "function") {
        subpanelPaneEl.__orchPaintFeed();
      } else {
        renderSubpanel("chief");
      }
    }
  });

  api.listen("nexus-brain-tool", ({ payload }) => {
    if (!store.nexus.thinking || !payload) return;
    const list = Array.isArray(store.nexus.streamingTools) ? [...store.nexus.streamingTools] : [];
    const id = String(payload.id || "");
    const item = {
      id,
      name: String(payload.name || ""),
      label: String(payload.label || payload.name || "只读工具"),
      summary: String(payload.summary || ""),
      status: String(payload.status || "running"),
      detail: payload.detail ? String(payload.detail) : "",
    };
    const idx = id ? list.findIndex((t) => t.id === id) : -1;
    if (idx >= 0) list[idx] = item;
    else list.push(item);
    store.nexus.streamingTools = list;
    if (activeSubView === "chief") {
      if (typeof subpanelPaneEl.__orchPaintFeed === "function") {
        subpanelPaneEl.__orchPaintFeed();
      } else {
        renderSubpanel("chief");
      }
    }
  });

  api.listen("swarm-delta", ({ payload }) => {
    if (!payload || !payload.room_id || (!payload.member_id && !payload.agent_type)) return;
    const rid = payload.room_id;
    const key = payload.member_id || payload.agent_type;
    if (!store.nexus.swarmStreaming) store.nexus.swarmStreaming = {};
    if (!store.nexus.swarmStreaming[rid]) store.nexus.swarmStreaming[rid] = {};
    if (payload.done) {
      delete store.nexus.swarmStreaming[rid][key];
    } else if (typeof payload.accumulated === "string") {
      store.nexus.swarmStreaming[rid][key] = payload.accumulated;
    } else if (typeof payload.delta === "string") {
      store.nexus.swarmStreaming[rid][key] = (store.nexus.swarmStreaming[rid][key] || "") + payload.delta;
    }
    if (activeSubView === `swarm:${rid}`) {
      // Deltas arrive per token burst; repainting the whole feed each time
      // starves the main thread during long turns. Cap at ~4 fps.
      const now = Date.now();
      if (now - (swarmFeedLastPaint || 0) < 250) {
        clearTimeout(swarmFeedPaintTimer);
        swarmFeedPaintTimer = setTimeout(() => {
          swarmFeedPaintTimer = null;
          if (activeSubView === `swarm:${rid}` && typeof subpanelPaneEl.__orchPaintSwarmFeed === "function") {
            subpanelPaneEl.__orchPaintSwarmFeed();
          }
        }, 260);
      } else {
        swarmFeedLastPaint = now;
        if (typeof subpanelPaneEl.__orchPaintSwarmFeed === "function") {
          subpanelPaneEl.__orchPaintSwarmFeed();
        } else {
          renderSubpanel(activeSubView);
        }
      }
    }
  });

  let swarmFeedLastPaint = 0;
  let swarmFeedPaintTimer = null;

  function upsertDelegateFeed(payload) {
    if (!Array.isArray(store.nexus.delegateFeed)) store.nexus.delegateFeed = [];
    const feed = store.nexus.delegateFeed;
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
    notifyStore("nexus");
    if (activeSubView.startsWith("swarm:")) {
      if (typeof subpanelPaneEl.__orchPaintSwarmFeed === "function") {
        subpanelPaneEl.__orchPaintSwarmFeed();
      } else {
        renderSubpanel(activeSubView);
      }
    }
  });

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
    const widgetPart = {
      kind: "ui_widget",
      id: String(payload.widget_id || `ui-${Date.now()}`),
      title: String(payload.title || "").trim(),
      tier: String(payload.tier || (payload.html ? "boost" : "light")).toLowerCase(),
      content,
      spec: payload.spec ?? null,
      markup: typeof payload.markup === "string" ? payload.markup : "",
      html: typeof payload.html === "string" ? payload.html : "",
      timestamp_ms: Number(payload.timestamp_ms) || Date.now(),
      rev: 0,
    };
    const stream = activeStreams.get(sid);
    if (stream?.entry) {
      stream.entry.parts = upsertUiWidgetPart(stream.entry.parts, widgetPart);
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

  api.listen("hub-nexus-updated", ({ payload }) => {
    if (!payload) return;
    if (!store.nexus.thinking) {
      applyNexusSnapshot(payload);
      renderOrchestratorSidebar();
    } else if (Array.isArray(payload.swarm_rooms)) {
      mergeHiveRoomsSnapshot(payload.swarm_rooms);
    }
    highlightActiveHiveFromUpdate();
    scheduleSidebar();
    if (activeSubView === "chat") renderConversation();
    if (!store.nexus.thinking && (activeSubView === "chief" || activeSubView.startsWith("swarm:"))) {
      const hasOpenPopover = Boolean(
        subpanelPaneEl.querySelector(".popover-select-menu:not(.is-hidden)")
      );
      const editingInSub = Boolean(
        document.activeElement &&
        subpanelPaneEl.contains(document.activeElement) &&
        document.activeElement.matches("input, textarea")
      );
      if (hasOpenPopover || editingInSub) {
        if (typeof subpanelPaneEl.__orchPaintSwarmFeed === "function" && activeSubView.startsWith("swarm:")) {
          subpanelPaneEl.__orchPaintSwarmFeed();
        } else if (typeof subpanelPaneEl.__orchPaintFeed === "function" && activeSubView === "chief") {
          subpanelPaneEl.__orchPaintFeed();
        }
      } else {
        renderSubpanel(activeSubView);
      }
    }
    notifyStore("nexus");
  });

  async function copyTextToClipboard(text) {
    const value = String(text ?? "");
    if (!value) return false;
    try {
      const invoke = window.__TAURI__?.core?.invoke;
      if (invoke) {
        await invoke("hub_copy_text", { text: value });
        return true;
      }
    } catch {
      // fall through to browser clipboard
    }
    try {
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(value);
        return true;
      }
    } catch {
      // fall through to execCommand
    }
    try {
      const ta = document.createElement("textarea");
      ta.value = value;
      ta.style.position = "fixed";
      ta.style.opacity = "0";
      document.body.appendChild(ta);
      ta.focus();
      ta.select();
      const ok = document.execCommand("copy");
      ta.remove();
      return ok;
    } catch {
      return false;
    }
  }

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

  chatPaneEl.addEventListener("click", async (e) => {
    const earlier = e.target.closest("[data-load-earlier]");
    if (earlier) { await loadEarlier(earlier); return; }
    const localLink = e.target.closest(".md-local-link[data-local-path]");
    if (localLink) {
      const path = localLink.dataset.localPath || "";
      if (!path) return;
      const sid = feed?.sid;
      const cwd = projectForChanges(sid);
      const relative = changeRelativePath(cwd, path);
      try {
        if (relative && cwd) {
          await openProjectFiles(cwd, relative);
        } else {
          const copied = await copyTextToClipboard(path);
          controls?.setNotice?.(copied ? `已复制路径：${path}` : "无法打开此路径");
        }
      } catch {
        const copied = await copyTextToClipboard(path);
        controls?.setNotice?.(copied ? `无法预览，已复制路径：${path}` : "无法打开此路径");
      }
      return;
    }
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
      await copyMessage(codeBtn, codeBtn.closest(".md-code-block")?.querySelector("pre code")?.textContent);
      return;
    }
    const root = e.target.closest(".turn-user, .turn-assistant, .msg-error");
    if (!root) return;
    const row = messageRow(root);
    if (!row) return;
    const copyBtn = e.target.closest("[data-msg-copy]");
    if (copyBtn) {
      const raw = row.turn ? turnText(row.turn) : row.entry?.content;
      const assistant = row.turn?.role === "assistant" || ["assistant","message"].includes(row.entry?.kind);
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
    } else if (e.target.closest("[data-iris-enhance]")) {
      const raw = row.turn ? turnText(row.turn) : row.entry?.content;
      const clean = String(assistantContent(raw).text || "").trim();
      if (!clean) return;
      const excerpt = clean.length > 2400 ? clean.slice(0, 2400) + "\n…" : clean;
      const enhancePrompt = `请使用 \`iris_render(tier="boost", title="...", html="...")\`（若无 MCP 工具则输出 \`\`\`iris-boost 代码块），将下面这条回复转化为简洁、可交互、自适应深浅色主题的 Iris Boost HTML 可视化卡片：\n\n${excerpt}`;
      dispatchIrisPrompt(feed?.sid, enhancePrompt);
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

  function swarmScope() {
    const sid=activeSubView==="chat" && store.herdr.selectedSessionId;
    const session=sid && sessionFor(sid);
    const term=sid && !session && store.herdr.sessions.find(t=>t.id===sid);
    const info=term && transcriptInfoBySessionId.get(sid);
    const room=activeSubView.startsWith("swarm:") && roomById(activeSubView.slice(6));
    const origin=room || activeSubView==="chief" ? activeSubView : term ? "terminal:"+sid : sid || null;
    const key=session ? conversationKey(session,sid) :
      info?.session_id ? catalogKey(term.agent)+":"+info.session_id : sid;
    const title=session ? conversationTitle(session,sid) :
      room?.title || term?.title || (activeSubView==="new_chat" ? "新对话" : activeTitleEl.textContent || "Swarm");
    const sources=new Map();
    function add(owner,name,cwd) {
      if (memberGroups.has(owner)) sources.set(owner,{key:owner,title:name,cwd});
    }
    if (key) add(key,title,session?.cwd || term?.project);
    if (room) for (const m of room.members || []) {
      if (m.agent_session_id) add(catalogKey(m.agent_type)+":"+m.agent_session_id,m.display_name,room.project_dir);
    }
    const calls=origin ? swarmCalls(store.nexus.swarm_rooms,origin) : [];
    const total=[...sources.keys()].reduce((n,k)=>n+memberCounts.get(k),room?.members?.length || 0)
      +calls.reduce((n,r)=>n+(r.members?.length || 0),0);
    return {
      owner:origin || activeSubView,title,total,origin,cwd:session?.cwd || term?.project || "",canQuote:!!session || !!room && !room.hive,
      runs:()=>[
        ...(room ? [room.hive ? room : groupRun(room)] : []),
        ...Array.from(sources.values(),source=>nativeRun(source,memberGroups.get(source.key),
          agent=>agentDisplayName(agent,agentsCatalog))),
        ...calls,
      ],
    };
  }

  swarm=installSwarmPanel(container,{
    scope:swarmScope, avatar:type=>agentSvg(type,customAgentIconByType),
    markdown:renderSafeMarkdown, stamp:formatSessionStamp, showBody:showTimelineBody,
    transcript(turns) {
      const bodies=[];
      const html=turns.map((turn,i)=>{
        const prev=i>0 && turns[i-1]?.role==="user" ? turnText(turns[i-1]) : "";
        return renderTurnHtml(turn,bodies,false,{afterSkillCommand:isSkillCommandText(prev)});
      }).join("");
      const fragment=timelineFragment(html,bodies);
      hydrateIris(fragment, makeIrisHydrateOptions(swarmScope()?.key || ""));
      fragment.querySelectorAll(".msg-actions").forEach(el=>el.remove());
      return fragment;
    },
    quote:quoteReference,
    openStarmap(roomId) {
      const targetId = roomId || (store.nexus.swarm_rooms || []).find((r) => r.hive)?.id || (store.nexus.swarm_rooms || [])[0]?.id;
      swarm?.close({ restore: false });
      if (targetId) openSwarmRoom(targetId);
      else openChief();
    },
    copyCode:btn=>copyMessage(btn,btn.closest(".md-code-block")?.querySelector("pre code")?.textContent),
    refresh:()=>{historyLoadedAt=0;return refresh();},
    update(room) {
      mergeHive(room);
      if (activeSubView==="chat") renderConversation();
      else if (activeSubView.startsWith("swarm:")) subpanelPaneEl.__orchPaintSwarmFeed?.();
    },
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

  syncSwarmPluginUi();

  function openProject(path) {
    rememberDir(path);
    renderSidebar();
    openFolderChat(folderId(path));
  }
  return { refresh, openSwarmPanel:()=>{ if (isSwarmPluginActive()) swarm.open(); }, selectSession:openById, switchToNewChat, openChief, openSwarmRoom, renderConversation, quickEntries:library.quickEntries };
}
