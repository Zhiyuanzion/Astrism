import { getPluginModule, pluginAction } from "../plugins/services.js";
import { bindPaneGrip } from "./project-resize.js";
import { createSourceEditor, projectDrafts } from "./project-editor.js";
import { api } from "../api.js";
import { formatTime as formatTimeHmS, subscribeStore } from "../store.js";
import { getService } from "../plugins/services.js";
import { changeRelativePath, renderDiffElement } from "./herdr-changes.js";
import { isProMode } from "../ui-prefs.js";

import { localFilePath, absoluteFilePath, openFileContextMenu, appendFileActions, releaseFilePreview, renderFileContent } from "./file-preview.js";
import { getActiveSideBrowser } from "./side-browser.js";

// Two independent IDE panels:
// 1. #project-files-dock   — full-height right-hand project file tree + Iris architecture graph tab
// 2. #code-preview-panel   — standalone workspace side pane (same level as #galaxia-panel)
//    with live code editor, Trail Live Edit Follow banner, live inline diff & Agent notes.
const mountIrisArch = (...args) => getPluginModule("iris", "iris-arch")?.mountIrisArch(...args);
const openArchModal = pluginAction("iris", "iris-arch", "openArchModal");

const granted = new Map();
const changesByRoot = new Map(); // Map<rootLower, Map<relLower, changeRec>>
const preEditSnapshots = new Map(); // Map<`${rootLower}::${relLower}`, { text, atMs }>
const editIntents = new Map(); // Map<`${rootLower}::${relLower}`, intentObj>
const followTimers = new Map(); // Map<`${rootLower}::${relLower}`, number[]>
const followButtons = new Set();
let activeDock = null;
let activePreview = null;
let intentSequence = 0;
const following = () => !!getService("trail")?.following();

function syncFollowButtons() {
  const followMode = following();
  for (const btn of followButtons) {
    btn.hidden = !getService("trail");
    btn.classList.toggle("is-on", followMode);
    btn.setAttribute("aria-pressed", String(followMode));
    btn.textContent = "Trail 实时跟随";
    btn.title = followMode
      ? "Trail 实时跟随已开启：Agent 修改文件时自动跳转并高亮原因（点击关闭）"
      : "Trail 实时跟随已关闭（点击开启）";
  }
}

subscribeStore(topic => {
  if (topic === "plugins" || topic === "plugin:trail") syncFollowButtons();
});
window.addEventListener("trail:sync", syncFollowButtons);
export function resetTrailIntents() {
  intentSequence++;
  for (const timers of followTimers.values()) timers.forEach(clearTimeout);
  followTimers.clear();
  editIntents.clear();
  preEditSnapshots.clear();
  activePreview?.refreshBanner();
}
window.addEventListener("trail:stop", () => {
  resetTrailIntents();
  syncFollowButtons();
});

function createFollowToggleButton() {
  const btn = node("button", "Trail 实时跟随", "iris-follow-btn");
  btn.type = "button";
  btn.onclick = () => getService("trail")?.setFollow(!following());
  followButtons.add(btn);
  syncFollowButtons();
  return btn;
}

function intentKey(rootKey, relPath) {
  return `${rootKey.toLowerCase()}::${String(relPath || "").toLowerCase()}`;
}

// Fast bounded line-based LCS diff comparing pre-edit snapshot vs current content.
function computeLineDiff(oldText, newText) {
  const a = String(oldText ?? "").replace(/\r\n/g, "\n").split("\n");
  const b = String(newText ?? "").replace(/\r\n/g, "\n").split("\n");
  if (a.length === b.length && a.every((v, i) => v === b[i])) {
    return { ops: [], added: 0, removed: 0, identical: true };
  }

  let prefix = 0;
  const maxPrefix = Math.min(a.length, b.length);
  while (prefix < maxPrefix && a[prefix] === b[prefix]) prefix++;

  let suffix = 0;
  while (
    suffix < a.length - prefix &&
    suffix < b.length - prefix &&
    a[a.length - 1 - suffix] === b[b.length - 1 - suffix]
  ) {
    suffix++;
  }

  const aMid = a.slice(prefix, a.length - suffix);
  const bMid = b.slice(prefix, b.length - suffix);
  const ops = [];
  for (let i = 0; i < prefix; i++) {
    ops.push({ type: "eq", text: a[i], oldLine: i + 1, newLine: i + 1 });
  }

  let added = 0;
  let removed = 0;

  if (aMid.length * bMid.length <= 160_000) {
    const m = aMid.length;
    const n = bMid.length;
    const dp = new Uint32Array((m + 1) * (n + 1));
    const stride = n + 1;
    for (let i = m - 1; i >= 0; i--) {
      for (let j = n - 1; j >= 0; j--) {
        if (aMid[i] === bMid[j]) dp[i * stride + j] = dp[(i + 1) * stride + (j + 1)] + 1;
        else {
          const down = dp[(i + 1) * stride + j];
          const right = dp[i * stride + (j + 1)];
          dp[i * stride + j] = down >= right ? down : right;
        }
      }
    }
    let i = 0;
    let j = 0;
    while (i < m && j < n) {
      if (aMid[i] === bMid[j]) {
        ops.push({ type: "eq", text: aMid[i], oldLine: prefix + i + 1, newLine: prefix + j + 1 });
        i++;
        j++;
      } else if (dp[(i + 1) * stride + j] >= dp[i * stride + (j + 1)]) {
        ops.push({ type: "del", text: aMid[i], oldLine: prefix + i + 1, newLine: null });
        removed++;
        i++;
      } else {
        ops.push({ type: "add", text: bMid[j], oldLine: null, newLine: prefix + j + 1 });
        added++;
        j++;
      }
    }
    while (i < m) {
      ops.push({ type: "del", text: aMid[i], oldLine: prefix + i + 1, newLine: null });
      removed++;
      i++;
    }
    while (j < n) {
      ops.push({ type: "add", text: bMid[j], oldLine: null, newLine: prefix + j + 1 });
      added++;
      j++;
    }
  } else {
    for (let i = 0; i < aMid.length; i++) {
      ops.push({ type: "del", text: aMid[i], oldLine: prefix + i + 1, newLine: null });
      removed++;
    }
    for (let j = 0; j < bMid.length; j++) {
      ops.push({ type: "add", text: bMid[j], oldLine: null, newLine: prefix + j + 1 });
      added++;
    }
  }

  for (let i = 0; i < suffix; i++) {
    const oldIdx = a.length - suffix + i;
    const newIdx = b.length - suffix + i;
    ops.push({ type: "eq", text: a[oldIdx], oldLine: oldIdx + 1, newLine: newIdx + 1 });
  }

  return { ops, added, removed, identical: false };
}

function scheduleIntentFollowReload(root, rel) {
  const k = intentKey(root, rel);
  const prev = followTimers.get(k);
  if (prev) prev.forEach((t) => clearTimeout(t));
  const timers = [450, 1400].map((delay) =>
    setTimeout(() => {
      if (delay === 1400) followTimers.delete(k);
      if (!following()) return;
      if (activePreview && activePreview.key === root.toLowerCase()) {
        if (activePreview.getCurrentFile().toLowerCase() === rel.toLowerCase()) {
          void activePreview.openFile(rel, { silent: true, preserveViewMode: true });
        }
      }
    }, delay)
  );
  followTimers.set(k, timers);
}

