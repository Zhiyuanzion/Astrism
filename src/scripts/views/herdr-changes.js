import { escapeHtml } from "../store.js";

// File-change evidence is limited to successfully completed, structured
// operations. A path in an assistant message, shell command, or diff-looking
// prose is not evidence of an edit. These cards never open paths or run URLs.
const direct = new Map([
  ["write", "写入"], ["write_file", "写入"], ["edit", "修改"],
  ["edit_file", "修改"], ["multiedit", "修改"], ["notebookedit", "修改"],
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

  for (const line of rawLines) {
    const hunk = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(line);
    if (hunk) {
      hasHunks = true;
      oldNum = Number(hunk[1]);
      newNum = Number(hunk[2]);
      lines.push({ kind: "hunk", oldNum: null, newNum: null, text: line });
      continue;
    }
    if (/^(diff --git |index [0-9a-f]+\.\.[0-9a-f]+|new file mode |deleted file mode |old mode |new mode |--- |\+\+\+ |rename from |rename to |\\ No newline)/.test(line)) {
      lines.push({ kind: "meta", oldNum: null, newNum: null, text: line });
      continue;
    }
    if (line.startsWith("+")) {
      added++;
      lines.push({ kind: "added", oldNum: null, newNum: newNum !== null ? newNum++ : null, text: line });
    } else if (line.startsWith("-")) {
      removed++;
      lines.push({ kind: "removed", oldNum: oldNum !== null ? oldNum++ : null, newNum: null, text: line });
    } else {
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

function card(kind, path, move, diff) {
  if (!kind || !safePath(path)) return null;
  const target = safePath(move) ? move : null;
  const hasDiff = typeof diff === "string" && diff.length > 0;
  const parsed = hasDiff ? parseUnifiedDiff(diff, 24000) : null;
  const key = reviewKey(kind, path, target, diff);
  const status = reviewMemory.get(key) || "unreviewed";
  const meta = REVIEW_META[status];
  const cls = kindClass.get(kind) || "update";
  const html = `<div class="herdr-file-change is-${status}" data-review-key="${escapeHtml(key)}" data-review-status="${status}">
    <div class="herdr-change-row"><small class="herdr-change-kind is-${cls}">${kind}</small>
      <span class="herdr-change-path" dir="ltr">${escapeHtml(path)}${target ? " → " + escapeHtml(target) : ""}</span>
      ${parsed ? statsBadgeHtml(parsed.added, parsed.removed) : ""}
      <button type="button" class="btn btn-sm herdr-review-btn is-${status}" data-review-toggle aria-label="${meta.aria}" aria-pressed="${status === "reviewed"}">${meta.label}</button>
      ${kind === "删除" ? "" : '<button type="button" class="btn btn-sm" data-open-change hidden>预览</button>'}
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

export function changeCards(tools) {
  const cards = [];
  let totalAdded = 0;
  let totalRemoved = 0;
  let diffCount = 0;
  let reviewedCount = 0;
  let flaggedCount = 0;
  for (const t of tools || []) {
    if (!t || t.is_error || t.isError || (t.phase ? t.phase !== "end" : t.is_error !== false)) continue;
    const name = String(t.toolName || t.name || "").toLowerCase();
    let args = t.args || t.input;
    if (typeof args === "string") {
      try { args = JSON.parse(args); } catch { continue; }
    }
    if (name === "apply_patch") {
      const files = t.files || args?.files;
      if (!Array.isArray(files)) continue;
      for (const f of files) {
        const result = card(patch.get(f?.kind), f?.path, f?.move_path, f?.diff);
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
      const result = card(direct.get(name), args?.file_path || args?.path || args?.notebook_path);
      if (result) {
        cards.push(result.html);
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
  if (!safePath(cwd) || !safePath(path)) return null;
  const win = /^[a-z]:[\\/]/i.test(cwd);
  if (!win || /[:*?"<>|]/.test(cwd.slice(2))) return null;
  const root = cwd.replace(/\\/g, "/").replace(/\/+$/, "");
  if (!root || /^[a-z]:$/i.test(root)) return null;
  let rel = path.replace(/\\/g, "/").replace(/^\.\//, "");
  const prefix = root + "/";
  if (rel.toLowerCase().startsWith(prefix.toLowerCase())) {
    rel = rel.slice(prefix.length);
  }
  if (/[:*?"<>|]/.test(rel) || rel.split("/").some(s => !s || s === "." || s === ".." || /[. ]$/.test(s))) return null;
  return rel;
}

export function prepareChangeButtons(root, cwd) {
  for (const el of root.querySelectorAll("[data-open-change]")) {
    const path = el.nextElementSibling?.dataset.copyChange
      || el.closest(".herdr-file-change")?.querySelector("[data-copy-change]")?.dataset.copyChange;
    el.hidden = !changeRelativePath(cwd, path);
  }
  restoreChangeReviewStates(root);
}
