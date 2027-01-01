import { relativeProjectFile } from "./file-preview.js";
import { escapeHtml } from "../store.js";

// File-change evidence is limited to successfully completed, structured
// operations. A path in an assistant message, shell command, or diff-looking
// prose is not evidence of an edit. These cards never open paths or run URLs.
const direct = new Map([
  ["write", "写入"], ["write_file", "写入"], ["write_to_file", "写入"], ["file_write", "写入"], ["create_file", "新增"],
  ["edit", "修改"], ["edit_file", "修改"], ["file_edit", "修改"], ["multiedit", "修改"], ["str_replace", "修改"],
  ["patch_file", "修改"], ["insert_text", "修改"], ["patch", "修改"], ["replace_file_content", "修改"], ["multi_replace_file_content", "修改"],
  ["notebookedit", "修改"], ["writefile", "写入"], ["editfile", "修改"],
  ["multi_edit", "修改"], ["str_replace_editor", "修改"], ["delete_file", "删除"],
  ["deletefile", "删除"], ["createfile", "新增"],
]);
const patch = new Map([["add", "新增"], ["update", "修改"], ["delete", "删除"]]);
const kindClass = new Map([["新增", "add"], ["写入", "write"], ["修改", "update"], ["删除", "delete"]]);
const safePath = p => typeof p === "string" && p.length <= 4096 && p.trim() &&
  !/[\u0000-\u001f\u007f\u202a-\u202e\u2066-\u2069]/.test(p);

const REVIEW_STORAGE_KEY = "herdr.changeReviews.v1";
const REVIEW_STATES = ["unreviewed", "reviewed", "flagged"];
const REVIEW_META = {
  unreviewed: { label: "标记已审阅", aria: "切换审阅状态（当前未审阅）" },
  reviewed: { label: "已审阅", aria: "切换审阅状态（当前已审阅）" },
  flagged: { label: "待关注", aria: "切换审阅状态（当前待关注）" },
};
const reviewMemory = loadReviewState();
const cardRecordMemory = new Map();

function loadReviewState() {
  const map = new Map();
  try {
    const raw = JSON.parse(globalThis.sessionStorage?.getItem(REVIEW_STORAGE_KEY) || "{}");
    if (raw && typeof raw === "object") {
      for (const [key, val] of Object.entries(raw)) {
        if (REVIEW_STATES.includes(val) && val !== "unreviewed") map.set(key, val);
      }
    }
  } catch { /* Keep review state purely in memory if sessionStorage is unavailable. */ }
  return map;
}

function saveReviewState() {
  try {
    globalThis.sessionStorage?.setItem(REVIEW_STORAGE_KEY, JSON.stringify(Object.fromEntries(reviewMemory)));
  } catch { /* Non-fatal: in-memory state stays valid for this tab. */ }
}