export async function handleTrailIntent(payload, isCurrent) {
  if (!payload || !payload.path) return;
  const root = localPath(payload.cwd);
  const rel = changeRelativePath(root, payload.path);
  if (!root || !rel) return;
  const rKey = root.toLowerCase();
  const k = intentKey(rKey, rel);

  const lineStart = Number.isFinite(Number(payload.line_start)) && Number(payload.line_start) >= 1
    ? Math.floor(Number(payload.line_start))
    : null;
  const lineEnd = Number.isFinite(Number(payload.line_end)) && Number(payload.line_end) >= 1
    ? Math.floor(Number(payload.line_end))
    : lineStart;

  const intent = {
    rel,
    lineStart,
    lineEnd: lineEnd && lineStart && lineEnd >= lineStart ? lineEnd : lineStart,
    reason: String(payload.reason || "").trim(),
    agent: String(payload.agent || "agent").trim(),
    atMs: Number(payload.at_ms) || Date.now(),
    source: String(payload.source || "mcp"),
  };
  const seq = ++intentSequence;
  if (editIntents.size >= 32 && !editIntents.has(k)) {
    const oldest = editIntents.keys().next().value;
    editIntents.delete(oldest);
    preEditSnapshots.delete(oldest);
  }
  editIntents.set(k, intent);

  // Capture pre-edit snapshot once per intent window so we can show live inline diff.
  if (following() && !preEditSnapshots.has(k)) {
    const existingText =
      activePreview &&
      activePreview.key === rKey &&
      activePreview.getCurrentFile().toLowerCase() === rel.toLowerCase()
        ? activePreview.getCurrentText()
        : null;
    if (typeof existingText === "string") {
      preEditSnapshots.set(k, { text: existingText, atMs: Date.now() });
    } else {
      try {
        const token = await ensureToken(root);
        const snap = await api.projectFilesPreview(token, rel);
        if (isCurrent() && editIntents.get(k) === intent && !snap?.truncated && snap?.kind === "text" && typeof snap.text === "string" && !preEditSnapshots.has(k)) {
          preEditSnapshots.set(k, { text: snap.text, atMs: Date.now() });
        }
      } catch {
        // File might not exist yet (e.g. newly created file).

      }
    }
  }

  if (seq !== intentSequence || !isCurrent()) return;
  if (!following()) {
    if (activePreview && activePreview.key === rKey && activePreview.getCurrentFile().toLowerCase() === rel.toLowerCase()) {
      activePreview.refreshBanner();
    }
    return;
  }

  await openCodePreview(root, rel, { fromIntent: true });
  if (seq !== intentSequence || !isCurrent() || !following()) return;
  if (activeDock && activeDock.key === rKey) {
    void activeDock.revealInTree(rel);
  }
  scheduleIntentFollowReload(root, rel);
}



const localPath = localFilePath;

function node(tag, value, className) {
  const el = document.createElement(tag);
  if (value != null) el.textContent = value;
  if (className) el.className = className;
  return el;
}

function sizeOf(n) {
  if (n < 1024) return n + " B";
  if (n < 1024 ** 2) return (n / 1024).toFixed(1) + " KB";
  return (n / 1024 ** 2).toFixed(1) + " MB";
}

function fileBadge(name) {
  const ext = name.includes(".") ? name.split(".").pop().toLowerCase() : "";
  if (["rs", "go", "c", "cpp", "h", "hpp", "zig"].includes(ext)) return { cls: "is-sys", tag: ext };
  if (["js", "mjs", "cjs", "jsx", "ts", "tsx"].includes(ext)) return { cls: "is-js", tag: ext };
  if (["css", "scss", "less", "html", "svg", "vue", "svelte"].includes(ext)) return { cls: "is-web", tag: ext };
  if (["json", "toml", "yaml", "yml", "xml", "ini"].includes(ext)) return { cls: "is-cfg", tag: ext };
  if (["md", "txt", "rst", "pdf", "docx", "xlsx", "pptx", "doc", "xls", "ppt"].includes(ext)) return { cls: "is-doc", tag: ext };
  if (["png", "jpg", "jpeg", "webp", "gif", "ico", "bmp", "avif"].includes(ext)) return { cls: "is-img", tag: ext };
  if (["py", "sh", "ps1", "bat", "cmd"].includes(ext)) return { cls: "is-script", tag: ext };
  return { cls: "is-plain", tag: "" };
}

function changeShortCode(kind) {
  if (kind === "新增") return { code: "A", cls: "is-add" };
  if (kind === "删除") return { code: "D", cls: "is-del" };
  return { code: "M", cls: "is-mod" };
}

function folderSvg(open) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 16 16");
  svg.setAttribute("width", "14");
  svg.setAttribute("height", "14");
  svg.setAttribute("fill", "none");
  svg.setAttribute("aria-hidden", "true");
  svg.classList.add("pf-icon-folder");
  const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
  path.setAttribute("stroke", "currentColor");
  path.setAttribute("stroke-width", "1.3");
  path.setAttribute("stroke-linejoin", "round");
  path.setAttribute(
    "d",
    open
      ? "M1.75 4.25A1.25 1.25 0 0 1 3 3h2.8l1.2 1.5H13a1.25 1.25 0 0 1 1.25 1.25v.5H3.1l-1.35 6.5V4.25Zm1.4 2.5h11.1l-1.1 5.25a1 1 0 0 1-.98.75H2.85a.9.9 0 0 1-.88-1.1l1.18-4.9Z"
      : "M1.75 4.25A1.25 1.25 0 0 1 3 3h2.8l1.2 1.5H13A1.25 1.25 0 0 1 14.25 5.75v6A1.25 1.25 0 0 1 13 13H3a1.25 1.25 0 0 1-1.25-1.25v-7.5Z"
  );
  svg.append(path);
  return svg;
}

function fileSvg() {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 16 16");
  svg.setAttribute("width", "14");
  svg.setAttribute("height", "14");
  svg.setAttribute("fill", "none");
  svg.setAttribute("aria-hidden", "true");
  svg.classList.add("pf-icon-file");
  const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
  path.setAttribute("stroke", "currentColor");
  path.setAttribute("stroke-width", "1.3");
  path.setAttribute("stroke-linejoin", "round");
  path.setAttribute("d", "M3.5 2.25h5.75L12.5 5.5v8.25H3.5V2.25Zm5.5 0v3.5h3.5");
  svg.append(path);
  return svg;
}

function hint(parent, text) {
  parent.replaceChildren(node("p", text, "pf-hint"));
}

export async function ensureToken(root) {
  const key = root.toLowerCase();
  const cached = granted.get(key);
  if (cached) return cached;
  const grant = await api.projectFilesPick(root);
  if (!grant || !grant.token || localPath(grant.root).toLowerCase() !== key) {
    if (grant?.token) await api.projectFilesRevoke(grant.token).catch(() => {});
    throw new Error("无法打开该项目目录");
  }
  granted.set(key, grant.token);
  return grant.token;
}

// Lightweight safe DOM syntax tokenizer (zero innerHTML, XSS-safe)
const CODE_KEYWORDS = new Set([
  "import", "export", "from", "default", "const", "let", "var", "function", "async", "await",
  "return", "if", "else", "for", "while", "switch", "case", "break", "continue", "try", "catch",
  "finally", "throw", "new", "class", "extends", "typeof", "instanceof", "true", "false", "null",
  "undefined", "fn", "pub", "use", "mod", "struct", "enum", "impl", "trait", "match", "mut", "ref",
  "self", "Self", "crate", "super", "where", "in", "as", "type", "interface", "def", "lambda",
  "yield", "with", "pass", "None", "True", "False", "package", "func", "go", "defer", "select",
]);

