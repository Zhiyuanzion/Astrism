import { api } from "../api.js";
import { renderDiffElement } from "./herdr-changes.js";

// Two independent IDE panels:
// 1. #project-files-dock   — full-height right-hand project file tree
// 2. #code-preview-panel   — standalone workspace side pane (same level as #swarm-panel)
//    with live code editor, line numbers, syntax highlight, per-turn diff highlights & Agent notes.
const granted = new Map();
const changesByRoot = new Map(); // Map<rootLower, Map<relLower, changeRec>>
let activeDock = null;
let activePreview = null;

function localPath(value) {
  if (typeof value !== "string") return "";
  const path = value.replaceAll("/", "\\").replace(/\\+$/, "");
  if (!/^[a-z]:\\[^\\]/i.test(path) || /[\x00-\x1f\u202a-\u202e\u2066-\u2069]/.test(path)) return "";
  return path.slice(3).split("\\").every(s => s && !/[. ]$|[:*?"<>|]/.test(s)) ? path : "";
}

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
  if (["md", "txt", "rst"].includes(ext)) return { cls: "is-doc", tag: ext };
  if (["png", "jpg", "jpeg", "webp", "gif", "ico"].includes(ext)) return { cls: "is-img", tag: ext };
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

async function ensureToken(root) {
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

function renderCodePreview(area, file, relPath, change, viewMode = "code") {
  if (file.kind === "image" && /^image\/(png|jpeg|webp)$/.test(file.mime)) {
    const img = node("img");
    img.alt = "项目图片";
    img.addEventListener("error", () => {
      if (area.contains(img)) hint(area, "无法解码此图片");
    });
    img.src = "data:" + file.mime + ";base64," + file.data;
    area.replaceChildren(img);
    return;
  }

  if (file.kind !== "text" || typeof file.text !== "string") {
    hint(area, file.reason || "该文件仅显示基本信息");
    return;
  }

  const wrap = node("div", null, "pf-editor-wrap");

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
  } else if (change) {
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

  if (!file.text) {
    wrap.append(node("p", "空文件", "pf-hint"));
    area.replaceChildren(wrap);
    return;
  }

  const ext = relPath.includes(".") ? relPath.split(".").pop().toLowerCase() : "";
  const lines = file.text.replace(/\r\n/g, "\n").split("\n");
  const { addedLines, removedBefore } = resolveChangeHighlights(file.text, change);

  const editor = node("div", null, "pf-code-editor");
  editor.tabIndex = 0;
  editor.setAttribute("role", "region");
  editor.setAttribute("aria-label", relPath || "代码预览");

  let firstChangedRow = null;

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
    const row = node("div", null, "pf-code-line" + (isAdded ? " is-added" : ""));
    const gutter = node("span", String(lineNo), "pf-ln" + (isAdded ? " is-add" : ""));
    const codeCell = node("span", null, "pf-lc");
    appendHighlightedLine(codeCell, lines[i], ext);
    row.append(gutter, codeCell);
    if (isAdded && !firstChangedRow) firstChangedRow = row;
    editor.append(row);
  }

  wrap.append(editor);
  area.replaceChildren(wrap);

  if (firstChangedRow) {
    requestAnimationFrame(() => {
      firstChangedRow.scrollIntoView({ block: "center" });
    });
  }
}

function openExpandedPreview(path, file, change) {
  let mode = "code";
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
  renderCodePreview(previewArea, file, path, change, mode);
  const copyBtn = dlg.querySelector("[data-copy]");
  copyBtn.onclick = async () => {
    try {
      await api.copyText(path);
      copyBtn.textContent = "已复制";
      setTimeout(() => { copyBtn.textContent = "复制路径"; }, 1200);
    } catch {
      copyBtn.textContent = "复制失败";
    }
  };
  dlg.querySelector("[data-close]").onclick = () => dlg.close();
  dlg.addEventListener("close", () => dlg.remove(), { once: true });
  document.body.append(dlg);
  dlg.showModal();
}

// =========================================================================
// 1. Standalone Code Preview Side Panel (#code-preview-panel, beside Swarm)
// =========================================================================

export function closeCodePreview() {
  if (activePreview) activePreview.close();
}

export async function openCodePreview(cwd, relativePath) {
  const root = localPath(cwd);
  const rel = typeof relativePath === "string" ? relativePath.replaceAll("\\", "/").replace(/^\/+|\/+$/g, "") : "";
  if (!root || !rel) return;
  const key = root.toLowerCase();

  if (activePreview && activePreview.key === key) {
    await activePreview.openFile(rel);
    return;
  }
  if (activePreview) activePreview.close();

  const workspace = document.querySelector(".harness-workspace");
  const swarmResizer = workspace?.querySelector("#swarm-resizer");

  const resizer = node("div", null, "code-preview-resizer");
  resizer.id = "code-preview-resizer";
  resizer.setAttribute("role", "separator");
  resizer.setAttribute("aria-orientation", "vertical");
  resizer.setAttribute("aria-label", "调整代码预览宽度");
  resizer.tabIndex = 0;

  const panel = node("aside", null, workspace ? "code-preview-panel" : "code-preview-panel is-floating");
  panel.id = "code-preview-panel";
  panel.setAttribute("aria-label", "代码预览");
  panel.tabIndex = -1;

  panel.innerHTML =
    '<header class="cp-head">' +
      '<div class="cp-head-brand">' +
        '<span class="cp-title">代码预览</span>' +
        '<code class="cp-path" dir="ltr"></code>' +
        '<small class="cp-size"></small>' +
      '</div>' +
      '<div class="cp-actions">' +
        '<button type="button" class="pf-icon-btn" data-mode title="切换完整代码 / 仅看差异" hidden>差异</button>' +
        '<button type="button" class="pf-icon-btn" data-copy title="复制相对路径" disabled>复制</button>' +
        '<button type="button" class="pf-icon-btn" data-expand title="放大查看" disabled>放大</button>' +
        '<button type="button" class="pf-icon-btn" data-reload title="重新读取文件">↻</button>' +
        '<button type="button" class="pf-icon-btn" data-close aria-label="关闭代码预览" title="关闭 (Esc)">×</button>' +
      '</div>' +
    '</header>' +
    '<div class="cp-tabs" hidden></div>' +
    '<div class="pf-preview"></div>';

  const $ = sel => panel.querySelector(sel);
  const pathEl = $(".cp-path");
  const sizeEl = $(".cp-size");
  const tabsEl = $(".cp-tabs");
  const previewEl = $(".pf-preview");
  const modeBtn = $("[data-mode]");
  const copyBtn = $("[data-copy]");
  const expandBtn = $("[data-expand]");
  const reloadBtn = $("[data-reload]");

  let closed = false;
  let currentFile = "";
  let currentData = null;
  let viewMode = "code";
  let reading = 0;
  const openTabs = []; // array of relPaths

  function changeMap() {
    return changesByRoot.get(key) || new Map();
  }

  function renderTabs() {
    const chMap = changeMap();
    const merged = [...openTabs];
    for (const ch of chMap.values()) {
      if (!merged.some(p => p.toLowerCase() === ch.relPath.toLowerCase())) {
        merged.push(ch.relPath);
      }
    }
    if (merged.length <= 1 && !chMap.size) {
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
      tab.append(node("span", name, "cp-tab-name"));
      if (ch && (ch.added || ch.removed)) {
        tab.append(node("small", `+${ch.added}`, "pf-chg-stat"));
      }
      tab.onclick = () => openFile(relPath);
      frag.append(tab);
    }
    tabsEl.replaceChildren(frag);
  }

  async function openFile(relPath, { silent = false } = {}) {
    const clean = relPath.replaceAll("\\", "/").replace(/^\/+|\/+$/g, "");
    if (!clean || closed) return;
    if (!openTabs.some(p => p.toLowerCase() === clean.toLowerCase())) {
      openTabs.push(clean);
    }
    const req = ++reading;
    const change = changeMap().get(clean.toLowerCase()) || null;
    currentFile = clean;
    if (!silent) {
      currentData = null;
      viewMode = "code";
      pathEl.textContent = clean;
      pathEl.title = clean;
      sizeEl.textContent = "";
      copyBtn.disabled = true;
      expandBtn.disabled = true;
      copyBtn.textContent = "复制";
      hint(previewEl, "正在读取…");
    }
    renderTabs();
    modeBtn.hidden = !(change?.diffs?.length);
    modeBtn.textContent = viewMode === "code" ? "差异" : "代码";
    if (activeDock && activeDock.key === key) activeDock.highlightFile(clean);

    try {
      const token = await ensureToken(root);
      const file = await api.projectFilesPreview(token, clean);
      if (closed || req !== reading) return;
      currentData = file;
      sizeEl.textContent = sizeOf(file.size);
      copyBtn.disabled = false;
      expandBtn.disabled = false;
      renderCodePreview(previewEl, file, clean, change, viewMode);
    } catch (err) {
      if (closed || req !== reading) return;
      const msg = String(err?.message || err);
      if (msg.includes("项目授权已失效")) {
        granted.delete(key);
        try {
          const retryToken = await ensureToken(root);
          const file = await api.projectFilesPreview(retryToken, clean);
          if (closed || req !== reading) return;
          currentData = file;
          sizeEl.textContent = sizeOf(file.size);
          copyBtn.disabled = false;
          expandBtn.disabled = false;
          renderCodePreview(previewEl, file, clean, change, viewMode);
          return;
        } catch (err2) {
          hint(previewEl, String(err2?.message || err2));
          return;
        }
      }
      hint(previewEl, msg);
    }
  }

  function close() {
    if (closed) return;
    closed = true;
    ++reading;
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
        void openFile(currentFile, { silent: true });
      } else {
        void openFile(followRel);
      }
    } else if (currentFile && changeMap().has(currentFile.toLowerCase())) {
      void openFile(currentFile, { silent: true });
    }
  }

  // Draggable width resizer (matches #swarm-resizer feel)
  if (workspace) {
    let raf = 0;
    let dragX = 0;
    const minW = 300;
    const maxW = () => Math.max(minW, Math.min(820, workspace.clientWidth - 280));
    const applyW = (px) => {
      const clamped = Math.max(minW, Math.min(maxW(), Math.round(px)));
      panel.style.setProperty("--cp-width", clamped + "px");
    };
    resizer.onpointerdown = (e) => {
      if (e.button !== 0) return;
      resizer.setPointerCapture(e.pointerId);
      resizer.classList.add("is-dragging");
      workspace.classList.add("is-sizing");
    };
    resizer.onpointermove = (e) => {
      if (!resizer.hasPointerCapture(e.pointerId)) return;
      dragX = e.clientX;
      if (!raf) {
        raf = requestAnimationFrame(() => {
          raf = 0;
          const rect = panel.getBoundingClientRect();
          applyW(rect.right - dragX);
        });
      }
    };
    resizer.onlostpointercapture = () => {
      if (raf) { cancelAnimationFrame(raf); raf = 0; }
      resizer.classList.remove("is-dragging");
      workspace.classList.remove("is-sizing");
    };
    resizer.ondblclick = () => panel.style.removeProperty("--cp-width");
  }

  $("[data-close]").onclick = close;
  reloadBtn.onclick = () => { if (currentFile) void openFile(currentFile); };
  modeBtn.onclick = () => {
    if (!currentFile || !currentData) return;
    viewMode = viewMode === "code" ? "diff" : "code";
    modeBtn.textContent = viewMode === "code" ? "差异" : "代码";
    renderCodePreview(previewEl, currentData, currentFile, changeMap().get(currentFile.toLowerCase()) || null, viewMode);
  };
  expandBtn.onclick = () => {
    if (currentFile && currentData) {
      openExpandedPreview(currentFile, currentData, changeMap().get(currentFile.toLowerCase()) || null);
    }
  };
  copyBtn.onclick = async () => {
    const path = currentFile;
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
    if (e.key === "Escape") {
      e.preventDefault();
      close();
    }
  });

  if (workspace) {
    if (swarmResizer) {
      workspace.insertBefore(resizer, swarmResizer);
      workspace.insertBefore(panel, swarmResizer);
    } else {
      workspace.append(resizer, panel);
    }
  } else {
    document.body.append(panel);
  }

  activePreview = { key, panel, close, openFile, onChangesUpdated };
  await openFile(rel);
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
      latestRel = ch.relPath;
    }
  }
  changesByRoot.set(rootKey, map);
  if (activeDock && activeDock.key === rootKey) activeDock.onChangesUpdated();
  if (activePreview && activePreview.key === rootKey) {
    activePreview.onChangesUpdated(autoFollow ? latestRel : "");
  }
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

  // Toggle closed when clicking the project-files toolbar button again for the same root.
  if (activeDock && activeDock.key === key) {
    activeDock.close();
    return;
  }
  if (activeDock) activeDock.close();

  const layout = document.querySelector(".herdr-layout");
  const isDocked = Boolean(layout);

  const panel = node("aside", null, isDocked ? "project-files pf-dock" : "project-files pf-dock pf-floating");
  panel.id = "project-files-dock";
  panel.setAttribute("aria-label", "项目文件");
  panel.tabIndex = -1;

  panel.innerHTML =
    '<div class="pf-grip" id="pf-dock-grip" role="separator" aria-orientation="vertical" aria-label="调整项目文件栏宽度" tabindex="0"></div>' +
    '<header>' +
      '<div class="pf-head-title"><strong>项目文件</strong><small class="pf-badge">文件树</small></div>' +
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
    '</div>';

  const $ = selector => panel.querySelector(selector);
  const notice = $(".pf-notice");
  const retry = $(".pf-notice button");
  const main = $(".pf-main");
  const changedStrip = $(".pf-changed-strip");
  const revokeBtn = $("[data-revoke]");
  const reloadBtn = $("[data-reload]");
  const collapseAllBtn = $("[data-collapse-all]");
  const listEl = $(".pf-list");
  const input = $("input");
  const countEl = $(".pf-count");
  const grip = $("#pf-dock-grip");

  let closed = false;
  let token = granted.get(key);
  let selectedFile = "";
  let rootTruncated = false;

  const dirCache = new Map();
  const expanded = new Set([""]);

  const rootCode = $("header code");
  rootCode.title = rootCode.textContent = root;

  function currentChangeMap() {
    return changesByRoot.get(key) || new Map();
  }

  function status(message, canRetry) {
    main.hidden = revokeBtn.hidden = reloadBtn.hidden = collapseAllBtn.hidden = true;
    notice.hidden = false;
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
      (rootTruncated ? " · 目录过大，仅显示部分结果" : " · 点击文件在独立代码面板预览");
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
    notice.hidden = true;
    main.hidden = revokeBtn.hidden = reloadBtn.hidden = collapseAllBtn.hidden = false;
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

  if (isDocked && grip) {
    let dragRaf = 0;
    let dragX = 0;
    const widthMin = 220;
    const widthMax = () => Math.max(widthMin, Math.min(480, layout.clientWidth - 420));
    const applyWidth = (px) => {
      const clamped = Math.max(widthMin, Math.min(widthMax(), Math.round(px)));
      layout.style.setProperty("--pf-dock-width", clamped + "px");
      grip.setAttribute("aria-valuenow", String(clamped));
    };
    grip.onpointerdown = (e) => {
      if (e.button !== 0) return;
      grip.setPointerCapture(e.pointerId);
      layout.classList.add("is-sizing");
    };
    grip.onpointermove = (e) => {
      if (!grip.hasPointerCapture(e.pointerId)) return;
      dragX = e.clientX;
      if (!dragRaf) {
        dragRaf = requestAnimationFrame(() => {
          dragRaf = 0;
          applyWidth(layout.getBoundingClientRect().right - dragX);
        });
      }
    };
    grip.onlostpointercapture = () => {
      if (dragRaf) { cancelAnimationFrame(dragRaf); dragRaf = 0; }
      layout.classList.remove("is-sizing");
    };
    grip.ondblclick = () => layout.style.removeProperty("--pf-dock-width");
  }

  function close() {
    if (closed) return;
    closed = true;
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

  if (isDocked) {
    layout.append(panel);
    layout.classList.add("pf-dock-visible");
  } else {
    document.body.append(panel);
  }

  activeDock = { key, panel, close, revealInTree, highlightFile, onChangesUpdated: renderTree };

  if (token) await openTree();
  else await confirmRoot();
}
