// Iris 3-Tier Visualization compiler & streaming-safe AST builder.
// Pure module (no DOM, no eval, no innerHTML): safe for browser and Node tests.

export const IRIS_TIERS = Object.freeze(["light", "standard", "boost"]);

export function normalizeTier(raw, fallback = "standard") {
  const s = String(raw ?? "").trim().toLowerCase();
  if (s === "light" || s === "standard" || s === "boost") return s;
  return fallback;
}

export const ALLOWLIST_CONTAINER_TAGS = new Set([
  "ui-card",
  "ui-metrics",
  "ui-table",
  "ui-collapse",
  "ui-form",
  "ui-tabs",
  "ui-tab",
  "ui-checklist",
]);

export const ALLOWLIST_LEAF_TAGS = new Set([
  "ui-metric",
  "ui-row",
  "ui-input",
  "ui-button",
  "ui-progress",
  "ui-chart",
  "ui-check",
]);

export const ALLOWLIST_TAGS = new Set([...ALLOWLIST_CONTAINER_TAGS, ...ALLOWLIST_LEAF_TAGS]);

const ALLOWLIST_TONES = new Set([
  "",
  "neutral",
  "info",
  "blue",
  "success",
  "warn",
  "gold",
  "danger",
  "violet",
]);

const ALLOWLIST_ACTIONS = new Set(["set", "toggle", "increment", "reset", "copy", "submit", "dispatch"]);
const ALLOWLIST_INPUT_TYPES = new Set(["text", "number", "select"]);
const ALLOWLIST_CHART_TYPES = new Set(["bar", "sparkline"]);
const FORBIDDEN_KEYS = new Set(["__proto__", "constructor", "prototype"]);

const TAG_NAMES_PATTERN = [...ALLOWLIST_TAGS].join("|");
const MARKUP_DETECT_RE = new RegExp(
  `<(?:${TAG_NAMES_PATTERN}|ui-boost)(?=[\\s/>]|$)|\`\`\`(?:ui-spec|hub-ui|iris-boost)\\b`,
  "i",
);

const DEFAULT_MAX_NODES = 240;
const MAX_TABLE_ROWS = 120;
const MAX_TABLE_COLS = 16;
const MAX_CHART_POINTS = 64;
const MAX_TABS = 16;
const MAX_CHECKS = 120;
const MAX_ATTR_LEN = 4000;