function appendHighlightedLine(parent, text, ext) {
  if (!text) return;
  const isCode = !["txt", "log", "csv"].includes(ext);
  if (!isCode || text.length > 600) {
    parent.append(document.createTextNode(text));
    return;
  }
  const tokenRe = /(\/\/.*$|#.*$|\/\*.*?\*\/|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`|\b\d+(?:\.\d+)?\b|\b[A-Za-z_][A-Za-z0-9_]*\b)/g;
  let last = 0;
  let m;
  while ((m = tokenRe.exec(text)) !== null) {
    if (m.index > last) parent.append(document.createTextNode(text.slice(last, m.index)));
    const tok = m[0];
    let cls = "";
    if (tok.startsWith("//") || tok.startsWith("/*") || (tok.startsWith("#") && ["py", "sh", "yaml", "yml", "toml", "ps1"].includes(ext))) {
      cls = "tok-cmt";
    } else if (tok.startsWith('"') || tok.startsWith("'") || tok.startsWith("`")) {
      cls = "tok-str";
    } else if (/^\d/.test(tok)) {
      cls = "tok-num";
    } else if (CODE_KEYWORDS.has(tok)) {
      cls = "tok-kw";
    } else if (/^[A-Z][A-Za-z0-9_]*$/.test(tok)) {
      cls = "tok-type";
    }
    if (cls) parent.append(node("span", tok, cls));
    else parent.append(document.createTextNode(tok));
    last = m.index + tok.length;
  }
  if (last < text.length) parent.append(document.createTextNode(text.slice(last)));
}

function resolveChangeHighlights(text, change) {
  const addedLines = new Set(change?.addedLines ? [...change.addedLines] : []);
  const removedBefore = new Map();
  if (change?.removedBefore) {
    for (const [k, v] of change.removedBefore.entries()) removedBefore.set(k, [...v]);
  }
  if (!addedLines.size && Array.isArray(change?.snippets) && change.snippets.length) {
    const normalized = text.replace(/\r\n/g, "\n");
    for (const sn of change.snippets) {
      const needle = String(sn.next || "").replace(/\r\n/g, "\n").trim();
      if (!needle) continue;
      const idx = normalized.indexOf(needle);
      if (idx < 0) continue;
      const startLine = normalized.slice(0, idx).split("\n").length;
      const span = needle.split("\n").length;
      for (let i = 0; i < span; i++) addedLines.add(startLine + i);
      if (sn.old) {
        const oldLines = String(sn.old).replace(/\r\n/g, "\n").split("\n").slice(0, 8);
        if (oldLines.length) {
          const prev = removedBefore.get(startLine) || [];
          prev.push(...oldLines);
          removedBefore.set(startLine, prev);
        }
      }
    }
  }
  if (!addedLines.size && (change?.kind === "新增" || change?.kind === "写入")) {
    const total = text.replace(/\r\n/g, "\n").split("\n").length;
    for (let i = 1; i <= total; i++) addedLines.add(i);
  }
  return { addedLines, removedBefore };
}

function renderIrisEditBanner(intent, relPath, liveDiff, viewMode, { onToggleDiff, onJump, onDismiss }) {
  const banner = node("div", null, "iris-edit-banner");
  const top = node("div", null, "iris-edit-banner-top");
  top.append(node("span", intent.agent || "Agent", "iris-agent-badge"));
  const locText = intent.lineStart
    ? `${relPath}:L${intent.lineStart}${intent.lineEnd && intent.lineEnd > intent.lineStart ? `-L${intent.lineEnd}` : ""}`
    : relPath;
  const locEl = node("code", locText, "iris-edit-loc");
  locEl.title = locText;
  top.append(locEl);
  if (liveDiff && !liveDiff.identical && (liveDiff.added || liveDiff.removed)) {
    const stat = node("span", `+${liveDiff.added}`, "iris-edit-stat");
    if (liveDiff.removed) stat.append(node("span", `-${liveDiff.removed}`, "is-del"));
    top.append(stat);
  }
  top.append(node("span", formatTimeHmS(intent.atMs), "iris-edit-time"));

  const actions = node("div", null, "iris-edit-actions");
  if (liveDiff && !liveDiff.identical && typeof onToggleDiff === "function") {
    const diffBtn = node(
      "button",
      viewMode === "liveDiff" ? "源码" : "实时 Diff",
      "iris-mini-btn" + (viewMode === "liveDiff" ? " is-active" : "")
    );
    diffBtn.type = "button";
    diffBtn.onclick = onToggleDiff;
    actions.append(diffBtn);
  }
  if (intent.lineStart && typeof onJump === "function") {
    const jumpBtn = node("button", "定位", "iris-mini-btn");
    jumpBtn.type = "button";
    jumpBtn.onclick = onJump;
    actions.append(jumpBtn);
  }
  if (typeof onDismiss === "function") {
    const dismissBtn = node("button", "×", "iris-mini-btn");
    dismissBtn.type = "button";
    dismissBtn.title = "隐藏浮条";
    dismissBtn.onclick = onDismiss;
    actions.append(dismissBtn);
  }
  top.append(actions);
  banner.append(top);
  if (intent.reason) {
    banner.append(node("div", intent.reason, "iris-edit-reason"));
  }
  return banner;
}

function renderCodePreview(area, file, relPath, change, viewMode = "code", opts = {}) {
  const { intent = null, snapshotText = null, onToggleLiveDiff = null, onDismissIntent = null } = opts;
  if (renderFileContent(area, file)) return;

  const wrap = node("div", null, "pf-editor-wrap");
  if (file.truncated) wrap.append(node("p", "已显示部分内容，可使用默认应用打开完整文件。", "pf-hint"));
  const liveDiff =
    typeof snapshotText === "string" ? computeLineDiff(snapshotText, file.text) : null;

  let scrollToTarget = null;
  if (intent) {
    wrap.append(
      renderIrisEditBanner(intent, relPath, liveDiff, viewMode, {
        onToggleDiff: onToggleLiveDiff,
        onJump: () => scrollToTarget?.(),
        onDismiss: onDismissIntent,
      })
    );
  }

  if (change?.notes?.length) {
    const banner = node("div", null, "pf-agent-note");
    const head = node("div", null, "pf-agent-note-head");
    head.append(node("strong", "Agent 改动说明"));
    if (change.added || change.removed) {
      head.append(node("span", `+${change.added} / -${change.removed}`, "pf-note-stat"));
    }
    banner.append(head);
    const ul = node("ul");
    for (const n of change.notes) ul.append(node("li", n));
    banner.append(ul);
    wrap.append(banner);
  } else if (change && !intent) {
    const banner = node("div", null, "pf-agent-note is-compact");
    const stat = change.added || change.removed ? ` (+${change.added} / -${change.removed})` : "";
    banner.append(node("span", `本轮 Agent 已${change.kind}此文件${stat}`));
    wrap.append(banner);
  }

  if (viewMode === "diff" && change?.diffs?.length) {
    const diffHost = node("div", null, "pf-diff-host");
    diffHost.append(renderDiffElement(change.diffs.join("\n"), { maxChars: 48000, ariaLabel: relPath + " 改动差异" }));
    wrap.append(diffHost);
    area.replaceChildren(wrap);
    return;
  }

  const ext = relPath.includes(".") ? relPath.split(".").pop().toLowerCase() : "";

  if (viewMode === "liveDiff" && liveDiff && !liveDiff.identical) {
    const editor = node("div", null, "pf-code-editor");
    editor.tabIndex = 0;
    editor.setAttribute("role", "region");
    editor.setAttribute("aria-label", relPath + " 实时行内 Diff");
    let firstDiffRow = null;
    for (const op of liveDiff.ops) {
      const cls =
        op.type === "add"
          ? "pf-code-line is-added"
          : op.type === "del"
            ? "pf-code-line is-removed"
            : "pf-code-line";
      const lnText =
        op.type === "add" ? `+${op.newLine}` : op.type === "del" ? `−${op.oldLine}` : String(op.newLine);
      const lnCls = op.type === "add" ? "pf-ln is-add" : op.type === "del" ? "pf-ln is-del" : "pf-ln";
      const row = node("div", null, cls);
      const codeCell = node("span", null, "pf-lc");
      appendHighlightedLine(codeCell, op.text, ext);
      row.append(node("span", lnText, lnCls), codeCell);
      if (!firstDiffRow && op.type !== "eq") firstDiffRow = row;
      editor.append(row);
    }
    wrap.append(editor);
    area.replaceChildren(wrap);
    scrollToTarget = () => firstDiffRow?.scrollIntoView({ behavior: "smooth", block: "center" });
    if (firstDiffRow) requestAnimationFrame(() => scrollToTarget?.());
    return;
  }

  if (!file.text) {
    wrap.append(node("p", "空文件", "pf-hint"));
    area.replaceChildren(wrap);
    return;
  }

  const lines = file.text.replace(/\r\n/g, "\n").split("\n");
  const { addedLines, removedBefore } = resolveChangeHighlights(file.text, change);
  if (liveDiff && !liveDiff.identical) {
    for (const op of liveDiff.ops) {
      if (op.type === "add" && op.newLine) addedLines.add(op.newLine);
    }
  }

  const editor = node("div", null, "pf-code-editor");
  editor.tabIndex = 0;
  editor.setAttribute("role", "region");
  editor.setAttribute("aria-label", relPath || "代码预览");

  let firstChangedRow = null;
  let firstIntentRow = null;

  for (let i = 0; i < lines.length; i++) {
    const lineNo = i + 1;
    const removed = removedBefore.get(lineNo);
    if (removed?.length) {
      for (const oldText of removed) {
        const delRow = node("div", null, "pf-code-line is-removed");
        delRow.append(
          node("span", "−", "pf-ln is-del"),
          node("span", oldText, "pf-lc")
        );
        if (!firstChangedRow) firstChangedRow = delRow;
        editor.append(delRow);
      }
    }

    const isAdded = addedLines.has(lineNo);
    const isIntentTarget = Boolean(
      intent?.lineStart && lineNo >= intent.lineStart && lineNo <= (intent.lineEnd || intent.lineStart)
    );
    const row = node(
      "div",
      null,
      "pf-code-line" + (isAdded ? " is-added" : "") + (isIntentTarget ? " is-intent-target" : "")
    );
    row.dataset.sourceLine = String(lineNo);
    const gutter = node("span", String(lineNo), "pf-ln" + (isAdded ? " is-add" : ""));
    const codeCell = node("span", null, "pf-lc");
    appendHighlightedLine(codeCell, lines[i], ext);
    row.append(gutter, codeCell);
    if (isIntentTarget && !firstIntentRow) firstIntentRow = row;
    if (isAdded && !firstChangedRow) firstChangedRow = row;
    editor.append(row);
  }

  wrap.append(editor);
  area.replaceChildren(wrap);

  scrollToTarget = () => {
    const target = firstIntentRow || firstChangedRow;
    target?.scrollIntoView({ behavior: "smooth", block: "center" });
  };
  if (firstIntentRow || firstChangedRow) {
    requestAnimationFrame(() => scrollToTarget?.());
  }
}

function openExpandedPreview(path, file, change, {snapshotText = null, line = 0} = {}) {
  let mode = snapshotText !== null ? "liveDiff" : "code";
  const dlg = node("dialog", null, "pf-expand-dialog");
  dlg.setAttribute("aria-label", path || "代码预览");
  dlg.innerHTML =
    '<header><code dir="ltr"></code><small></small>' +
    '<button type="button" class="btn btn-sm" data-mode hidden>仅看差异</button>' +
    '<button type="button" class="btn btn-sm" data-copy>复制路径</button>' +
    '<button type="button" class="btn btn-sm" data-close aria-label="关闭预览">×</button></header>' +
    '<div class="pf-preview"></div>';
  dlg.querySelector("header code").textContent = path;
  dlg.querySelector("header code").title = path;
  dlg.querySelector("header small").textContent = sizeOf(file.size || 0);
  const previewArea = dlg.querySelector(".pf-preview");
  const modeBtn = dlg.querySelector("[data-mode]");
  if (change?.diffs?.length) {
    modeBtn.hidden = false;
    modeBtn.onclick = () => {
      mode = mode === "code" ? "diff" : "code";
      modeBtn.textContent = mode === "code" ? "仅看差异" : "完整代码";
      renderCodePreview(previewArea, file, path, change, mode);
    };
  }
  renderCodePreview(previewArea, file, path, change, mode, {snapshotText});
  if (line) requestAnimationFrame(() => {
    const row = previewArea.querySelector('[data-source-line="'+line+'"]');
    row?.classList.add("is-intent-target");
    row?.scrollIntoView({block:"center"});
  });
  const copyBtn = dlg.querySelector("[data-copy]");
  copyBtn.onclick = async () => {
    try {
      await api.copyText(file.path || path);
      copyBtn.textContent = "已复制";
      setTimeout(() => { copyBtn.textContent = "复制路径"; }, 1200);
    } catch {
      copyBtn.textContent = "复制失败";
    }
  };
  if (file.path) { const bar=node("div",null,"cp-file-actions");appendFileActions(bar,()=>file.path);dlg.insertBefore(bar,previewArea); }
  dlg.querySelector("[data-close]").onclick = () => dlg.close();
  dlg.addEventListener("close", () => { releaseFilePreview(previewArea); dlg.remove(); }, { once: true });
  document.body.append(dlg);
  dlg.showModal();
}

// =========================================================================
// 1. Standalone Code Preview Side Panel (#code-preview-panel, beside Galaxia)
// =========================================================================

export function projectFileLayout(cwd) {
  const key = localPath(cwd).toLowerCase();
  return {files:activeDock?.key===key,source:activePreview?.key===key ? activePreview.state() : null};
}

export function closeCodePreview() {
  if (activePreview) activePreview.close();
}

export async function openCodePreview(cwd, relativePath, opts = {}) {
  const root = localPath(cwd);
  const rel = typeof relativePath === "string" ? relativePath.replaceAll("\\", "/").replace(/^\/+|\/+$/g, "") : "";
  if (!root || !rel) return;
  const key = root.toLowerCase();

  if (activePreview && activePreview.key === key) {
    await activePreview.openFile(rel, opts);
    return;
  }
  if (activePreview) activePreview.close();

  const workspace = document.querySelector(".harness-workspace");
  const sideStage = document.getElementById("side-browser-stage");
  const inSideBrowser = Boolean(sideStage && sideStage.isConnected);
  const galaxiaResizer = workspace?.querySelector("#galaxia-resizer");

  const resizer = node("div", null, "code-preview-resizer");
  resizer.id = "code-preview-resizer";
  resizer.setAttribute("role", "separator");
  resizer.setAttribute("aria-orientation", "vertical");
  resizer.setAttribute("aria-label", "调整代码预览宽度");
  resizer.tabIndex = 0;

  const panel = node("aside", null, workspace ? "code-preview-panel" : "code-preview-panel is-floating");
  panel.id = "code-preview-panel";
  panel.setAttribute("aria-label", "文件预览");
  panel.tabIndex = -1;

  panel.innerHTML =
    '<header class="cp-head">' +
      '<div class="cp-head-brand">' +
        '<span class="cp-title">文件预览</span>' +
        '<code class="cp-path" dir="ltr"></code>' +
        '<small class="cp-size"></small>' +
      '</div>' +
      '<div class="cp-actions">' +
        '<button type="button" class="pf-icon-btn" data-pro-only data-arch title="打开项目功能与调用关系">逻辑图</button>' +
        '<button type="button" class="pf-icon-btn" data-edit hidden>编辑</button>' +
        '<button type="button" class="pf-icon-btn" data-mode title="切换完整代码 / 仅看差异" hidden>差异</button>' +
        '<button type="button" class="pf-icon-btn" data-copy title="复制完整路径" disabled>复制</button>' +
        '<button type="button" class="pf-icon-btn" data-expand title="放大查看" disabled>放大</button>' +
        '<button type="button" class="pf-icon-btn" data-reload title="重新读取文件">↻</button>' +
        '<button type="button" class="pf-icon-btn" data-close aria-label="关闭文件预览" title="关闭 (Esc)">×</button>' +
      '</div>' +
    '</header>' +
    '<div class="cp-tabs" hidden></div>' +
    '<div class="pf-preview"></div>';

  const $ = sel => panel.querySelector(sel);
  const pathEl = $(".cp-path");
  const sizeEl = $(".cp-size");
  const tabsEl = $(".cp-tabs");
  const previewEl = $(".pf-preview");
  const actionsEl = $(".cp-actions");
  const archBtn = $("[data-arch]");
  const modeBtn = $("[data-mode]");
  const copyBtn = $("[data-copy]");
  const expandBtn = $("[data-expand]");
  const reloadBtn = $("[data-reload]");
  const followBtn = createFollowToggleButton();
  actionsEl.insertBefore(followBtn, archBtn);
  const fileBar = node("div",null,"cp-file-actions");
  appendFileActions(fileBar, () => currentData?.path || absoluteFilePath(root,currentFile));
  panel.insertBefore(fileBar,tabsEl);

  let closed = false;
  let currentFile = "";
  let currentData = null;
  let viewMode = "code";
  let reading = 0;
  const openTabs = [...new Set([...(Array.isArray(opts.tabs) ? opts.tabs : []),...projectDrafts(root)]
    .map(p => changeRelativePath(root,p)).filter(Boolean))];
  const editBtn = $("[data-edit]");
  const editor = createSourceEditor({
    root,area:previewEl,authorize:ensureToken,jump:openFile,external:openExpandedPreview,compare:openExpandedPreview,
    setup:() => window.dispatchEvent(new CustomEvent("astrism:project-lsp",{detail:{root}})),
    saved:file => { currentData=file; sizeEl.textContent=sizeOf(file.size); },
  });
  function tabsChanged() {
    window.dispatchEvent(new CustomEvent("astrism:source-tabs",{detail:{root}}));
  }
  function updateDrafts(e) { if (e.detail.root===root) renderTabs(); }
  window.addEventListener("astrism:project-drafts",updateDrafts);
  async function closeTab(path) {
    if (!await editor.discard(path) || closed) return;
    const index = openTabs.indexOf(path);
    if (index<0) return;
    openTabs.splice(index,1);
    if (!openTabs.length) close();
    else if (currentFile===path) await openFile(openTabs[Math.min(index,openTabs.length-1)]);
    else { renderTabs(); tabsChanged(); }
  }

  function changeMap() {
    return changesByRoot.get(key) || new Map();
  }

  function renderCurrent({line,column,focus}={}) {
    if (!currentData || !currentFile) return;
    const ch = changeMap().get(currentFile.toLowerCase()) || null;
    const ik = intentKey(key, currentFile);
    const intent = editIntents.get(ik) || null;
    const snap = preEditSnapshots.get(ik);
    const snapshotText = !currentData.truncated && snap && typeof snap.text === "string" ? snap.text : null;

    modeBtn.hidden = !(ch?.diffs?.length || (snapshotText !== null && snapshotText !== currentData.text));
    const canEdit = isProMode() && !!(currentData.revision || editor.dirty(currentFile));
    if (!canEdit && viewMode==="edit") viewMode="code";
    modeBtn.textContent = ["code","edit"].includes(viewMode) ? "差异" : "代码";
    editBtn.hidden = !canEdit;
    editBtn.textContent = viewMode==="edit" ? "预览" : "编辑";
    $(".cp-title").textContent = viewMode==="edit" ? "源码" : "文件预览";
    panel.classList.toggle("is-editing",viewMode==="edit");
    tabsChanged();
    if (viewMode==="edit") {
      releaseFilePreview(previewEl);
      previewEl.replaceChildren();
      return editor.open(currentFile,currentData,{line,column,focus}).catch(error => {
        if (!closed && viewMode==="edit") {
          editor.hide();
          hint(previewEl,"无法加载编辑器 · "+String(error?.message||error));
        }
      });
    }
    editor.hide();
    renderCodePreview(previewEl, currentData, currentFile, ch, viewMode, {
      intent,
      snapshotText,
      onToggleLiveDiff: () => {
        viewMode = viewMode === "liveDiff" ? "code" : "liveDiff";
        renderCurrent();
      },
      onDismissIntent: () => {
        editIntents.delete(ik);
        renderCurrent();
      },
    });
  }

  function renderTabs() {
    const chMap = changeMap();
    const merged = [...openTabs];
    for (const ch of chMap.values()) {
      if (!merged.some(p => p.toLowerCase() === ch.relPath.toLowerCase())) {
        merged.push(ch.relPath);
      }
    }
    if (!isProMode() && merged.length <= 1 && !chMap.size) {
      tabsEl.hidden = true;
      tabsEl.replaceChildren();
      return;
    }
    tabsEl.hidden = false;
    const frag = document.createDocumentFragment();
    for (const relPath of merged) {
      const ch = chMap.get(relPath.toLowerCase());
      const name = relPath.split("/").pop() || relPath;
      const isAct = currentFile.toLowerCase() === relPath.toLowerCase();
      const tab = node("button", null, "cp-tab" + (isAct ? " is-active" : "") + (ch ? " has-change" : ""));
      tab.type = "button";
      tab.title = relPath + (ch?.notes?.length ? "\n" + ch.notes[0] : "");
      if (ch) {
        const sc = changeShortCode(ch.kind);
        tab.append(node("span", sc.code, "pf-chg-dot " + sc.cls));
      }
      tab.append(node("span", (editor.dirty(relPath) ? "● " : "") + name, "cp-tab-name"));
      if (ch && (ch.added || ch.removed)) {
        tab.append(node("small", `+${ch.added}`, "pf-chg-stat"));
      }
      tab.onclick = () => openFile(relPath);
      if (isProMode() && openTabs.includes(relPath)) {
        const pair = node("div",null,"cp-tab-pair");
        const close = node("button","×","cp-tab-close");
        close.type = "button";
        close.setAttribute("aria-label","关闭 "+relPath);
        close.onclick = () => void closeTab(relPath);
        pair.append(tab,close);
        frag.append(pair);
      } else frag.append(tab);
    }
    tabsEl.replaceChildren(frag);
  }

  async function openFile(relPath, {silent=false,preserveViewMode=false,fromIntent=false,line=0,column=1,edit,restoring}={}) {
    const clean = changeRelativePath(root,relPath);
    if (!clean || closed) return;
    if (!openTabs.includes(clean)) openTabs.push(clean);
    const req = ++reading;
    const previous = currentData;
    currentFile = clean;
    if (!silent) {
      currentData = null;
      if (!preserveViewMode) viewMode = isProMode() && (edit ?? !fromIntent) ? "edit" : "code";
      editor.hide();
      pathEl.textContent = pathEl.title = clean;
      sizeEl.textContent = "";
      copyBtn.disabled = expandBtn.disabled = true;
      editBtn.hidden = modeBtn.hidden = true;
      copyBtn.textContent = "复制";
      if (inSideBrowser) {
        const baseName = clean.split("/").pop() || clean;
        const sb = getActiveSideBrowser();
        sb?.updateTab("panel:code-preview", { title: baseName, subtitle: clean, fileName: baseName });
        if (!restoring) sb?.focusTab("panel:code-preview");
      }
      releaseFilePreview(previewEl);
      hint(previewEl, "正在读取…");
      if (isProMode()) window.dispatchEvent(new CustomEvent("astrism:source-focus",{detail:{root}}));
    }
    renderTabs();
    if (activeDock?.key === key) activeDock.highlightFile(clean);
    let file;
    try {
      file = await api.projectFilesPreview(await ensureToken(root),clean);
    } catch (error) {
      if (closed || req!==reading) return;
      if (String(error?.message || error).includes("项目授权已失效")) {
        granted.delete(key);
        try { file = await api.projectFilesPreview(await ensureToken(root),clean); }
        catch (retry) { error = retry; }
      }
      if (closed || req!==reading) return;
      if (!file && editor.dirty(clean)) file = {...editor.data(clean),revision:null};
      if (!file) {
        editor.hide();
        hint(previewEl,String(error?.message||error));
        tabsChanged();
        return;
      }
    }
    if (closed || req!==reading) return;
    currentData = file;
    sizeEl.textContent = sizeOf(file.size);
    copyBtn.disabled = expandBtn.disabled = false;
    if (silent && editor.active && previous?.revision && previous.revision===file.revision) return;
    if (fromIntent && !preserveViewMode) {
      const snap = preEditSnapshots.get(intentKey(key,clean));
      if (snap && !file.truncated && file.kind==="text" && typeof snap.text==="string" && snap.text!==file.text) {
        viewMode = "liveDiff";
      }
    }
    await renderCurrent({line,column,focus:!silent && !fromIntent && !restoring});
    if (viewMode!=="edit" && Number.isInteger(line) && line>0) requestAnimationFrame(()=>{
      if (closed || req!==reading) return;
      const row=previewEl.querySelector('[data-source-line="'+line+'"]');
      if (row) { row.classList.add("is-intent-target"); row.scrollIntoView({block:"center"}); }
    });
  }

  function close() {
    if (closed) return;
    closed = true;
    ++reading;
    window.removeEventListener("astrism:project-drafts",updateDrafts);
    editor.hide();
    followButtons.delete(followBtn);
    releaseFilePreview(previewEl);
    resizer.remove();
    panel.remove();
    if (activePreview?.panel === panel) activePreview = null;
    if (activeDock && activeDock.key === key) activeDock.highlightFile("");
  }

  function onChangesUpdated(followRel = "") {
    if (closed) return;
    renderTabs();
    if (followRel) {
      if (currentFile.toLowerCase() === followRel.toLowerCase()) {
        void openFile(currentFile, { silent: true, preserveViewMode: true });
      } else {
        void openFile(followRel);
      }
    } else if (currentFile && changeMap().has(currentFile.toLowerCase())) {
      void openFile(currentFile, { silent: true, preserveViewMode: true });
    }
  }

  if (workspace && !inSideBrowser) bindPaneGrip(resizer,panel,panel,"--cp-width",270,()=>workspace.clientWidth-260);

  $("[data-close]").onclick = close;
  archBtn.onclick = () => openArchModal(root, { onOpenFile: (r,line) => void openCodePreview(root, r,{line}) });
  reloadBtn.onclick = async () => {
    const path = currentFile;
    if (path && await editor.discard(path) && currentFile===path) await openFile(path);
  };
  editBtn.onclick = () => {
    viewMode = viewMode==="edit" ? "code" : "edit";
    renderCurrent({focus:true});
  };
  modeBtn.onclick = () => {
    if (!currentFile || !currentData) return;
    const ch = changeMap().get(currentFile.toLowerCase()) || null;
    const snap = preEditSnapshots.get(intentKey(key, currentFile));
    if (viewMode === "code" || viewMode === "edit") {
      if (snap && snap.text !== currentData.text) viewMode = "liveDiff";
      else if (ch?.diffs?.length) viewMode = "diff";
    } else {
      viewMode = "code";
    }
    renderCurrent();
  };
  expandBtn.onclick = () => {
    if (currentFile && currentData) {
      const file = editor.active ? {...currentData,text:editor.text()} : currentData;
      openExpandedPreview(currentFile, file, changeMap().get(currentFile.toLowerCase()) || null);
    }
  };
  copyBtn.onclick = async () => {
    const path = currentData?.path || absoluteFilePath(root,currentFile);
    const req = reading;
    try {
      await api.copyText(path);
      if (req === reading) {
        copyBtn.textContent = "已复制";
        setTimeout(() => { if (req === reading) copyBtn.textContent = "复制"; }, 1200);
      }
    } catch {
      if (req === reading) copyBtn.textContent = "复制失败";
    }
  };
  panel.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && !e.defaultPrevented && !editor.active) {
      e.preventDefault();
      close();
    }
  });

  if (inSideBrowser) {
    sideStage.append(panel);
  } else if (workspace) {
    if (galaxiaResizer) {
      workspace.insertBefore(resizer, galaxiaResizer);
      workspace.insertBefore(panel, galaxiaResizer);
    } else {
      workspace.append(resizer, panel);
    }
  } else {
    document.body.append(panel);
  }

  activePreview = {
    key,
    root,
    panel,
    close,
    openFile,
    onChangesUpdated,
    state: () => ({path:currentFile,edit:viewMode==="edit",tabs:[...openTabs]}),
    refreshBanner: () => { if (!editor.active) renderCurrent(); },
    getCurrentFile: () => currentFile,
    getCurrentText: () => (currentData?.kind === "text" && !currentData.truncated && typeof currentData.text === "string" ? currentData.text : null),
  };
  await openFile(rel, opts);
}