function reviewKey(kind, path, target, diff) {
  const raw = `${kind}\0${path}\0${target || ""}\0${typeof diff === "string" ? diff.slice(0, 160) : ""}`;
  let h = 2166136261;
  for (let i = 0; i < raw.length; i++) {
    h ^= raw.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return `chg-${(h >>> 0).toString(36)}-${raw.length.toString(36)}`;
}

// Make invisible control and bidi direction overrides visible so diffs and
// approval commands can never disguise hidden instructions.
export function sanitizeVisibleText(value) {
  return String(value ?? "").replace(
    /[\u0000-\u0008\u000b-\u001f\u007f\u061c\u200b-\u200f\u202a-\u202e\u2066-\u2069\ufeff]/gu,
    ch => ch === "\r" ? "" : "\\u" + ch.charCodeAt(0).toString(16).padStart(4, "0")
  );
}

export function looksLikeDiff(raw) {
  if (typeof raw !== "string") return false;
  const text = raw.replace(/\r\n/g, "\n");
  if (/^@@ -\d+(?:,\d+)? \+\d+(?:,\d+)? @@/m.test(text)) return true;
  if (/^diff --git /m.test(text)) return true;
  if (/^--- .+\n\+\+\+ /m.test(text)) return true;
  const lines = text.split("\n");
  if (lines.length < 2) return false;
  let plus = 0, minus = 0;
  for (const line of lines) {
    if (line.startsWith("+") && !line.startsWith("+++")) plus++;
    else if (line.startsWith("-") && !line.startsWith("---")) minus++;
  }
  return plus > 0 && minus > 0;
}

export function parseUnifiedDiff(raw, maxChars = 24000) {
  const full = sanitizeVisibleText(raw);
  const truncated = full.length > maxChars;
  const slice = truncated ? full.slice(0, maxChars) : full;
  const rawLines = slice.split("\n");
  const lines = [];
  let added = 0;
  let removed = 0;
  let hasHunks = false;
  let oldNum = null;
  let newNum = null;

  let oldLeft=0, newLeft=0;
  for (const line of rawLines) {
    const hunk = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/.exec(line);
    if (hunk) {
      hasHunks = true;
      oldNum = Number(hunk[1]);
      newNum = Number(hunk[3]);
      oldLeft=Number(hunk[2]??1);newLeft=Number(hunk[4]??1);
      lines.push({ kind: "hunk", oldNum: null, newNum: null, text: line });
      continue;
    }
    if (hasHunks && !oldLeft && !newLeft) {oldNum=null;newNum=null}
    const inside=hasHunks && (oldLeft || newLeft);
    if ((!inside || !/^[ +-]/.test(line)) && /^(diff --git |index [0-9a-f]+\.\.[0-9a-f]+|new file mode |deleted file mode |old mode |new mode |--- |\+\+\+ |rename from |rename to |\\ No newline)/.test(line)) {
      lines.push({ kind: "meta", oldNum: null, newNum: null, text: line });
      continue;
    }
    if (line.startsWith("+")) {
      if(inside && newLeft) newLeft--;
      added++;
      lines.push({ kind: "added", oldNum: null, newNum: newNum !== null ? newNum++ : null, text: line });
    } else if (line.startsWith("-")) {
      if(inside && oldLeft) oldLeft--;
      removed++;
      lines.push({ kind: "removed", oldNum: oldNum !== null ? oldNum++ : null, newNum: null, text: line });
    } else {
      if(inside && line.startsWith(" ")){oldLeft=Math.max(0,oldLeft-1);newLeft=Math.max(0,newLeft-1)}
      const o = oldNum !== null ? oldNum++ : null;
      const n = newNum !== null ? newNum++ : null;
      lines.push({ kind: "context", oldNum: o, newNum: n, text: line });
    }
  }
  return { added, removed, truncated, hasHunks, lines };
}

function statsBadgeHtml(added, removed) {
  if (!added && !removed) return "";
  return `<span class="herdr-diff-stats" aria-label="新增 ${added} 行，删除 ${removed} 行">` +
    `${added ? `<span class="diff-stat-add">+${added}</span>` : ""}` +
    `${removed ? `<span class="diff-stat-del">-${removed}</span>` : ""}</span>`;
}

// Render a structured diff into DOM nodes without innerHTML. Line numbers live
// in data attributes so textContent and clipboard copies stay pure diff lines.
export function renderDiffElement(raw, { maxChars = 24000, ariaLabel = "差异明细" } = {}) {
  const parsed = parseUnifiedDiff(raw, maxChars);
  const wrap = document.createElement("div");
  wrap.className = "herdr-diff-view" + (parsed.hasHunks ? " has-hunks" : "");
  if (parsed.added || parsed.removed) {
    const head = document.createElement("div");
    head.className = "herdr-diff-view-head";
    const stats = document.createElement("span");
    stats.className = "herdr-diff-stats";
    stats.setAttribute("aria-label", `新增 ${parsed.added} 行，删除 ${parsed.removed} 行`);
    if (parsed.added) {
      const a = document.createElement("span");
      a.className = "diff-stat-add";
      a.textContent = `+${parsed.added}`;
      stats.append(a);
    }
    if (parsed.removed) {
      const r = document.createElement("span");
      r.className = "diff-stat-del";
      r.textContent = `-${parsed.removed}`;
      stats.append(r);
    }
    head.append(stats);
    wrap.append(head);
  }
  const pre = document.createElement("pre");
  pre.className = "herdr-diff-pre";
  pre.tabIndex = 0;
  pre.setAttribute("aria-label", ariaLabel);
  parsed.lines.forEach((line, idx) => {
    if (idx > 0) pre.append("\n");
    const span = document.createElement("span");
    span.className = `diff-line diff-${line.kind}`;
    if (parsed.hasHunks && line.kind !== "hunk" && line.kind !== "meta") {
      const o = line.oldNum !== null ? String(line.oldNum) : "";
      const n = line.newNum !== null ? String(line.newNum) : "";
      span.dataset.old = o;
      span.dataset.new = n;
      span.dataset.gutter = `${o.padStart(4)} ${n.padStart(4)}`;
    }
    span.textContent = line.text;
    pre.append(span);
  });
  if (parsed.truncated) {
    pre.append("\n…差异预览已截断");
  }
  wrap.append(pre);
  return wrap;
}

function escapeDiff(diff) {
  const parsed = parseUnifiedDiff(diff, 24000);
  const preview = parsed.lines.map((line) => {
    const o = line.oldNum !== null ? String(line.oldNum) : "";
    const n = line.newNum !== null ? String(line.newNum) : "";
    const attrs = parsed.hasHunks && line.kind !== "hunk" && line.kind !== "meta"
      ? ` data-old="${o}" data-new="${n}" data-gutter="${escapeHtml(o.padStart(4) + " " + n.padStart(4))}"`
      : "";
    return `<span class="diff-line diff-${line.kind}"${attrs}>${escapeHtml(line.text)}</span>`;
  }).join("\n");
  return `<details class="herdr-diff"><summary>查看差异 ${statsBadgeHtml(parsed.added, parsed.removed)}</summary>` +
    `<pre class="${parsed.hasHunks ? "has-hunks" : ""}">` + preview +
    (parsed.truncated ? "\n…差异预览已截断" : "") + "</pre></details>";
}

const CHANGE_AGENT_LABELS = {
  native: "Aureole",
  aureole: "Aureole",
  codex: "Codex",
  claude: "Claude Code",
  gemini: "Gemini",
  opencode: "OpenCode",
  stella: "Stella",
};

export function formatAgentName(agent) {
  const raw = String(agent || "").trim();
  if (!raw) return "";
  return CHANGE_AGENT_LABELS[raw.toLowerCase()] || raw;
}

function resolveChangeSource({ file, tool, note, context }) {
  const explicitSource = String(file?.source || tool?.source || "").trim().toLowerCase();
  const isExternal = explicitSource === "external"
    || (typeof note === "string" && note.startsWith("Trail ·"));
  // Results carry provenance recorded after the edit. Earlier transcripts
  // supplied it on the input. Neither block is rewritten for display.
  const fromPreview = value => {
    if (typeof value !== "string") return value?.attribution;
    try { return JSON.parse(value)?.attribution; } catch { return null; }
  };
  const attribution = file ? file.attribution : fromPreview(tool?.output) ||
    fromPreview(tool?.args ?? tool?.input) || (tool?.files?.length === 1 ? tool.files[0].attribution : null);
  if (attribution) {
    const agent = formatAgentName(attribution.agent);
    const model = attribution.actual_model || (attribution.requested_model ? `${attribution.requested_model}（请求）` : "模型未知");
    return { label: [agent, model].filter(Boolean).join(" · "), isExternal:false };
  }
  return { label: isExternal ? "外部 · 来源未知" : "来源未知", isExternal: true };
}

function card(kind, path, move, diff, note = "", snippets = [], sourceInfo = null) {
  if (!kind || !safePath(path)) return null;
  const target = safePath(move) ? move : null;
  const hasDiff = typeof diff === "string" && diff.length > 0;
  const parsed = hasDiff ? parseUnifiedDiff(diff, 24000) : null;
  const key = reviewKey(kind, path, target, diff);
  const sourceLabel = sourceInfo?.label || "";
  const isExternal = Boolean(sourceInfo?.isExternal);
  cardRecordMemory.set(key, {
    kind,
    path: target || path,
    diff: hasDiff ? diff : "",
    note: typeof note === "string" ? note.trim() : "",
    source: sourceLabel,
    snippets: Array.isArray(snippets) ? snippets : [],
  });
  if (cardRecordMemory.size > 400) {
    const firstKey = cardRecordMemory.keys().next().value;
    if (firstKey) cardRecordMemory.delete(firstKey);
  }
  const status = reviewMemory.get(key) || "unreviewed";
  const meta = REVIEW_META[status];
  const cls = kindClass.get(kind) || "update";
  const html = `<div class="herdr-file-change is-${status}" data-review-key="${escapeHtml(key)}" data-review-status="${status}">
    <div class="herdr-change-row"><small class="herdr-change-kind is-${cls}">${kind}</small>
      <span class="herdr-change-path" dir="ltr">${escapeHtml(path)}${target ? " → " + escapeHtml(target) : ""}</span>
      ${sourceLabel ? `<small class="herdr-change-source${isExternal ? " is-external" : ""}" title="修改来源">${escapeHtml(sourceLabel)}</small>` : ""}
      ${parsed ? statsBadgeHtml(parsed.added, parsed.removed) : ""}
      <button type="button" class="btn btn-sm herdr-review-btn is-${status}" data-review-toggle aria-label="${meta.aria}" aria-pressed="${status === "reviewed"}">${meta.label}</button>
      ${kind === "删除" ? "" : '<button type="button" class="btn btn-sm" data-open-change hidden>预览</button>'}
      <button type="button" class="btn btn-sm" data-pro-only data-git-review>审阅工作树</button>
      <button type="button" class="btn btn-sm" data-copy-change="${escapeHtml(target || path)}">复制路径</button>
    </div>${hasDiff ? escapeDiff(diff) : ""}
  </div>`;
  return { html, added: parsed?.added || 0, removed: parsed?.removed || 0, hasDiff, status };
}

function updateSectionSummary(section) {
  if (!section) return;
  const summaryEl = section.querySelector("[data-review-summary]");
  if (!summaryEl) return;
  const cards = [...section.querySelectorAll(".herdr-file-change")];
  const reviewed = cards.filter(c => c.dataset.reviewStatus === "reviewed").length;
  const flagged = cards.filter(c => c.dataset.reviewStatus === "flagged").length;
  const parts = [];
  if (reviewed) parts.push(`已审阅 ${reviewed}/${cards.length}`);
  if (flagged) parts.push(`待关注 ${flagged}`);
  summaryEl.textContent = parts.join(" · ");
  summaryEl.hidden = !parts.length;
}

function applyCardStatus(el, status) {
  const safe = REVIEW_STATES.includes(status) ? status : "unreviewed";
  const meta = REVIEW_META[safe];
  el.dataset.reviewStatus = safe;
  el.classList.remove("is-unreviewed", "is-reviewed", "is-flagged");
  el.classList.add(`is-${safe}`);
  const btn = el.querySelector("[data-review-toggle]");
  if (btn) {
    btn.classList.remove("is-unreviewed", "is-reviewed", "is-flagged");
    btn.classList.add(`is-${safe}`);
    btn.textContent = meta.label;
    btn.setAttribute("aria-label", meta.aria);
    btn.setAttribute("aria-pressed", String(safe === "reviewed"));
  }
}

export function restoreChangeReviewStates(root) {
  if (!root) return;
  const sections = new Set();
  for (const el of root.querySelectorAll(".herdr-file-change[data-review-key]")) {
    const status = reviewMemory.get(el.dataset.reviewKey) || "unreviewed";
    applyCardStatus(el, status);
    const section = el.closest(".herdr-changes");
    if (section) sections.add(section);
  }
  sections.forEach(updateSectionSummary);
}

export function installChangeReviewHandlers(root) {
  if (!root || root.dataset.changeReviewBound) return;
  root.dataset.changeReviewBound = "1";
  root.addEventListener("click", (event) => {
    const toggle = event.target.closest("[data-review-toggle]");
    if (toggle) {
      const cardEl = toggle.closest(".herdr-file-change[data-review-key]");
      if (!cardEl) return;
      const key = cardEl.dataset.reviewKey;
      const current = cardEl.dataset.reviewStatus || "unreviewed";
      const next = REVIEW_STATES[(REVIEW_STATES.indexOf(current) + 1) % REVIEW_STATES.length];
      if (next === "unreviewed") reviewMemory.delete(key);
      else reviewMemory.set(key, next);
      saveReviewState();
      applyCardStatus(cardEl, next);
      updateSectionSummary(cardEl.closest(".herdr-changes"));
      return;
    }
    const expandAll = event.target.closest("[data-diff-expand-all]");
    if (expandAll) {
      const section = expandAll.closest(".herdr-changes");
      section?.querySelectorAll("details.herdr-diff").forEach(d => { d.open = true; });
      return;
    }
    const collapseAll = event.target.closest("[data-diff-collapse-all]");
    if (collapseAll) {
      const section = collapseAll.closest(".herdr-changes");
      section?.querySelectorAll("details.herdr-diff").forEach(d => { d.open = false; });
    }
  });
}

function unwrapCompactValue(val) {
  if (typeof val === "string") {
    const t = val.trim();
    if (
      (t.startsWith('"') && t.endsWith('"') && t.length >= 2) ||
      (t.startsWith("[") && t.endsWith("]")) ||
      (t.startsWith("{") && t.endsWith("}"))
    ) {
      try {
        return unwrapCompactValue(JSON.parse(t));
      } catch {
        return val;
      }
    }
    return val;
  }
  if (Array.isArray(val)) return val.map(unwrapCompactValue);
  if (val && typeof val === "object") {
    const out = {};
    for (const [k, v] of Object.entries(val)) out[k] = unwrapCompactValue(v);
    return out;
  }
  return val;
}

function synthesizeDirectDiff(name, args, toolDiff = "") {
  if (typeof toolDiff === "string" && toolDiff.trim()) return toolDiff;
  if (!args || typeof args !== "object") return "";
  if (typeof args.diff === "string" && args.diff.trim()) return args.diff;
  if (typeof args.patch === "string" && args.patch.trim()) return args.patch;
  const lines = [];
  const pushBlock = (oldText, newText) => {
    const oldStr = typeof oldText === "string" ? oldText.replace(/\r\n/g, "\n") : "";
    const newStr = typeof newText === "string" ? newText.replace(/\r\n/g, "\n") : "";
    if (!oldStr && !newStr) return;
    if (lines.length) lines.push("@@ ... @@");
    if (oldStr) {
      for (const l of oldStr.split("\n")) lines.push("-" + l);
    }
    if (newStr) {
      for (const l of newStr.split("\n")) lines.push("+" + l);
    }
  };
  const chunks = args.Edits || args.ReplacementChunks || args.edits || args.hunks;
  if (Array.isArray(chunks) && chunks.length) {
    for (const ch of chunks) {
      pushBlock(
        ch?.Target ?? ch?.TargetContent ?? ch?.target ?? ch?.old_string ?? ch?.oldText ?? ch?.old_text ?? ch?.old_str,
        ch?.Replacement ?? ch?.ReplacementContent ?? ch?.replacement ?? ch?.new_string ?? ch?.newText ?? ch?.new_text ?? ch?.new_str
      );
    }
  } else {
    const oldVal = args.target ?? args.Target ?? args.TargetContent ?? args.old_string ?? args.oldText ?? args.old_text ?? args.old_str ?? "";
    const newVal = args.replacement ?? args.Replacement ?? args.ReplacementContent ?? args.new_string ?? args.newText ?? args.new_text ?? args.new_str ?? args.content ?? args.Content ?? args.CodeContent ?? args.text ?? "";
    pushBlock(oldVal, newVal);
  }
  return lines.join("\n");
}

function isMultiFileEditsTool(name, args) {
  return Array.isArray(args?.edits) && (/(?:^|_)apply_edits$/i.test(name) ||
    (/^multi_?edit$/.test(name) && args.edits.some(e => e?.path || e?.file_path || e?.filePath)));
}

function patchFiles(input) {
  if (typeof input !== "string") return [];
  const files = [];
  for (const line of input.split(/\r?\n/)) {
    const match = /^\*\*\* (Add File|Update File|Delete File|Move to): (.+)$/.exec(line);
    if (!match) continue;
    if (match[1] === "Move to") {
      if (files.length) files.at(-1).move_path = match[2];
    } else files.push({ kind: match[1].split(" ")[0].toLowerCase(), path: match[2] });
  }
  return files;
}

function* completedEdits(tools) {
  for (const t of tools || []) {
    if (!t || t.is_error || t.isError) continue;
    const phase = t.phase || t.status;
    if (phase ? !["end", "completed", "success", "finished"].includes(phase) :
        t.is_error !== false && t.isError !== false) continue;
    let name = String(t.toolName || t.name || "").trim().toLowerCase().replace(/^mcp__.+__/, "");
    let args = t.args ?? t.input;
    if (typeof args === "string") {
      try { args = JSON.parse(args); } catch { args = { patch: args }; }
    }
    args = args && typeof args === "object" ? unwrapCompactValue(args) : {};
    if (Array.isArray(args?.files) && args.files.some(file => file?.attribution)) name = "apply_patch";
    if (!args || (name === "str_replace_editor" && !["create", "str_replace", "insert", "undo_edit"].includes(args.command))) continue;
    if (name === "apply_patch") {
      const files = t.files?.length ? t.files : args.files?.length ? args.files : patchFiles(args.patch ?? args.input);
      if (!Array.isArray(files)) continue;
      args = { ...args, files: files.map(f => ({ ...f, kind: f?.kind?.type || f?.kind || "update",
        move_path: f?.move_path || f?.movePath || f?.kind?.move_path || f?.kind?.movePath })) };
    } else if (isMultiFileEditsTool(name, args)) {
      args = { ...args, edits: args.edits.map(e => ({ ...e, path: e?.path || e?.file_path || e?.filePath })) };
    }
    const commonNote = args.explanation || args.description || args.summary || args.reason || args.note || args.comment || args.Description || "";
    yield { t, name, args, commonNote };
  }
}

// Keep filesystem evidence out of the agent's actual tool transcript.
export function withTrailFiles(tools, files, cwd) {
  if (!files?.length || !cwd) return tools || [];
  const seen = new Set(extractTurnChanges(tools, cwd).map(c => c.relPath.toLowerCase()));
  const extra = files.filter(file => {
    const key = changeRelativePath(cwd, file?.path)?.toLowerCase();
    if (!key || seen.has(key)) return false;
    seen.add(key);
    return true;
  }).map(file => ({ ...file, source: file.attribution ? "structured" : "external" }));
  return extra.length ? [...(tools || []), { name: "apply_patch", phase: "end", source: "external", files: extra }] : tools || [];
}

export function changeCards(tools, context = {}) {
  const cards = [];
  let totalAdded = 0;
  let totalRemoved = 0;
  let diffCount = 0;
  let reviewedCount = 0;
  let flaggedCount = 0;
  for (const { t, name, args, commonNote } of completedEdits(tools)) {
    if (name === "apply_patch") {
      const files = args.files;
      if (!Array.isArray(files)) continue;
      for (const f of files) {
        const note = f?.note || f?.description || commonNote;
        const sourceInfo = resolveChangeSource({ file: f, tool: t, note, context });
        const result = card(patch.get(f?.kind), f?.path, f?.move_path, f?.diff, note, [], sourceInfo);
        if (result) {
          cards.push(result.html);
          totalAdded += result.added;
          totalRemoved += result.removed;
          if (result.hasDiff) diffCount++;
          if (result.status === "reviewed") reviewedCount++;
          if (result.status === "flagged") flaggedCount++;
        }
      }
    } else if (isMultiFileEditsTool(name, args)) {
      const sourceInfo = resolveChangeSource({ tool: t, note: commonNote, context });
      for (const ed of args.edits) {
        const kind = typeof ed?.create === "string" ? "写入" : "修改";
        const synthDiff = typeof ed?.create === "string"
          ? synthesizeDirectDiff("write", { content: ed.create })
          : synthesizeDirectDiff("edit", { hunks: ed?.hunks });
        const snippets = typeof ed?.create === "string"
          ? [{ old: "", next: ed.create }]
          : (ed?.hunks || []).map(h => ({ old: h?.target || "", next: h?.replacement || "" })).filter(s => s.next);
        const result = card(kind, ed?.path, null, synthDiff, commonNote, snippets, sourceInfo);
        if (result) {
          cards.push(result.html);
          totalAdded += result.added;
          totalRemoved += result.removed;
          if (result.hasDiff) diffCount++;
          if (result.status === "reviewed") reviewedCount++;
          if (result.status === "flagged") flaggedCount++;
        }
      }
    } else if (direct.has(name)) {
      const rawPath = args.file_path || args.filePath || args.path || args.Path || args.TargetFile || args.target_file || args.notebook_path || args.filename || args.file;
      const synthDiff = synthesizeDirectDiff(name, args, t.diff || "");
      const snippets = [];
      const rep = args?.replacement ?? args?.Replacement ?? args?.ReplacementContent ?? args?.new_string ?? args?.newText ?? args?.new_text ?? args?.new_str ?? args?.content ?? args?.Content ?? args?.CodeContent ?? args?.text;
      const old = args?.target ?? args?.Target ?? args?.TargetContent ?? args?.old_string ?? args?.oldText ?? args?.old_text ?? args?.old_str;
      if (typeof rep === "string" && rep.length) snippets.push({ old: typeof old === "string" ? old : "", next: rep });
      const chunks = args?.Edits || args?.ReplacementChunks || args?.edits;
      if (Array.isArray(chunks)) {
        for (const ch of chunks) {
          const chRep = ch?.Replacement ?? ch?.ReplacementContent ?? ch?.replacement ?? ch?.new_string ?? ch?.newText ?? ch?.new_text ?? ch?.new_str;
          const chOld = ch?.Target ?? ch?.TargetContent ?? ch?.target ?? ch?.old_string ?? ch?.oldText ?? ch?.old_text ?? ch?.old_str;
          if (typeof chRep === "string" && chRep.length) snippets.push({ old: typeof chOld === "string" ? chOld : "", next: chRep });
        }
      }
      const sourceInfo = resolveChangeSource({ tool: t, note: commonNote, context });
      const result = card(direct.get(name), rawPath, null, synthDiff, commonNote, snippets, sourceInfo);
      if (result) {
        cards.push(result.html);
        totalAdded += result.added;
        totalRemoved += result.removed;
        if (result.hasDiff) diffCount++;
        if (result.status === "reviewed") reviewedCount++;
        if (result.status === "flagged") flaggedCount++;
      }
    }
  }
  if (!cards.length) return "";
  const reviewParts = [];
  if (reviewedCount) reviewParts.push(`已审阅 ${reviewedCount}/${cards.length}`);
  if (flaggedCount) reviewParts.push(`待关注 ${flaggedCount}`);
  const actions = diffCount
    ? `<div class="herdr-changes-actions">
        <button type="button" class="btn btn-sm" data-diff-expand-all>全部展开</button>
        <button type="button" class="btn btn-sm" data-diff-collapse-all>全部收起</button>
      </div>`
    : "";
  const head = `<div class="herdr-changes-head">
    <span class="herdr-changes-count">变更文件 · ${cards.length}</span>
    ${statsBadgeHtml(totalAdded, totalRemoved)}
    <span class="herdr-review-summary" data-review-summary${reviewParts.length ? "" : " hidden"}>${escapeHtml(reviewParts.join(" · "))}</span>
    ${actions}
  </div>`;
  return `<section class="herdr-changes" aria-label="已完成的文件操作">${head}${cards.join("")}</section>`;
}

// Displayed paths may be absolute or outside the workspace. For preview, only
// offer paths that can be expressed as a clean project-relative path. The
// native project viewer is still responsible for validating its directory grant.
export function changeRelativePath(cwd, path) {
  return relativeProjectFile(cwd, path);
}

export function getChangeRecordForCard(key, cwd) {
  if (!key || !cwd) return null;
  const saved = cardRecordMemory.get(key);
  if (!saved) return null;
  const rel = changeRelativePath(cwd, saved.path);
  if (!rel) return null;
  const rec = {
    relPath: rel,
    kind: saved.kind || "修改",
    source: saved.source || "",
    added: 0,
    removed: 0,
    addedLines: new Set(),
    removedBefore: new Map(),
    diffs: saved.diff ? [saved.diff] : [],
    snippets: saved.snippets || [],
    notes: saved.note ? [saved.note] : [],
  };
  if (saved.diff) {
    const parsed = parseUnifiedDiff(saved.diff, 48000);
    rec.added = parsed.added;
    rec.removed = parsed.removed;
    if (parsed.hasHunks) {
      let pendingRemoved = [];
      let lastNewLine = 1;
      for (const line of parsed.lines) {
        if (line.kind === "hunk" || line.kind === "meta") { pendingRemoved = []; continue; }
        if (line.kind === "removed") {
          pendingRemoved.push(line.text.slice(1));
        } else if (line.kind === "added") {
          const ln = line.newNum ?? lastNewLine;
          lastNewLine = ln + 1;
          rec.addedLines.add(ln);
          if (pendingRemoved.length) {
            rec.removedBefore.set(ln, [...(rec.removedBefore.get(ln) || []), ...pendingRemoved]);
            pendingRemoved = [];
          }
        } else {
          const ln = line.newNum ?? lastNewLine;
          lastNewLine = ln + 1;
          if (pendingRemoved.length) {
            rec.removedBefore.set(ln, [...(rec.removedBefore.get(ln) || []), ...pendingRemoved]);
            pendingRemoved = [];
          }
        }
      }
    }
  }
  return rec;
}

export function extractTurnChanges(tools, cwd, assistantText = "") {
  if (!cwd) return [];
  const byRel = new Map();

  // Extract optional explicit agent annotations from assistant prose:
  // `[file-note: path/to/file] explanation` or `> note(path/to/file): explanation`
  const proseNotes = new Map();
  if (typeof assistantText === "string" && assistantText.trim()) {
    const noteRe = /\[(?:file-note|note|说明)\s*:\s*([^\]]+)\]\s*(.+)/gi;
    let m;
    while ((m = noteRe.exec(assistantText)) !== null) {
      const rel = changeRelativePath(cwd, m[1].trim());
      const note = m[2].trim();
      if (rel && note) {
        const key = rel.toLowerCase();
        if (!proseNotes.has(key)) proseNotes.set(key, []);
        proseNotes.get(key).push(note);
      }
    }
  }

  const ensure = (rawPath, kind) => {
    const rel = changeRelativePath(cwd, rawPath);
    if (!rel) return null;
    const key = rel.toLowerCase();
    let rec = byRel.get(key);
    if (!rec) {
      rec = {
        relPath: rel,
        kind: kind || "修改",
        added: 0,
        removed: 0,
        addedLines: new Set(),
        removedBefore: new Map(),
        diffs: [],
        snippets: [],
        notes: [...(proseNotes.get(key) || [])],
      };
      byRel.set(key, rec);
    } else if (kind && rec.kind === "修改" && kind !== "修改") {
      rec.kind = kind;
    }
    return rec;
  };

  const pushNote = (rec, raw) => {
    if (!rec || typeof raw !== "string") return;
    const text = raw.trim();
    if (text && !rec.notes.includes(text)) rec.notes.push(text);
  };

  const applyDiffToRec = (rec, diffText) => {
    if (!rec || typeof diffText !== "string" || !diffText.trim()) return;
    rec.diffs.push(diffText);
    const parsed = parseUnifiedDiff(diffText, 48000);
    rec.added += parsed.added;
    rec.removed += parsed.removed;
    let pendingRemoved = [];
    let lastNewLine = 1;
    for (const line of parsed.lines) {
      if (line.kind === "hunk" || line.kind === "meta") {
        pendingRemoved = [];
        continue;
      }
      if (line.kind === "removed") {
        pendingRemoved.push(line.text.slice(1));
      } else if (line.kind === "added") {
        const ln = line.newNum ?? lastNewLine;
        lastNewLine = ln + 1;
        rec.addedLines.add(ln);
        if (pendingRemoved.length) {
          const existing = rec.removedBefore.get(ln) || [];
          existing.push(...pendingRemoved);
          rec.removedBefore.set(ln, existing);
          pendingRemoved = [];
        }
      } else {
        const ln = line.newNum ?? lastNewLine;
        lastNewLine = ln + 1;
        if (pendingRemoved.length) {
          const existing = rec.removedBefore.get(ln) || [];
          existing.push(...pendingRemoved);
          rec.removedBefore.set(ln, existing);
          pendingRemoved = [];
        }
      }
    }
  };

  for (const { t, name, args, commonNote } of completedEdits(tools)) {

    if (name === "apply_patch") {
      const files = args.files;
      if (!Array.isArray(files)) continue;
      for (const f of files) {
        const rec = ensure(f?.move_path || f?.path, patch.get(f?.kind) || "修改");
        if (!rec) continue;
        applyDiffToRec(rec, f?.diff);
        pushNote(rec, f?.note || f?.description || commonNote);
      }
    } else if (isMultiFileEditsTool(name, args)) {
      for (const ed of args.edits) {
        const rec = ensure(ed?.path, typeof ed?.create === "string" ? "写入" : "修改");
        if (!rec) continue;
        pushNote(rec, commonNote);
        if (typeof ed?.create === "string") {
          rec.diffs.push(synthesizeDirectDiff("write", { content: ed.create }));
          rec.snippets.push({ old: "", next: ed.create });
          rec.added += ed.create.split(/\r?\n/).length;
        } else if (Array.isArray(ed?.hunks)) {
          rec.diffs.push(synthesizeDirectDiff("edit", { hunks: ed.hunks }));
          for (const h of ed.hunks) {
            if (typeof h?.replacement === "string" && h.replacement.length) {
              rec.snippets.push({ old: typeof h.target === "string" ? h.target : "", next: h.replacement });
              rec.added += h.replacement.split(/\r?\n/).length;
              if (typeof h.target === "string" && h.target.length) rec.removed += h.target.split(/\r?\n/).length;
            }
          }
        }
      }
    } else if (direct.has(name)) {
      const rawPath = args.file_path || args.filePath || args.path || args.Path || args.TargetFile || args.target_file || args.notebook_path || args.filename || args.file;
      const rec = ensure(rawPath, direct.get(name));
      if (!rec) continue;
      pushNote(rec, commonNote);
      if (typeof t.diff === "string" && t.diff.trim()) {
        applyDiffToRec(rec, t.diff);
      } else {
        const synthDiff = synthesizeDirectDiff(name, args);
        if (synthDiff) rec.diffs.push(synthDiff);
        const rep = args?.replacement ?? args?.Replacement ?? args?.ReplacementContent ?? args?.new_string ?? args?.newText ?? args?.new_text ?? args?.new_str ?? args?.content ?? args?.Content ?? args?.CodeContent ?? args?.text;
        const old = args?.target ?? args?.Target ?? args?.TargetContent ?? args?.old_string ?? args?.oldText ?? args?.old_text ?? args?.old_str;
        if (typeof rep === "string" && rep.length) {
          rec.snippets.push({ old: typeof old === "string" ? old : "", next: rep });
          const repLines = rep.split(/\r?\n/).length;
          const oldLines = typeof old === "string" && old.length ? old.split(/\r?\n/).length : 0;
          rec.added += repLines;
          rec.removed += oldLines;
        }
        const chunks = args?.Edits || args?.ReplacementChunks || args?.edits;
        if (Array.isArray(chunks)) {
          for (const ch of chunks) {
            const chRep = ch?.Replacement ?? ch?.ReplacementContent ?? ch?.replacement ?? ch?.new_string ?? ch?.newText ?? ch?.new_text ?? ch?.new_str;
            const chOld = ch?.Target ?? ch?.TargetContent ?? ch?.target ?? ch?.old_string ?? ch?.oldText ?? ch?.old_text ?? ch?.old_str;
            if (typeof chRep === "string" && chRep.length) {
              rec.snippets.push({ old: typeof chOld === "string" ? chOld : "", next: chRep });
              rec.added += chRep.split(/\r?\n/).length;
              if (typeof chOld === "string" && chOld.length) rec.removed += chOld.split(/\r?\n/).length;
            }
          }
        }
      }
    }
  }

  return [...byRel.values()];
}

export function prepareChangeButtons(root, cwd) {
  for (const el of root.querySelectorAll("[data-git-review]")) el.hidden = !cwd;
  for (const el of root.querySelectorAll("[data-open-change]")) {
    const path = el.nextElementSibling?.dataset.copyChange
      || el.closest(".herdr-file-change")?.querySelector("[data-copy-change]")?.dataset.copyChange;
    el.hidden = !changeRelativePath(cwd, path);
  }
  restoreChangeReviewStates(root);
}