export function escapeHtml(value) {
  return String(value ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

export function isSafeStateKey(key) {
  return (
    typeof key === "string" &&
    key.length > 0 &&
    key.length <= 64 &&
    /^[a-zA-Z_][a-zA-Z0-9_.-]*$/.test(key) &&
    !FORBIDDEN_KEYS.has(key)
  );
}

export function sanitizeUrl(raw) {
  const value = String(raw ?? "").trim();
  if (!value) return "";
  if (/^[\s\u0000-\u001f]*(?:javascript|vbscript|data):/i.test(value)) return "";
  if ((value.startsWith("/") && !value.startsWith("//")) || value.startsWith("#") || value.startsWith("?")) return value;
  try {
    const parsed = new URL(value);
    if (parsed.protocol === "http:" || parsed.protocol === "https:") return parsed.href;
  } catch {
    return "";
  }
  return "";
}

function sanitizeTone(raw) {
  const value = String(raw ?? "").trim().toLowerCase();
  if (!ALLOWLIST_TONES.has(value)) return "";
  if (value === "info") return "blue";
  if (value === "warn") return "gold";
  return value === "neutral" ? "" : value;
}

function toBool(raw, fallback = false) {
  if (typeof raw === "boolean") return raw;
  if (typeof raw === "number") return raw !== 0;
  if (typeof raw !== "string") return fallback;
  const v = raw.trim().toLowerCase();
  if (v === "true" || v === "1" || v === "yes" || v === "on") return true;
  if (v === "false" || v === "0" || v === "no" || v === "off") return false;
  return fallback;
}

function toFiniteNumber(raw, fallback = 0) {
  if (typeof raw === "number" && Number.isFinite(raw)) return raw;
  const s = String(raw ?? "").trim().replace(/%$/, "");
  if (!s) return fallback;
  const n = Number(s);
  return Number.isFinite(n) ? n : fallback;
}

function clip(value, max = 500) {
  const s = String(value ?? "");
  return s.length > max ? s.slice(0, max) : s;
}

export function hasMarkup(raw) {
  if (typeof raw !== "string" || raw.length < 7) return false;
  return MARKUP_DETECT_RE.test(raw);
}

// Parse attributes from inside a tag header; drops all on* handlers and dangerous attrs.
function parseAttributes(attrString, warnings) {
  const attrs = Object.create(null);
  let i = 0;
  const len = attrString.length;

  while (i < len) {
    while (i < len && /\s/.test(attrString[i])) i++;
    if (i >= len || attrString[i] === "/") break;

    const nameStart = i;
    while (i < len && /[a-zA-Z0-9_:-]/.test(attrString[i])) i++;
    const rawName = attrString.slice(nameStart, i);
    if (!rawName) {
      i++;
      continue;
    }
    const name = rawName.toLowerCase();

    while (i < len && /\s/.test(attrString[i])) i++;
    let value = "true";
    if (i < len && attrString[i] === "=") {
      i++;
      while (i < len && /\s/.test(attrString[i])) i++;
      if (i < len && (attrString[i] === '"' || attrString[i] === "'")) {
        const quote = attrString[i++];
        const valStart = i;
        while (i < len && attrString[i] !== quote) i++;
        value = attrString.slice(valStart, i);
        if (i < len) i++;
      } else {
        const valStart = i;
        while (i < len && !/\s/.test(attrString[i]) && attrString[i] !== ">") i++;
        value = attrString.slice(valStart, i);
      }
    }

    if (
      FORBIDDEN_KEYS.has(name) ||
      name.startsWith("on") ||
      name === "style" ||
      name === "srcdoc" ||
      name === "formaction" ||
      name === "xlink:href"
    ) {
      warnings.push(`已拦截不安全属性: ${name}`);
      continue;
    }

    attrs[name] = clip(decodeEntities(value), MAX_ATTR_LEN);
  }
  return attrs;
}

function decodeEntities(text) {
  return String(text ?? "")
    .replace(/&quot;/g, '"')
    .replace(/&#39;/g, "'")
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&amp;/g, "&");
}

function splitCsvLine(line) {
  const out = [];
  let cur = "";
  let inQuote = false;
  let quoteChar = "";
  for (let i = 0; i < line.length; i++) {
    const ch = line[i];
    if (inQuote) {
      if (ch === quoteChar) {
        if (line[i + 1] === quoteChar) {
          cur += quoteChar;
          i++;
        } else {
          inQuote = false;
        }
      } else {
        cur += ch;
      }
    } else if ((ch === '"' || ch === "'") && cur.trim() === "") {
      inQuote = true;
      quoteChar = ch;
    } else if (ch === ",") {
      out.push(cur.trim());
      cur = "";
    } else {
      cur += ch;
    }
  }
  out.push(cur.trim());
  return out;
}

function parseList(raw) {
  if (Array.isArray(raw)) return raw.map((x) => clip(x, 120).trim()).filter(Boolean);
  const s = String(raw ?? "").trim();
  if (!s) return [];
  if (s.includes("|")) {
    return s
      .split("|")
      .map((x) => clip(x, 120).trim())
      .filter(Boolean);
  }
  return splitCsvLine(s)
    .map((x) => clip(x, 120))
    .filter(Boolean);
}

function parseTableRowsFromText(text) {
  const rows = [];
  const lines = String(text ?? "").split("\n");
  for (const rawLine of lines) {
    const line = rawLine.trim();
    if (!line) continue;
    if (line.includes("|") && /^\|?\s*:?-{1,}:?\s*(?:\|\s*:?-{1,}:?\s*)*\|?$/.test(line)) continue;
    let cells;
    if (line.includes("|")) {
      const stripped = line.replace(/^\|/, "").replace(/\|$/, "");
      cells = stripped.split("|").map((c) => clip(c.trim(), 240));
    } else {
      cells = splitCsvLine(line).map((c) => clip(c, 240));
    }
    if (cells.length) rows.push(cells.slice(0, MAX_TABLE_COLS));
    if (rows.length >= MAX_TABLE_ROWS) break;
  }
  return rows;
}

export function parseChartData(raw) {
  if (Array.isArray(raw)) {
    return raw
      .slice(0, MAX_CHART_POINTS)
      .map((item, idx) => {
        if (typeof item === "number") return { label: String(idx + 1), value: Number.isFinite(item) ? item : 0 };
        if (item && typeof item === "object") {
          return {
            label: clip(item.label ?? item.name ?? item.x ?? idx + 1, 32),
            value: toFiniteNumber(item.value ?? item.y ?? 0, 0),
          };
        }
        return null;
      })
      .filter(Boolean);
  }

  const s = String(raw ?? "").trim();
  if (!s) return [];

  if (s.startsWith("[")) {
    try {
      const parsed = JSON.parse(s);
      if (Array.isArray(parsed)) return parseChartData(parsed);
    } catch {
      return [];
    }
  }

  const parts = splitCsvLine(s).filter(Boolean).slice(0, MAX_CHART_POINTS);
  const points = [];
  for (let i = 0; i < parts.length; i++) {
    const part = parts[i];
    const sep = part.lastIndexOf(":");
    if (sep > 0) {
      const label = clip(part.slice(0, sep).trim(), 32);
      const val = toFiniteNumber(part.slice(sep + 1).trim(), NaN);
      if (Number.isFinite(val)) points.push({ label: label || String(i + 1), value: val });
    } else {
      const val = toFiniteNumber(part, NaN);
      if (Number.isFinite(val)) points.push({ label: String(i + 1), value: val });
    }
  }
  return points;
}

function createStateMap() {
  return Object.create(null);
}

function setInitialState(state, key, value) {
  if (!isSafeStateKey(key)) return;
  if (!Object.prototype.hasOwnProperty.call(state, key)) {
    state[key] = value;
  }
}

function makeBudget(maxNodes) {
  const limit = Number.isInteger(maxNodes) && maxNodes > 0 ? maxNodes : DEFAULT_MAX_NODES;
  return {
    count: 0,
    limit,
    take(warnings) {
      if (this.count >= this.limit) {
        if (this.count === this.limit) warnings.push(`已达到组件节点上限 (${this.limit})`);
        this.count++;
        return false;
      }
      this.count++;
      return true;
    },
  };
}

function findTagEnd(text, startIndex) {
  let quote = "";
  for (let i = startIndex; i < text.length; i++) {
    const ch = text[i];
    if (quote) {
      if (ch === quote) quote = "";
      continue;
    }
    if (ch === '"' || ch === "'") quote = ch;
    else if (ch === ">") return i;
  }
  return -1;
}

let autoSeq = 0;

function nextId(prefix) {
  return `${prefix}-${++autoSeq}`;
}

function buildElementNode(tag, attrs, state, warnings) {
  const name = tag.toLowerCase();
  if (name === "ui-card") {
    return {
      type: "card",
      title: clip(attrs.title ?? "", 160),
      subtitle: clip(attrs.subtitle ?? "", 220),
      tone: sanitizeTone(attrs.tone),
      children: [],
    };
  }
  if (name === "ui-metrics") {
    return { type: "metrics", children: [] };
  }
  if (name === "ui-metric") {
    const bind = isSafeStateKey(attrs.bind) ? attrs.bind : "";
    const value = clip(attrs.value ?? "", 80);
    if (bind) setInitialState(state, bind, value);
    return {
      type: "metric",
      label: clip(attrs.label ?? "指标", 80),
      value,
      delta: clip(attrs.delta ?? "", 40),
      sub: clip(attrs.sub ?? "", 120),
      tone: sanitizeTone(attrs.tone),
      bind,
    };
  }
  if (name === "ui-table") {
    return {
      type: "table",
      id: isSafeStateKey(attrs.id) ? attrs.id : "",
      title: clip(attrs.title ?? "", 140),
      columns: parseList(attrs.columns).slice(0, MAX_TABLE_COLS),
      sortable: toBool(attrs.sortable, false),
      filterable: toBool(attrs.filterable, false),
      rows: [],
    };
  }
  if (name === "ui-row") {
    const rawCells = attrs.cells ?? attrs.values ?? "";
    const cells = parseList(rawCells).slice(0, MAX_TABLE_COLS);
    return { type: "row", cells };
  }
  if (name === "ui-tabs") {
    return {
      type: "tabs",
      id: isSafeStateKey(attrs.id) ? attrs.id : "",
      title: clip(attrs.title ?? "", 140),
      active: attrs.active ? clip(attrs.active, 64) : "",
      children: [],
    };
  }
  if (name === "ui-tab") {
    return {
      type: "tab",
      id: isSafeStateKey(attrs.id) ? attrs.id : "",
      title: clip(attrs.title ?? "标签页", 80),
      active: toBool(attrs.active, false),
      children: [],
    };
  }
  if (name === "ui-checklist") {
    return {
      type: "checklist",
      id: isSafeStateKey(attrs.id) ? attrs.id : "",
      title: clip(attrs.title ?? "", 140),
      children: [],
    };
  }
  if (name === "ui-check") {
    const id = isSafeStateKey(attrs.id) ? attrs.id : "";
    const checked = toBool(attrs.checked, false);
    return {
      type: "check",
      id,
      label: clip(attrs.label ?? "检查项", 240),
      note: clip(attrs.note ?? "", 240),
      checked,
      tone: sanitizeTone(attrs.tone),
    };
  }
  if (name === "ui-collapse") {
    return {
      type: "collapse",
      title: clip(attrs.title ?? "展开详情", 160),
      open: toBool(attrs.open, false),
      children: [],
    };
  }
  if (name === "ui-form") {
    const id = isSafeStateKey(attrs.id) ? attrs.id : nextId("form");
    return {
      type: "form",
      id,
      title: clip(attrs.title ?? "", 140),
      submitLabel: clip(attrs["submit-label"] ?? attrs.submitlabel ?? "提交", 60),
      children: [],
    };
  }
  if (name === "ui-input") {
    const rawType = String(attrs.type ?? "text").trim().toLowerCase();
    const inputType = ALLOWLIST_INPUT_TYPES.has(rawType) ? rawType : "text";
    const fieldName = isSafeStateKey(attrs.name) ? attrs.name : "";
    const options = inputType === "select" ? parseList(attrs.options).slice(0, 40) : [];
    const rawValue = attrs.value ?? (inputType === "select" ? options[0] ?? "" : "");
    const value = inputType === "number" ? toFiniteNumber(rawValue, 0) : clip(rawValue, 300);
    if (fieldName) setInitialState(state, fieldName, value);
    return {
      type: "input",
      name: fieldName,
      label: clip(attrs.label ?? fieldName ?? "输入", 100),
      inputType,
      options,
      value,
      placeholder: clip(attrs.placeholder ?? "", 120),
      min: attrs.min !== undefined ? toFiniteNumber(attrs.min, undefined) : undefined,
      max: attrs.max !== undefined ? toFiniteNumber(attrs.max, undefined) : undefined,
      step: attrs.step !== undefined ? toFiniteNumber(attrs.step, undefined) : undefined,
    };
  }
  if (name === "ui-button") {
    const rawAction = String(attrs.action ?? "set").trim().toLowerCase();
    const action = ALLOWLIST_ACTIONS.has(rawAction) ? rawAction : "set";
    if (!ALLOWLIST_ACTIONS.has(rawAction) && rawAction) {
      warnings.push(`不支持的按钮动作已降级为 set: ${rawAction}`);
    }
    const target = isSafeStateKey(attrs.target) ? attrs.target : "";
    const step = toFiniteNumber(attrs.step ?? 1, 1);
    return {
      type: "button",
      action,
      label: clip(attrs.label ?? "执行", 80),
      tone: sanitizeTone(attrs.tone),
      target,
      value: attrs.value !== undefined ? clip(attrs.value, 300) : "",
      step,
      text: clip(attrs.text ?? "", 2000),
    };
  }
  if (name === "ui-progress") {
    const max = Math.max(0.0001, toFiniteNumber(attrs.max ?? 100, 100));
    const value = Math.max(0, Math.min(max, toFiniteNumber(attrs.value ?? 0, 0)));
    const bind = isSafeStateKey(attrs.bind) ? attrs.bind : "";
    if (bind) setInitialState(state, bind, value);
    return {
      type: "progress",
      label: clip(attrs.label ?? "", 120),
      value,
      max,
      tone: sanitizeTone(attrs.tone),
      bind,
    };
  }
  if (name === "ui-chart") {
    const rawType = String(attrs.type ?? "bar").trim().toLowerCase();
    const chartType = ALLOWLIST_CHART_TYPES.has(rawType) ? rawType : "bar";
    return {
      type: "chart",
      chartType,
      title: clip(attrs.title ?? "", 140),
      unit: clip(attrs.unit ?? "", 16),
      tone: sanitizeTone(attrs.tone),
      data: parseChartData(attrs.data),
    };
  }
  return null;
}

function appendTextToFrame(frame, text, state, warnings, budget) {
  if (!text) return;
  if (frame.node.type === "table") {
    const rows = parseTableRowsFromText(text);
    for (const row of rows) {
      if (frame.node.rows.length < MAX_TABLE_ROWS) frame.node.rows.push(row);
    }
    return;
  }
  if (frame.node.type === "checklist") {
    // Allow convenient markdown-style "- [x] item" lines inside <ui-checklist>
    for (const rawLine of String(text).split("\n")) {
      const m = /^\s*[-*]\s*\[([ xX])\]\s*(.+)$/.exec(rawLine);
      if (!m) continue;
      if (frame.node.children.length >= MAX_CHECKS || !budget.take(warnings)) break;
      frame.node.children.push({
        type: "check",
        id: "",
        label: clip(m[2].trim(), 240),
        note: "",
        checked: m[1].toLowerCase() === "x",
        tone: "",
      });
    }
    return;
  }
  if (frame.node.type === "metrics" || frame.node.type === "tabs") {
    return;
  }
  const trimmed = text.replace(/^\n+|\n+$/g, "");
  if (!trimmed.trim()) return;
  if (!budget.take(warnings)) return;
  frame.node.children.push({ type: "text", text: clip(trimmed, 4000) });
}

function appendChildToFrame(frame, child) {
  if (frame.node.type === "table") {
    if (child.type === "row" && frame.node.rows.length < MAX_TABLE_ROWS) {
      frame.node.rows.push(child.cells);
    }
    return;
  }
  if (frame.node.type === "metrics") {
    if (child.type === "metric") frame.node.children.push(child);
    return;
  }
  if (frame.node.type === "tabs") {
    if (child.type === "tab" && frame.node.children.length < MAX_TABS) {
      frame.node.children.push(child);
    }
    return;
  }
  if (frame.node.type === "checklist") {
    if (child.type === "check" && frame.node.children.length < MAX_CHECKS) {
      frame.node.children.push(child);
    }
    return;
  }
  if (Array.isArray(frame.node.children)) {
    frame.node.children.push(child);
  }
}

// Parse a slice containing allowlisted <ui-*> tag markup into AST nodes.
export function compileUiBlock(raw, options = {}) {
  const text = String(raw ?? "");
  const streaming = Boolean(options.streaming);
  const warnings = [];
  const state = createStateMap();
  const budget = makeBudget(options.maxNodes);
  const root = { type: "root", children: [] };
  const stack = [{ tag: "root", node: root }];
  let pending = false;
  let pos = 0;

  while (pos < text.length) {
    const lt = text.indexOf("<", pos);
    if (lt === -1) {
      appendTextToFrame(stack[stack.length - 1], text.slice(pos), state, warnings, budget);
      break;
    }

    if (lt > pos) {
      appendTextToFrame(stack[stack.length - 1], text.slice(pos, lt), state, warnings, budget);
    }

    const closeMatch = text.slice(lt).match(/^<\/([a-zA-Z][a-zA-Z0-9-]*)\s*>/);
    if (closeMatch) {
      const closeTag = closeMatch[1].toLowerCase();
      if (ALLOWLIST_TAGS.has(closeTag)) {
        let foundIdx = -1;
        for (let i = stack.length - 1; i >= 1; i--) {
          if (stack[i].tag === closeTag) {
            foundIdx = i;
            break;
          }
        }
        if (foundIdx !== -1) {
          stack.length = foundIdx;
        }
        pos = lt + closeMatch[0].length;
        continue;
      }
      warnings.push(`已转义非白名单标签: </${closeTag}>`);
      if (budget.take(warnings)) {
        appendChildToFrame(stack[stack.length - 1], { type: "escaped", raw: closeMatch[0] });
      }
      pos = lt + closeMatch[0].length;
      continue;
    }

    const openMatch = text.slice(lt).match(/^<([a-zA-Z][a-zA-Z0-9-]*)(?=[\s/>]|$)/);
    if (!openMatch) {
      if (streaming && lt + 1 >= text.length) {
        pending = true;
        appendChildToFrame(stack[stack.length - 1], { type: "pending", kind: "tag", raw: text.slice(lt) });
        break;
      }
      appendTextToFrame(stack[stack.length - 1], "<", state, warnings, budget);
      pos = lt + 1;
      continue;
    }

    const tagName = openMatch[1].toLowerCase();
    const gt = findTagEnd(text, lt + openMatch[0].length);

    if (gt === -1) {
      if (streaming) {
        pending = true;
        appendChildToFrame(stack[stack.length - 1], {
          type: "pending",
          kind: "tag",
          tagName: ALLOWLIST_TAGS.has(tagName) ? tagName : "component",
          raw: clip(text.slice(lt), 240),
        });
        break;
      }
      warnings.push(`标签未闭合: <${tagName}>`);
      if (budget.take(warnings)) {
        appendChildToFrame(stack[stack.length - 1], { type: "escaped", raw: clip(text.slice(lt), 400) });
      }
      break;
    }

    const rawTag = text.slice(lt, gt + 1);
    const inner = text.slice(lt + openMatch[0].length, gt);
    const selfClosing = /\/\s*$/.test(inner);

    if (!ALLOWLIST_TAGS.has(tagName)) {
      warnings.push(`已拦截非白名单标签: <${tagName}>`);
      if (tagName === "script" || tagName === "style" || tagName === "iframe") {
        const endRe = new RegExp(`</${tagName}\\s*>`, "i");
        const rest = text.slice(gt + 1);
        const endMatch = endRe.exec(rest);
        if (endMatch) {
          const full = rawTag + rest.slice(0, endMatch.index + endMatch[0].length);
          if (budget.take(warnings)) {
            appendChildToFrame(stack[stack.length - 1], { type: "escaped", raw: clip(full, 400) });
          }
          pos = gt + 1 + endMatch.index + endMatch[0].length;
          continue;
        }
      }
      if (budget.take(warnings)) {
        appendChildToFrame(stack[stack.length - 1], { type: "escaped", raw: clip(rawTag, 300) });
      }
      pos = gt + 1;
      continue;
    }

    const attrs = parseAttributes(inner.replace(/\/\s*$/, ""), warnings);
    const node = buildElementNode(tagName, attrs, state, warnings);
    if (node && budget.take(warnings)) {
      appendChildToFrame(stack[stack.length - 1], node);
      if (ALLOWLIST_CONTAINER_TAGS.has(tagName) && !selfClosing) {
        stack.push({ tag: tagName, node });
      }
    }
    pos = gt + 1;
  }

  if (stack.length > 1) {
    pending = true;
    for (let i = stack.length - 1; i >= 1; i--) {
      stack[i].node.pending = true;
      if (!streaming) {
        warnings.push(`组件标签未闭合: <${stack[i].tag}>`);
      }
    }
  }

  return {
    nodes: root.children,
    initialState: state,
    pending,
    warnings,
  };
}

function compileJsonNode(raw, state, warnings, budget) {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const rawType = String(raw.type ?? "").trim().toLowerCase().replace(/^ui-/, "");
  if (!rawType) return null;

  if (!budget.take(warnings)) return null;

  if (rawType === "card") {
    const node = {
      type: "card",
      title: clip(raw.title ?? "", 160),
      subtitle: clip(raw.subtitle ?? "", 220),
      tone: sanitizeTone(raw.tone),
      children: [],
    };
    if (typeof raw.body === "string" && raw.body.trim()) {
      node.children.push({ type: "text", text: clip(raw.body, 4000) });
    }
    const rawChildren = Array.isArray(raw.children)
      ? raw.children
      : Array.isArray(raw.nodes)
        ? raw.nodes
        : Array.isArray(raw.components)
          ? raw.components
          : [];
    for (const child of rawChildren) {
      const compiled = compileJsonNode(child, state, warnings, budget);
      if (compiled) node.children.push(compiled);
    }
    return node;
  }

  if (rawType === "metrics") {
    const items = Array.isArray(raw.items)
      ? raw.items
      : Array.isArray(raw.children)
        ? raw.children
        : Array.isArray(raw.nodes)
          ? raw.nodes
          : [];
    const node = { type: "metrics", children: [] };
    for (const item of items) {
      const normalized = item && !item.type ? { ...item, type: "metric" } : item;
      const compiled = compileJsonNode(normalized, state, warnings, budget);
      if (compiled && compiled.type === "metric") node.children.push(compiled);
    }
    return node;
  }

  if (rawType === "metric") {
    const bind = isSafeStateKey(raw.bind) ? raw.bind : "";
    const value = clip(raw.value ?? "", 80);
    if (bind) setInitialState(state, bind, value);
    return {
      type: "metric",
      label: clip(raw.label ?? "指标", 80),
      value,
      delta: clip(raw.delta ?? "", 40),
      sub: clip(raw.sub ?? "", 120),
      tone: sanitizeTone(raw.tone),
      bind,
    };
  }

  if (rawType === "table") {
    const columns = parseList(raw.columns).slice(0, MAX_TABLE_COLS);
    const rows = Array.isArray(raw.rows)
      ? raw.rows.slice(0, MAX_TABLE_ROWS).map((r) => {
          if (Array.isArray(r)) return r.slice(0, MAX_TABLE_COLS).map((c) => clip(c, 240));
          if (typeof r === "string") return parseList(r).slice(0, MAX_TABLE_COLS);
          if (r && typeof r === "object") {
            const rowType = String(r.type ?? "").toLowerCase().replace(/^ui-/, "");
            if (rowType === "row" && (Array.isArray(r.cells) || typeof r.cells === "string")) {
              return (Array.isArray(r.cells) ? r.cells : parseList(r.cells))
                .slice(0, MAX_TABLE_COLS)
                .map((c) => clip(c, 240));
            }
            if (columns.length) {
              return columns.map((col) => clip(r[col] ?? "", 240));
            }
          }
          return [];
        })
      : [];
    return {
      type: "table",
      id: isSafeStateKey(raw.id) ? raw.id : "",
      title: clip(raw.title ?? "", 140),
      columns,
      sortable: toBool(raw.sortable, false),
      filterable: toBool(raw.filterable, false),
      rows,
    };
  }

  if (rawType === "tabs") {
    const list = Array.isArray(raw.tabs)
      ? raw.tabs
      : Array.isArray(raw.children)
        ? raw.children
        : [];
    const node = {
      type: "tabs",
      id: isSafeStateKey(raw.id) ? raw.id : "",
      title: clip(raw.title ?? "", 140),
      active: raw.active ? clip(raw.active, 64) : "",
      children: [],
    };
    for (const item of list.slice(0, MAX_TABS)) {
      const normalized = item && !item.type ? { ...item, type: "tab" } : item;
      const compiled = compileJsonNode(normalized, state, warnings, budget);
      if (compiled && compiled.type === "tab") node.children.push(compiled);
    }
    return node;
  }

  if (rawType === "tab") {
    const node = {
      type: "tab",
      id: isSafeStateKey(raw.id) ? raw.id : "",
      title: clip(raw.title ?? "标签页", 80),
      active: toBool(raw.active, false),
      children: [],
    };
    if (typeof raw.body === "string" && raw.body.trim()) {
      node.children.push({ type: "text", text: clip(raw.body, 4000) });
    }
    const rawChildren = Array.isArray(raw.children)
      ? raw.children
      : Array.isArray(raw.nodes)
        ? raw.nodes
        : [];
    for (const child of rawChildren) {
      const compiled = compileJsonNode(child, state, warnings, budget);
      if (compiled) node.children.push(compiled);
    }
    return node;
  }

  if (rawType === "checklist") {
    const list = Array.isArray(raw.items)
      ? raw.items
      : Array.isArray(raw.children)
        ? raw.children
        : [];
    const node = {
      type: "checklist",
      id: isSafeStateKey(raw.id) ? raw.id : "",
      title: clip(raw.title ?? "", 140),
      children: [],
    };
    for (const item of list.slice(0, MAX_CHECKS)) {
      if (typeof item === "string") {
        if (!budget.take(warnings)) break;
        node.children.push({ type: "check", id: "", label: clip(item, 240), note: "", checked: false, tone: "" });
        continue;
      }
      const normalized = item && !item.type ? { ...item, type: "check" } : item;
      const compiled = compileJsonNode(normalized, state, warnings, budget);
      if (compiled && compiled.type === "check") node.children.push(compiled);
    }
    return node;
  }

  if (rawType === "check") {
    return {
      type: "check",
      id: isSafeStateKey(raw.id) ? raw.id : "",
      label: clip(raw.label ?? raw.text ?? "检查项", 240),
      note: clip(raw.note ?? "", 240),
      checked: toBool(raw.checked, false),
      tone: sanitizeTone(raw.tone),
    };
  }

  if (rawType === "collapse") {
    const node = {
      type: "collapse",
      title: clip(raw.title ?? "展开详情", 160),
      open: toBool(raw.open, false),
      children: [],
    };
    if (typeof raw.body === "string" && raw.body.trim()) {
      node.children.push({ type: "text", text: clip(raw.body, 4000) });
    }
    const rawCollapseChildren = Array.isArray(raw.children)
      ? raw.children
      : Array.isArray(raw.nodes)
        ? raw.nodes
        : Array.isArray(raw.components)
          ? raw.components
          : [];
    for (const child of rawCollapseChildren) {
      const compiled = compileJsonNode(child, state, warnings, budget);
      if (compiled) node.children.push(compiled);
    }
    return node;
  }

  if (rawType === "form") {
    const id = isSafeStateKey(raw.id) ? raw.id : nextId("form");
    const node = {
      type: "form",
      id,
      title: clip(raw.title ?? "", 140),
      submitLabel: clip(raw.submitLabel ?? raw["submit-label"] ?? "提交", 60),
      children: [],
    };
    const kids = Array.isArray(raw.fields)
      ? raw.fields.map((f) => ({ type: "input", ...f }))
      : [];
    const extra = Array.isArray(raw.children) ? raw.children : [];
    const buttons = Array.isArray(raw.buttons)
      ? raw.buttons.map((b) => ({ type: "button", ...b }))
      : [];
    for (const child of [...kids, ...extra, ...buttons]) {
      const compiled = compileJsonNode(child, state, warnings, budget);
      if (compiled) node.children.push(compiled);
    }
    return node;
  }

  if (rawType === "input") {
    const rawInputType = String(raw.inputType ?? raw.fieldType ?? raw.kind ?? "text").toLowerCase();
    const inputType = ALLOWLIST_INPUT_TYPES.has(rawInputType) ? rawInputType : "text";
    const name = isSafeStateKey(raw.name) ? raw.name : "";
    const options = inputType === "select" ? parseList(raw.options).slice(0, 40) : [];
    const rawValue = raw.value ?? (inputType === "select" ? options[0] ?? "" : "");
    const value = inputType === "number" ? toFiniteNumber(rawValue, 0) : clip(rawValue, 300);
    if (name) setInitialState(state, name, value);
    return {
      type: "input",
      name,
      label: clip(raw.label ?? name ?? "输入", 100),
      inputType,
      options,
      value,
      placeholder: clip(raw.placeholder ?? "", 120),
      min: raw.min !== undefined ? toFiniteNumber(raw.min, undefined) : undefined,
      max: raw.max !== undefined ? toFiniteNumber(raw.max, undefined) : undefined,
      step: raw.step !== undefined ? toFiniteNumber(raw.step, undefined) : undefined,
    };
  }

  if (rawType === "button") {
    const rawAction = String(raw.action ?? "set").toLowerCase();
    const action = ALLOWLIST_ACTIONS.has(rawAction) ? rawAction : "set";
    if (!ALLOWLIST_ACTIONS.has(rawAction) && rawAction) {
      warnings.push(`不支持的按钮动作已降级为 set: ${rawAction}`);
    }
    return {
      type: "button",
      action,
      label: clip(raw.label ?? "执行", 80),
      tone: sanitizeTone(raw.tone),
      target: isSafeStateKey(raw.target) ? raw.target : "",
      value: raw.value !== undefined ? clip(raw.value, 300) : "",
      step: toFiniteNumber(raw.step ?? 1, 1),
      text: clip(raw.text ?? "", 2000),
    };
  }

  if (rawType === "progress") {
    const max = Math.max(0.0001, toFiniteNumber(raw.max ?? 100, 100));
    const value = Math.max(0, Math.min(max, toFiniteNumber(raw.value ?? 0, 0)));
    const bind = isSafeStateKey(raw.bind) ? raw.bind : "";
    if (bind) setInitialState(state, bind, value);
    return {
      type: "progress",
      label: clip(raw.label ?? "", 120),
      value,
      max,
      tone: sanitizeTone(raw.tone),
      bind,
    };
  }

  if (rawType === "chart") {
    const rawChartType = String(raw.chartType ?? raw.variant ?? raw.kind ?? "bar").toLowerCase();
    const chartType = ALLOWLIST_CHART_TYPES.has(rawChartType) ? rawChartType : "bar";
    return {
      type: "chart",
      chartType,
      title: clip(raw.title ?? "", 140),
      unit: clip(raw.unit ?? "", 16),
      tone: sanitizeTone(raw.tone),
      data: parseChartData(raw.data),
    };
  }

  if (rawType === "text") {
    return { type: "text", text: clip(raw.text ?? raw.content ?? "", 4000) };
  }

  warnings.push(`已拦截非白名单 JSON 组件类型: ${rawType}`);
  return { type: "escaped", raw: clip(JSON.stringify(raw), 320) };
}

export function compileJsonSpec(jsonText, options = {}) {
  const streaming = Boolean(options.streaming);
  const warnings = [];
  const state = createStateMap();
  const budget = makeBudget(options.maxNodes);
  const text = String(jsonText ?? "").trim();

  if (!text) {
    return {
      nodes: streaming ? [{ type: "pending", kind: "json", raw: "" }] : [],
      initialState: state,
      pending: streaming,
      warnings,
    };
  }

  let parsed;
  try {
    parsed = JSON.parse(text);
  } catch {
    if (streaming) {
      return {
        nodes: [{ type: "pending", kind: "json", raw: clip(text, 600) }],
        initialState: state,
        pending: true,
        warnings,
      };
    }
    warnings.push("ui-spec JSON 解析失败，已安全降级为纯文本");
    return {
      nodes: [{ type: "escaped", raw: clip(text, 1200) }],
      initialState: state,
      pending: false,
      warnings,
    };
  }

  if (parsed && typeof parsed === "object" && !Array.isArray(parsed) && parsed.state && typeof parsed.state === "object") {
    for (const [k, v] of Object.entries(parsed.state)) {
      if (!isSafeStateKey(k)) {
        warnings.push(`已忽略不安全状态键: ${k}`);
        continue;
      }
      if (["string", "number", "boolean"].includes(typeof v)) {
        state[k] = typeof v === "string" ? clip(v, 300) : v;
      }
    }
  }

  const list = Array.isArray(parsed)
    ? parsed
    : Array.isArray(parsed?.components)
      ? parsed.components
      : Array.isArray(parsed?.nodes)
        ? parsed.nodes
        : !parsed?.type && Array.isArray(parsed?.children)
          ? parsed.children
          : [parsed];

  const nodes = [];
  for (const item of list) {
    const compiled = compileJsonNode(item, state, warnings, budget);
    if (compiled) nodes.push(compiled);
  }

  return {
    nodes,
    initialState: state,
    pending: false,
    warnings,
  };
}

function parseBoostAttrs(attrString) {
  const warnings = [];
  const attrs = parseAttributes(attrString, warnings);
  return {
    title: clip(attrs.title ?? "", 160),
    widgetId: isSafeStateKey(attrs["widget-id"] ?? attrs.widgetid ?? attrs.id)
      ? attrs["widget-id"] ?? attrs.widgetid ?? attrs.id
      : "",
    height: attrs.height !== undefined ? toFiniteNumber(attrs.height, undefined) : undefined,
  };
}

// Split a full Markdown string into ordinary markdown segments, compiled UI segments, and Boost segments.
export function parseUiSegments(raw, options = {}) {
  const input = String(raw ?? "").replace(/\r\n/g, "\n");
  if (!input) return [];
  const allowJsonFence = options.allowJsonFence !== false;
  const streaming = Boolean(options.streaming);
  const maxNodes = options.maxNodes;

  const lines = input.split("\n");
  const segments = [];
  let mdBuffer = [];
  let uiBuffer = [];
  let jsonBuffer = [];
  let boostBuffer = [];
  let boostMeta = null;
  let mode = "md"; // "md" | "code" | "json" | "ui" | "boost-fence" | "boost-tag"
  let fenceLen = 0;
  let uiStack = [];

  const flushMd = () => {
    if (!mdBuffer.length) return;
    segments.push({ kind: "markdown", text: mdBuffer.join("\n") });
    mdBuffer = [];
  };

  const flushUi = (isPartial = false) => {
    if (!uiBuffer.length) return;
    const rawUi = uiBuffer.join("\n");
    const compiled = compileUiBlock(rawUi, { streaming: streaming || isPartial, maxNodes });
    segments.push({ kind: "ui", format: "markup", raw: rawUi, ...compiled });
    uiBuffer = [];
    uiStack = [];
  };

  const flushJson = (isPartial = false) => {
    const rawJson = jsonBuffer.join("\n");
    const compiled = compileJsonSpec(rawJson, { streaming: streaming || isPartial, maxNodes });
    segments.push({ kind: "ui", format: "json", raw: rawJson, ...compiled });
    jsonBuffer = [];
  };

  const flushBoost = (isPartial = false) => {
    const html = boostBuffer.join("\n");
    segments.push({
      kind: "boost",
      html,
      title: boostMeta?.title || "",
      widgetId: boostMeta?.widgetId || "",
      height: boostMeta?.height,
      pending: streaming || isPartial,
    });
    boostBuffer = [];
    boostMeta = null;
  };

  const updateUiStack = (line) => {
    const tagRe = /<\/?([a-zA-Z][a-zA-Z0-9-]*)(?=[\s/>]|$)/g;
    let match;
    while ((match = tagRe.exec(line)) !== null) {
      const fullStart = match.index;
      const isClose = line[fullStart + 1] === "/";
      const tag = match[1].toLowerCase();
      if (!ALLOWLIST_TAGS.has(tag)) continue;

      if (isClose) {
        const gt = line.indexOf(">", fullStart);
        if (gt !== -1) {
          for (let i = uiStack.length - 1; i >= 0; i--) {
            if (uiStack[i] === tag) {
              uiStack.length = i;
              break;
            }
          }
          tagRe.lastIndex = gt + 1;
        }
        continue;
      }

      const gt = findTagEnd(line, fullStart + match[0].length);
      if (gt === -1) {
        if (ALLOWLIST_CONTAINER_TAGS.has(tag)) uiStack.push(tag);
        break;
      }
      const selfClosing = /\/\s*>$/.test(line.slice(fullStart, gt + 1));
      if (ALLOWLIST_CONTAINER_TAGS.has(tag) && !selfClosing) {
        uiStack.push(tag);
      }
      tagRe.lastIndex = gt + 1;
    }
  };

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    const trimmed = line.trim();

    if (mode === "code") {
      mdBuffer.push(line);
      if (new RegExp(`^\`{${fenceLen},}\\s*$`).test(trimmed)) mode = "md";
      continue;
    }

    if (mode === "json") {
      if (new RegExp(`^\`{${fenceLen},}\\s*$`).test(trimmed)) {
        flushJson(false);
        mode = "md";
      } else {
        jsonBuffer.push(line);
      }
      continue;
    }

    if (mode === "boost-fence") {
      if (new RegExp(`^\`{${fenceLen},}\\s*$`).test(trimmed)) {
        flushBoost(false);
        mode = "md";
      } else {
        boostBuffer.push(line);
      }
      continue;
    }

    if (mode === "boost-tag") {
      const closeIdx = line.search(/<\/ui-boost\s*>/i);
      if (closeIdx >= 0) {
        const before = line.slice(0, closeIdx);
        if (before) boostBuffer.push(before);
        flushBoost(false);
        mode = "md";
      } else {
        boostBuffer.push(line);
      }
      continue;
    }

    if (mode === "ui") {
      uiBuffer.push(line);
      updateUiStack(line);
      if (uiStack.length === 0) {
        flushUi(false);
        mode = "md";
      }
      continue;
    }

    // mode === "md"
    const fenceOpen = trimmed.match(/^(`{3,})\s*([^\s`]*)(?:\s+(.*))?$/);
    if (fenceOpen) {
      const lang = fenceOpen[2].toLowerCase();
      fenceLen = fenceOpen[1].length;
      if ((lang === "ui-spec" || lang === "hub-ui") && allowJsonFence) {
        flushMd();
        mode = "json";
      } else if (lang === "iris-boost") {
        flushMd();
        boostMeta = parseBoostAttrs(fenceOpen[3] || "");
        mode = "boost-fence";
      } else {
        mdBuffer.push(line);
        mode = "code";
      }
      continue;
    }

    const boostOpen = trimmed.match(/^<ui-boost\b/i);
    if (boostOpen) {
      const gt = findTagEnd(line, line.search(/<ui-boost\b/i) + 9);
      if (gt === -1) {
        flushMd();
        boostMeta = { title: "", widgetId: "", height: undefined };
        mode = "boost-tag";
        continue;
      }
      const startIdx = line.search(/<ui-boost\b/i);
      const attrStr = line.slice(startIdx + 9, gt);
      boostMeta = parseBoostAttrs(attrStr);
      const rest = line.slice(gt + 1);
      const closeIdx = rest.search(/<\/ui-boost\s*>/i);
      flushMd();
      if (closeIdx >= 0) {
        boostBuffer.push(rest.slice(0, closeIdx));
        flushBoost(false);
      } else {
        if (rest) boostBuffer.push(rest);
        mode = "boost-tag";
      }
      continue;
    }

    const startsWithUiTag = new RegExp(`^<(?:${TAG_NAMES_PATTERN})(?=[\\s/>]|$)`, "i").test(trimmed);
    if (startsWithUiTag) {
      flushMd();
      uiBuffer.push(line);
      updateUiStack(line);
      if (uiStack.length === 0) {
        flushUi(false);
      } else {
        mode = "ui";
      }
      continue;
    }

    mdBuffer.push(line);
  }

  if (mode === "json") {
    flushJson(true);
  } else if (mode === "boost-fence" || mode === "boost-tag") {
    flushBoost(true);
  } else if (mode === "ui") {
    flushUi(true);
  } else {
    flushMd();
  }

  return segments;
}