// =========================================================================
// 2. Standalone Project File Tree Dock (#project-files-dock)
// =========================================================================

export function closeProjectFiles() {
  if (activeDock) activeDock.close();
}

export function syncProjectFilesRoot(cwd) {
  const next = localPath(cwd).toLowerCase();
  if (activeDock && (!next || next !== activeDock.key)) {
    activeDock.close();
  }
  if (activePreview && (!next || next !== activePreview.key)) {
    activePreview.close();
  }
}

export function mergeTurnChange(cwd, changeRec) {
  const root = localPath(cwd);
  if (!root || !changeRec?.relPath) return;
  const rootKey = root.toLowerCase();
  let map = changesByRoot.get(rootKey);
  if (!map) {
    map = new Map();
    changesByRoot.set(rootKey, map);
  }
  map.set(changeRec.relPath.toLowerCase(), changeRec);
  if (activeDock && activeDock.key === rootKey) activeDock.onChangesUpdated();
  if (activePreview && activePreview.key === rootKey) activePreview.onChangesUpdated(changeRec.relPath);
}

export function updateTurnChanges(cwd, changeList, { autoFollow = false } = {}) {
  const root = localPath(cwd);
  if (!root) return;
  const rootKey = root.toLowerCase();
  const map = new Map();
  let latestRel = "";
  for (const ch of changeList || []) {
    if (ch?.relPath) {
      map.set(ch.relPath.toLowerCase(), ch);
      if (ch.kind !== "删除") latestRel = ch.relPath;
    }
  }
  changesByRoot.set(rootKey, map);
  if (activeDock && activeDock.key === rootKey) activeDock.onChangesUpdated();
  const preferred = typeof autoFollow === "string" ? map.get(autoFollow.toLowerCase()) : null;
  const target = autoFollow && following()
    ? (preferred ? (preferred.kind === "删除" ? "" : preferred.relPath) : latestRel) : "";
  if (activePreview?.key === rootKey) activePreview.onChangesUpdated(target);
  else if (target) void openCodePreview(root, target);
  if (target && activeDock?.key === rootKey) void activeDock.revealInTree(target);
}

export async function openProjectFiles(cwd, relativePath = "") {
  const root = localPath(cwd);
  if (!root) return;
  const key = root.toLowerCase();
  const target = typeof relativePath === "string" ? relativePath.replaceAll("\\", "/").replace(/^\/+|\/+$/g, "") : "";

  // Clicking a specific file (e.g. from change card "预览" or markdown file link) opens the
  // standalone Code Preview panel directly without forcing the file tree open.
  if (target) {
    await openCodePreview(root, target);
    if (activeDock && activeDock.key === key) {
      void activeDock.revealInTree(target);
    }
    return;
  }

  // Toggle or focus when clicking the project-files toolbar button again for the same root.
  if (activeDock && activeDock.key === key) {
    const sb = getActiveSideBrowser();
    if (sb && activeDock.panel?.closest("#side-browser-stage")) {
      if (!sb.isOpen() || activeDock.panel.classList.contains("sb-tab-hidden")) {
        sb.focusTab("panel:files");
        return;
      }
    }
    activeDock.close();
    return;
  }
  if (activeDock) activeDock.close();

  const layout = document.querySelector(".herdr-layout");
  const sideStage = document.getElementById("side-browser-stage");
  const inSideBrowser = Boolean(sideStage && sideStage.isConnected);
  const isDocked = Boolean(layout) && !inSideBrowser;

  const panel = node("aside", null, (isDocked || inSideBrowser) ? "project-files pf-dock" : "project-files pf-dock pf-floating");
  panel.id = "project-files-dock";
  panel.setAttribute("aria-label", "项目文件");
  panel.tabIndex = -1;

  panel.innerHTML =
    '<div class="pf-grip" id="pf-dock-grip" role="separator" aria-orientation="vertical" aria-label="调整项目文件栏宽度" tabindex="0"></div>' +
    '<header>' +
      '<div class="pf-head-title">' +
        '<div class="pf-tab-switch" role="tablist" aria-label="项目面板视图">' +
          '<button type="button" class="pf-tab-btn is-active" data-tab="files" role="tab" aria-selected="true">文件</button>' +
          '<button type="button" class="pf-tab-btn" data-pro-only data-tab="arch" role="tab" aria-selected="false">逻辑图</button>' +
        '</div>' +
      '</div>' +
      '<div class="pf-head-actions">' +
        '<button type="button" class="pf-icon-btn" data-collapse-all title="全部折叠" aria-label="全部折叠" hidden>' +
          '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><polyline points="7 11 12 6 17 11"/><polyline points="7 18 12 13 17 18"/></svg>' +
        '</button>' +
        '<button type="button" class="pf-icon-btn" data-reload title="刷新文件树" aria-label="刷新文件树" hidden>' +
          '<svg width="13.5" height="13.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M20.5 12a8.5 8.5 0 1 1-2.5-6"/><polyline points="20.5 3.5 20.5 8.5 15.5 8.5"/></svg>' +
        '</button>' +
        '<button type="button" class="pf-icon-btn" data-revoke title="停止访问" aria-label="停止访问" hidden>' +
          '<svg width="13.5" height="13.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="11" width="18" height="11" rx="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/></svg>' +
        '</button>' +
        '<button type="button" class="pf-icon-btn" data-close aria-label="关闭项目文件" title="关闭 (Esc)">×</button>' +
      '</div>' +
      '<code class="pf-root-path" dir="ltr"></code>' +
    '</header>' +
    '<div class="pf-notice" role="status"><p></p><button type="button" class="btn btn-primary btn-sm" hidden>重试</button></div>' +
    '<div class="pf-main" hidden>' +
      '<div class="pf-changed-strip" hidden></div>' +
      '<div class="pf-toolbar">' +
        '<input type="search" placeholder="筛选已展开文件…" aria-label="筛选项目文件">' +
      '</div>' +
      '<div class="pf-tree-wrap">' +
        '<div class="pf-list" role="tree" aria-label="项目目录树"></div>' +
      '</div>' +
      '<small class="pf-count" role="status"></small>' +
    '</div>' +
    '<div class="pf-arch-host" hidden></div>';

  const $ = selector => panel.querySelector(selector);
  const notice = $(".pf-notice");
  const retry = $(".pf-notice button");
  const main = $(".pf-main");
  const archHost = $(".pf-arch-host");
  const headActions = $(".pf-head-actions");
  const tabFilesBtn = $('[data-tab="files"]');
  const tabArchBtn = $('[data-tab="arch"]');
  const changedStrip = $(".pf-changed-strip");
  const revokeBtn = $("[data-revoke]");
  const reloadBtn = $("[data-reload]");
  const collapseAllBtn = $("[data-collapse-all]");
  const listEl = $(".pf-list");
  const input = $("input");
  const countEl = $(".pf-count");
  const grip = $("#pf-dock-grip");
  const dockFollowBtn = createFollowToggleButton();
  headActions.insertBefore(dockFollowBtn, collapseAllBtn);

  let closed = false;
  let activeTab = "files";
  let archCtrl = null;
  let token = granted.get(key);
  let selectedFile = "";
  let rootTruncated = false;

  function setDockTab(tab) {
    activeTab = tab === "arch" && isProMode() ? "arch" : "files";
    tabFilesBtn.classList.toggle("is-active", activeTab === "files");
    tabFilesBtn.setAttribute("aria-selected", String(activeTab === "files"));
    tabArchBtn.classList.toggle("is-active", activeTab === "arch");
    tabArchBtn.setAttribute("aria-selected", String(activeTab === "arch"));
    panel.classList.toggle("is-arch-tab", activeTab === "arch");

    if (activeTab === "arch") {
      main.hidden = true;
      notice.hidden = true;
      archHost.hidden = false;
      collapseAllBtn.hidden = true;
      reloadBtn.hidden = true;
      revokeBtn.hidden = true;
      if (!archCtrl) {
        archCtrl = mountIrisArch(archHost, {
          cwd: root,
          onOpenFile: (relPath,line) => void openCodePreview(root, relPath,{line}),
          onToggleExpand: (initialFlow) => openArchModal(root, { initialFlow,onOpenFile: (relPath,line) => void openCodePreview(root, relPath,{line}) }),
        });
      }
    } else {
      archHost.hidden = true;
      if (token) {
        notice.hidden = true;
        main.hidden = false;
        collapseAllBtn.hidden = false;
        reloadBtn.hidden = false;
        revokeBtn.hidden = false;
      } else {
        notice.hidden = false;
        main.hidden = true;
      }
    }
  }
  function syncMode() {
    if (activeTab === "arch" && !isProMode()) setDockTab("files");
  }
  window.addEventListener("astrism:ui-prefs", syncMode);
  tabFilesBtn.onclick = () => setDockTab("files");
  tabArchBtn.onclick = () => setDockTab("arch");

  const dirCache = new Map();
  const expanded = new Set([""]);

  const rootCode = $("header code");
  rootCode.title = rootCode.textContent = root;

  function currentChangeMap() {
    return changesByRoot.get(key) || new Map();
  }

  function status(message, canRetry) {
    main.hidden = revokeBtn.hidden = reloadBtn.hidden = collapseAllBtn.hidden = true;
    notice.hidden = activeTab === "arch";
    $(".pf-notice p").textContent = message;
    retry.hidden = !canRetry;
  }

  function sortEntries(entries) {
    return [...entries].sort((a, b) => {
      if (a.dir !== b.dir) return a.dir ? -1 : 1;
      return a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: "base" });
    });
  }

  function highlightFile(path) {
    selectedFile = path;
    for (const row of listEl.querySelectorAll(".pf-row[data-file]")) {
      row.setAttribute("aria-pressed", String(row.dataset.file.toLowerCase() === path.toLowerCase()));
    }
    renderChangedStrip();
  }

  function renderChangedStrip() {
    const map = currentChangeMap();
    const list = [...map.values()];
    if (!list.length) {
      changedStrip.hidden = true;
      changedStrip.replaceChildren();
      return;
    }
    changedStrip.hidden = false;
    const frag = document.createDocumentFragment();
    frag.append(node("span", `本轮改动 (${list.length})`, "pf-changed-label"));
    for (const ch of list) {
      const short = ch.relPath.split("/").pop() || ch.relPath;
      const badge = changeShortCode(ch.kind);
      const chip = node("button", null, "pf-changed-chip" + (selectedFile.toLowerCase() === ch.relPath.toLowerCase() ? " is-active" : ""));
      chip.type = "button";
      chip.title = ch.relPath + (ch.notes?.length ? "\n" + ch.notes[0] : "");
      chip.append(node("span", badge.code, "pf-chg-dot " + badge.cls), node("span", short, "pf-chg-name"));
      if (ch.added || ch.removed) {
        chip.append(node("small", `+${ch.added}`, "pf-chg-stat"));
      }
      chip.onclick = () => {
        void revealInTree(ch.relPath);
        void openCodePreview(root, ch.relPath);
      };
      frag.append(chip);
    }
    changedStrip.replaceChildren(frag);
  }

  async function loadDir(dirPath, force = false) {
    const existing = dirCache.get(dirPath);
    if (!force && existing && !existing.error) return existing;
    const state = { entries: [], loading: true, error: "", truncated: false };
    dirCache.set(dirPath, state);
    if (dirPath !== "") renderTree();
    try {
      const data = await api.projectFilesList(token, dirPath);
      if (closed) return state;
      state.entries = sortEntries(data.entries || []);
      state.truncated = Boolean(data.truncated);
      state.loading = false;
      if (dirPath === "") rootTruncated = state.truncated;
      return state;
    } catch (err) {
      state.loading = false;
      const msg = String(err?.message || err);
      state.error = msg;
      if (msg.includes("项目授权已失效")) {
        granted.delete(key);
        token = null;
        status("项目访问已失效，请点击重试。", true);
      }
      return state;
    }
  }

  function renderTree() {
    if (closed) return;
    renderChangedStrip();
    const term = input.value.trim().toLowerCase();
    const rootState = dirCache.get("");
    if (!rootState) return;
    if (rootState.loading) {
      hint(listEl, "正在加载目录树…");
      return;
    }
    if (rootState.error) {
      hint(listEl, rootState.error);
      return;
    }

    const changeMap = currentChangeMap();
    const frag = document.createDocumentFragment();
    let visibleCount = 0;

    function matchSubtree(dirPath) {
      const st = dirCache.get(dirPath);
      if (!st || !st.entries.length) return false;
      for (const entry of st.entries) {
        const p = dirPath ? dirPath + "/" + entry.name : entry.name;
        if (entry.name.toLowerCase().includes(term) || p.toLowerCase().includes(term)) return true;
        if (entry.dir && expanded.has(p) && matchSubtree(p)) return true;
      }
      return false;
    }

    function appendDir(dirPath, depth) {
      const st = dirCache.get(dirPath);
      if (!st) return;
      if (st.loading) {
        const loadingRow = node("div", "正在加载…", "pf-tree-meta");
        loadingRow.style.setProperty("--depth", String(depth));
        frag.append(loadingRow);
        return;
      }
      if (st.error) {
        const errRow = node("div", st.error, "pf-tree-meta is-error");
        errRow.style.setProperty("--depth", String(depth));
        frag.append(errRow);
        return;
      }
      if (!st.entries.length && depth > 0) {
        const emptyRow = node("div", "空目录", "pf-tree-meta");
        emptyRow.style.setProperty("--depth", String(depth));
        frag.append(emptyRow);
        return;
      }

      for (const entry of st.entries) {
        const entryPath = dirPath ? dirPath + "/" + entry.name : entry.name;
        const isOpen = entry.dir && expanded.has(entryPath);
        if (term) {
          const selfMatch = entry.name.toLowerCase().includes(term) || entryPath.toLowerCase().includes(term);
          const childMatch = isOpen && matchSubtree(entryPath);
          if (!selfMatch && !childMatch) continue;
        }
        visibleCount++;

        const ch = !entry.dir ? changeMap.get(entryPath.toLowerCase()) : null;
        const row = node(
          "button",
          null,
          "pf-row" + (entry.dir ? " is-dir" : " is-file") + (isOpen ? " is-open" : "") + (ch ? " has-change" : "")
        );
        row.type = "button";
        row.role = "treeitem";
        row.title = entryPath;
        row.dataset.file = entryPath;
        row.style.setProperty("--depth", String(depth));
        if (entry.dir) row.setAttribute("aria-expanded", String(isOpen));
        row.setAttribute("aria-pressed", String(selectedFile.toLowerCase() === entryPath.toLowerCase()));

        const chevron = node("span", entry.dir ? (isOpen ? "▾" : "▸") : "", "pf-chevron");
        chevron.setAttribute("aria-hidden", "true");
        const nameEl = node("span", entry.name, "pf-name");

        if (entry.dir) {
          row.append(chevron, folderSvg(isOpen), nameEl);
          row.addEventListener("click", async () => {
            if (expanded.has(entryPath)) {
              expanded.delete(entryPath);
              renderTree();
            } else {
              expanded.add(entryPath);
              await loadDir(entryPath);
              renderTree();
            }
          });
        } else {
          const badge = fileBadge(entry.name);
          const icon = fileSvg();
          icon.classList.add(badge.cls);
          row.append(chevron, icon, nameEl);
          if (ch) {
            const sc = changeShortCode(ch.kind);
            row.append(node("span", sc.code, "pf-chg-dot " + sc.cls));
          } else {
            row.append(node("small", sizeOf(entry.size), "pf-size"));
          }
          row.addEventListener("click", () => {
            highlightFile(entryPath);
            void openCodePreview(root, entryPath);
          });
        }
        row.addEventListener("contextmenu", e => openFileContextMenu(e, absoluteFilePath(root,entryPath), () => row.click()));
        frag.append(row);

        if (isOpen) appendDir(entryPath, depth + 1);
      }
      if (st.truncated && depth > 0) {
        const truncRow = node("div", "目录较大，仅显示前部分项", "pf-tree-meta");
        truncRow.style.setProperty("--depth", String(depth));
        frag.append(truncRow);
      }
    }

    appendDir("", 0);
    if (visibleCount > 0) listEl.replaceChildren(frag);
    else hint(listEl, term ? "没有匹配的文件" : "没有可显示的文件");
    countEl.textContent = visibleCount + " 项" +
      (rootTruncated ? " · 目录过大，仅显示部分结果" : " · 点击文件在独立面板预览");
  }

  async function revealInTree(relPath) {
    if (!token || closed) return;
    const clean = relPath.replaceAll("\\", "/").replace(/^\/+|\/+$/g, "");
    if (!clean) return;
    const parts = clean.split("/");
    let acc = "";
    for (let i = 0; i < parts.length - 1; i++) {
      acc = acc ? acc + "/" + parts[i] : parts[i];
      expanded.add(acc);
      await loadDir(acc);
    }
    highlightFile(clean);
    renderTree();
    const targetRow = listEl.querySelector(`.pf-row[data-file="${CSS.escape(clean)}"]`);
    targetRow?.scrollIntoView({ block: "nearest" });
  }

  async function openTree() {
    if (activeTab === "files") {
      notice.hidden = true;
      main.hidden = revokeBtn.hidden = reloadBtn.hidden = collapseAllBtn.hidden = false;
    }
    dirCache.clear();
    expanded.clear();
    expanded.add("");
    input.value = "";
    hint(listEl, "正在加载目录树…");
    await loadDir("", true);
    if (closed) return;
    renderTree();
  }

  async function confirmRoot() {
    status("正在加载项目文件…", false);
    try {
      token = await ensureToken(root);
      if (!closed) await openTree();
    } catch (err) {
      if (!closed) status(String(err?.message || err), true);
    }
  }

  if (isDocked && grip) bindPaneGrip(grip,panel,layout,"--pf-dock-width",200,()=>{
    const sidebar=layout.querySelector(".harness-sidebar")?.offsetWidth || 0;
    return Math.max(200,layout.clientWidth-sidebar-300);
  });

  function close() {
    if (closed) return;
    closed = true;
    window.removeEventListener("astrism:ui-prefs", syncMode);
    followButtons.delete(dockFollowBtn);
    if (archCtrl) {
      archCtrl.destroy();
      archCtrl = null;
    }
    panel.remove();
    if (layout) layout.classList.remove("pf-dock-visible");
    if (activeDock?.panel === panel) activeDock = null;
  }

  retry.onclick = confirmRoot;
  $("[data-close]").onclick = close;
  reloadBtn.onclick = async () => {
    const prevExpanded = [...expanded];
    dirCache.clear();
    await loadDir("", true);
    for (const dir of prevExpanded) {
      if (dir) await loadDir(dir, true);
    }
    renderTree();
  };
  collapseAllBtn.onclick = () => {
    expanded.clear();
    expanded.add("");
    renderTree();
  };
  input.oninput = renderTree;
  revokeBtn.onclick = async () => {
    revokeBtn.disabled = true;
    try {
      await api.projectFilesRevoke(token);
      granted.delete(key);
      close();
      if (activePreview?.key === key) activePreview.close();
    } catch {
      revokeBtn.disabled = false;
    }
  };
  panel.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      close();
    }
  });

  if (inSideBrowser) {
    sideStage.append(panel);
  } else if (isDocked) {
    layout.append(panel);
    layout.classList.add("pf-dock-visible");
  } else {
    document.body.append(panel);
  }

  activeDock = { key, root, panel, close, revealInTree, highlightFile, onChangesUpdated: renderTree };

  if (token) await openTree();
  else await confirmRoot();
}
