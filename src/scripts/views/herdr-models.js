import { agentDispatchKey } from "../../plugins/agents/shared.js";
import { getAgentCapabilities } from "../chat-display.js";
import { api } from "../api.js";
import { escapeHtml } from "../store.js";
import { messageIcon } from "./herdr-messages.js";
import { mountAureoleEffort } from "./aureole-effort.js";

export const AGENT_CATALOG_CACHE = new Map();
export const THINKING_LABELS = { none: "关闭", off: "无", minimal: "极简", low: "低", medium: "中", high: "高", xhigh: "极高", max: "Max", ultra: "Ultra", persistent: "持续" };
const PROBLEM_LABELS = {
  missing: "CLI 未安装",
  timeout: "读取超时",
  auth: "需要登录",
  failed: "读取失败",
  empty: "无可用模型",
};
const EMPTY_CATALOG_RETRY_MS = 30_000;

let codexFastState = { loaded: false, enabled: false, busy: false, pending: null };
const codexFastListeners = new Set();
function notifyCodexFast() {
  for (const fn of [...codexFastListeners]) fn();
}
async function ensureCodexFastMode() {
  if (codexFastState.loaded) return codexFastState.enabled;
  if (codexFastState.pending) return codexFastState.pending;
  codexFastState.pending = (async () => {
    try {
      const list = await api.pluginList();
      const codex = Array.isArray(list) ? list.find((p) => p?.id === "agent-codex") : null;
      codexFastState.enabled = Boolean(codex?.settings?.fast_mode);
      codexFastState.loaded = true;
    } catch {
      // Ignore transient load error; allow retry on next mount.
    } finally {
      codexFastState.pending = null;
      notifyCodexFast();
    }
    return codexFastState.enabled;
  })();
  return codexFastState.pending;
}
async function toggleCodexFastMode() {
  if (codexFastState.busy) return;
  const prev = codexFastState.enabled;
  const next = !prev;
  codexFastState.busy = true;
  codexFastState.enabled = next;
  codexFastState.loaded = true;
  notifyCodexFast();
  try {
    await api.pluginConfigure("agent-codex", { settings: { fast_mode: next } });
  } catch {
    codexFastState.enabled = prev;
  } finally {
    codexFastState.busy = false;
    notifyCodexFast();
  }
}

function catalogProblemMessage(cached) {
  if (!cached) return "";
  if (cached.warning) return cached.warning;
  if (cached.problem) return PROBLEM_LABELS[cached.problem] || `模型读取异常（${cached.problem}）`;
  if (cached.source === "error") return "读取模型失败，请刷新重试";
  return "";
}

export function shortModelName(id) {
  const s = String(id || "").trim();
  return s.split("/").filter(Boolean).pop() || s;
}

export function formatSessionStamp(ms) {
  const n = Number(ms);
  if (!n || !Number.isFinite(n)) return "";
  const d = new Date(n);
  const p = (x) => String(x).padStart(2, "0");
  return `${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}

export function catalogKey(agent) {
  return agentDispatchKey(agent);
}

export function catalogFor(agent) {
  return AGENT_CATALOG_CACHE.get(catalogKey(agent)) || null;
}

export function isAgentCatalogLoaded(agent) {
  const cached = catalogFor(agent);
  return Boolean(cached) && cached.source !== "pending";
}

export function catalogModelOptions(agent) {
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

export function agentDefaultModel(agent) {
  const cached = catalogFor(agent);
  if (!cached || cached.source === "pending") return { model: null, thinking: null };
  const configured = cached.configuredModel || null;
  if (!configured) return { model: null, thinking: null };
  return modelChoice(agent, configured, cached.configuredThinking);
}

export async function loadAgentCatalog(agent) {
  const key = catalogKey(agent);
  const cached = AGENT_CATALOG_CACHE.get(key);
  if (cached) {
    if (cached.source === "pending") return cached.request ?? cached;
    const hasModels = Array.isArray(cached.models) && cached.models.length > 0;
    const freshFailure = Date.now() - (cached.fetchedAt || 0) < EMPTY_CATALOG_RETRY_MS;
    if ((cached.source !== "error" && hasModels) || freshFailure) {
      return cached;
    }
  }
  // Both pickers must await the real request. Resolving a pending placeholder
  // immediately would keep remounting the picker and starve the IPC response.
  const pending = { models: [], thinkingEmbedded: false, source: "pending" };
  AGENT_CATALOG_CACHE.set(key, pending);
  pending.request = fetchAgentCatalog(key).then((catalog) => {
    if (AGENT_CATALOG_CACHE.get(key) === pending) {
      // Keep error/empty results cached so callers render problem/warning
      // instead of clearing the entry and re-fetching in a tight loop.
      AGENT_CATALOG_CACHE.set(key, catalog);
    }
    return catalog;
  });
  return pending.request;
}

async function fetchAgentCatalog(key) {
  let data = { models: [], thinkingEmbedded: false, source: "none" };
  try {
    data = (await api.herdrAgentCatalog(key)) || data;
  } catch (err) {
    const detail = String(err?.message || err || "").replace(/\s+/g, " ").trim().slice(0, 140);
    data = {
      models: [],
      source: "error",
      problem: "failed",
      warning: detail || "读取模型失败，请刷新重试",
    };
  }
  const problem = typeof data.problem === "string" && data.problem.trim() ? data.problem.trim() : null;
  const warning = typeof data.warning === "string" ? data.warning.trim() : "";
  return {
    models: Array.isArray(data.models) ? data.models.filter((m) => m?.id) : [],
    thinkingEmbedded: Boolean(data.thinking_embedded),
    configuredLabel: data.configured_label || "",
    problem,
    warning,
    configuredModel: data.configured_model || null,
    configuredThinking: data.configured_thinking || null,
    source: data.source === "pending" ? "none" : data.source || "none",
    fetchedAt: Date.now(),
  };
}

export function ensureAgentCatalog(agent) {
  return loadAgentCatalog(agent);
}

/// Thinking config for a model: embedded in the id (agy) → null levels;
/// Only advertise levels supported by the chosen model, falling back to the
/// agent plugin's declared levels when catalog metadata lacks per-model values.
export function catalogThinkingFor(agent, modelId) {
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
  // Aureole is routed via Magpie: static plugin presets do not prove that a provider/model accepts an effort.
  if (catalogKey(agent) === "native") return { embedded: false, levels: [] };
  if (Array.isArray(cap?.thinkingLevels) && cap.thinkingLevels.length) {
    return { embedded: false, levels: [...new Set(cap.thinkingLevels.filter(Boolean).map(String))] };
  }
  return { embedded: false, levels: [] };
}

export function modelChoice(agent, model, thinking) {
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
  // Aureole retains the exact stored/provider-specific value; opening a
  // conversation must not silently convert legacy/unknown strengths to an
  // unrelated level. The orbit explicitly marks undeclared levels.
  if (catalogKey(agent) === "native") return { model, thinking: thinking || null };
  if (!entry) return { model, thinking: thinking || null };
  const levels = Array.isArray(entry.thinking) ? entry.thinking : (catalogKey(agent) === "native" ? [] : cap?.thinkingLevels || []);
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

export function mountModelThinkingPopover(hostEl, { agent = "", options = [], currentModel, currentThinking, onChange, hypernova, thinkingForModel = null, emptyLabel: customEmptyLabel = "" }) {
  if (!hostEl) return;
  const customMode = typeof thinkingForModel === "function";
  const cached = customMode ? null : catalogFor(agent);
  const cap = customMode ? null : getAgentCapabilities(agent);
  const isEmbedded = !customMode && Boolean(cached?.thinkingEmbedded || cap?.thinkingEmbedded);
  const isAureole = !customMode && catalogKey(agent) === "native";
  const isCodex = !customMode && catalogKey(agent) === "codex";
  hostEl.innerHTML = `
    <button type="button" class="model-picker-trigger popover-select-trigger is-compact" data-mtp-trigger aria-expanded="false">
      <span class="model-picker-label"></span><span class="mtp-level"></span><span class="mtp-fast-badge" data-mtp-fast-badge hidden title="Codex 快速模式已开启">⚡</span>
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
      ${isCodex ? `<div class="codex-fast-row" data-codex-fast-row>
        <div class="codex-fast-copy">
          <span class="codex-fast-title"><svg viewBox="0 0 24 24" aria-hidden="true" fill="currentColor"><path d="M13 2 4.5 13.2h6.2L9.8 22l9.7-11.8h-6.3L13 2Z"/></svg>快速模式</span>
          <span class="codex-fast-sub">service_tier=fast · 更快响应</span>
        </div>
        <button type="button" role="switch" aria-checked="false" class="codex-fast-switch" data-codex-fast-toggle aria-label="开启 Codex 快速模式"><i></i></button>
      </div>` : ""}
      <div class="mtp-flyout is-hidden" data-mtp-flyout role="menu" aria-label="Thinking effort"></div>
    </div>`;
  const trigger = hostEl.querySelector("[data-mtp-trigger]");
  trigger.disabled = !customMode && (!cached || cached.source === "pending");
  const menu = hostEl.querySelector("[data-mtp-menu]");
  const search = menu.querySelector("input");
  const list = menu.querySelector("[data-mtp-models]");
  const levelsHost = menu.querySelector("[data-mtp-think-section]");
  const flyout = menu.querySelector("[data-mtp-flyout]");
  const fastBadge = trigger.querySelector("[data-mtp-fast-badge]");
  const fastToggle = menu.querySelector("[data-codex-fast-toggle]");
  const fastRow = menu.querySelector("[data-codex-fast-row]");
  let aureoleOrbit = null;
  let ordinaryOrbit = null;
  let groupedEntries = [];
  let flyoutCloseTimer = null;
  const paintFastMode = () => {
    if (!isCodex) return;
    const on = Boolean(codexFastState.enabled);
    if (fastBadge) fastBadge.hidden = !on;
    trigger.classList.toggle("is-fast-mode", on);
    if (fastRow) fastRow.classList.toggle("is-on", on);
    if (fastToggle) {
      fastToggle.setAttribute("aria-checked", String(on));
      fastToggle.disabled = codexFastState.busy;
    }
  };
  if (isCodex) {
    const onFastSync = () => {
      if (!hostEl.isConnected) { codexFastListeners.delete(onFastSync); return; }
      paintFastMode();
    };
    codexFastListeners.add(onFastSync);
    fastToggle?.addEventListener("click", (e) => { e.stopPropagation(); toggleCodexFastMode(); });
    paintFastMode();
    ensureCodexFastMode();
  }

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
    const hn = isAureole ? hypernova?.snapshot() : null;
    trigger.classList.toggle("is-hypernova-mode", Boolean(hn?.enabled));
    trigger.classList.toggle("is-persistent-mode", !hn?.enabled && currentThinking === "persistent");
    trigger.classList.toggle("is-ultra-mode", !hn?.enabled && currentThinking === "ultra");
    paintFastMode();
    const parsedSelected = isEmbedded && selected ? parseEmbeddedEffortOption(selected) : null;
    const levels = customMode ? (thinkingForModel(currentModel) || []) : catalogThinkingFor(agent, currentModel).levels;
    const nativeDefault = cached?.models.find((m) => m.id === currentModel)?.default_thinking;
    const problemMsg = customMode ? "" : catalogProblemMessage(cached);
    const baseTitle = currentModel || customEmptyLabel || "使用 Agent 默认模型";
    trigger.title = problemMsg ? `${baseTitle} — ${problemMsg}` : baseTitle;
    if (parsedSelected) {
      trigger.querySelector(".model-picker-label").textContent = parsedSelected.baseLabel;
      trigger.querySelector(".mtp-level").textContent = parsedSelected.effortLabel;
    } else {
      const emptyLabel = trigger.disabled
        ? "读取模型中…"
        : !options.length && (cached?.problem || cached?.source === "error")
          ? (PROBLEM_LABELS[cached?.problem] || "模型读取失败")
          : (customEmptyLabel || "默认模型");
      trigger.querySelector(".model-picker-label").textContent = selected?.label || currentModel || cached?.configuredLabel || emptyLabel;
      trigger.querySelector(".mtp-level").textContent = isAureole && hn?.enabled ? "Hypernova" : (isAureole && currentThinking) || levels.length ? THINKING_LABELS[currentThinking] || currentThinking || "默认" : "";
    }
    if (isAureole) {
      levelsHost.hidden = false;
      if (!aureoleOrbit) aureoleOrbit = mountAureoleEffort(levelsHost, {
        onEffort: effort => {
          currentThinking = effort;
          paintSelection();
          onChange(currentModel, currentThinking, { preservePicker:true });
        },
        onHypernova: async enabled => {
          await hypernova?.toggle(enabled);
          if (hostEl.isConnected) paintSelection();
        },
        onSettings: () => hypernova?.settings(currentModel),
      });
      aureoleOrbit.paint({ levels, effort: currentThinking, hypernova:Boolean(hn?.enabled),
        toggleDisabled: !hn || Boolean(hn.busy) || hn.disabled === true,
        disabledReason: hn?.disabledReason || (!hn ? "该会话暂不支持 Hypernova" : "") });
      return;
    }
    // Embedded-effort catalogs already encode the effort in the model ID.
    // Reuse those exact variant IDs, never manufacture a new one.
    const embeddedGroup = isEmbedded && groupEmbeddedModelOptions(options).find(
      g => g.grouped && g.isEffort && g.variants.some(v => v.value === currentModel)
    );
    const ordinaryLevels = embeddedGroup ? embeddedGroup.variants.map(v => v.effortKey) : levels;
    levelsHost.hidden = !ordinaryLevels.length;
    if (!ordinaryLevels.length) return;
    if (!ordinaryOrbit) ordinaryOrbit = mountAureoleEffort(levelsHost, {
      ordinary: true,
      codex: isCodex,
      onEffort: effort => {
        if (isEmbedded) {
          const group = groupEmbeddedModelOptions(options).find(
            g => g.grouped && g.isEffort && g.variants.some(v => v.value === currentModel)
          );
          const variant = group?.variants.find(v => v.effortKey === effort);
          if (!variant) return;
          currentModel = variant.value;
          currentThinking = null;
        } else {
          currentThinking = effort;
        }
        paintSelection();
        if (isEmbedded) paintModels();
        onChange(currentModel, currentThinking, { preservePicker:true });
      },
    });
    ordinaryOrbit.paint({
      levels: ordinaryLevels,
      effort: embeddedGroup ? parsedSelected?.effortKey : currentThinking,
      showDefault: !isEmbedded && !levels.includes(nativeDefault),
    });
  };
  const paintModels = () => {
    hideFlyout();
    const query = search.value.trim().toLowerCase().split(/\s+/).filter(Boolean);
    const matches = options.filter((o) => {
      const haystack = `${o.label} ${o.value} ${o.sub}`.toLowerCase();
      return query.every((token) => haystack.includes(token));
    });
    const problemMsg = catalogProblemMessage(cached);
    const message = !options.length && problemMsg
      ? problemMsg
      : !options.length
        ? "使用 Agent 默认模型"
        : "没有找到匹配的模型";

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
    if (options.length && problemMsg) list.insertAdjacentHTML("afterbegin", `<div class="account-note">${escapeHtml(problemMsg)}</div>`);
    list.scrollTop = 0;
  };
  const fitMenuHeight = () => {
    const tr = trigger.getBoundingClientRect();
    const clip = trigger.closest(".new-chat-stage, .chat-stage, main");
    const topEdge = Math.max(12, clip ? clip.getBoundingClientRect().top + 10 : 12);
    const avail = Math.floor(tr.top - topEdge - 10);
    menu.style.maxHeight = `${Math.max(210, Math.min(460, avail))}px`;
  };
  const close = () => {
    hideFlyout();
    menu.classList.add("is-hidden");
    menu.style.removeProperty("max-height");
    trigger.setAttribute("aria-expanded", "false");
  };
  paintSelection();
  trigger.addEventListener("click", (event) => {
    event.stopPropagation();
    if (!menu.classList.contains("is-hidden")) return close();
    for (const p of document.querySelectorAll(".model-popover, .telemetry-popover")) p.classList.add("is-hidden");
    fitMenuHeight();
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
    } else if (["ArrowUp", "ArrowDown"].includes(e.key) && !e.target.closest?.(".aureole-effort")) {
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
      if (customMode) {
        const nextLevels = thinkingForModel(currentModel) || [];
        if (currentThinking && !nextLevels.includes(currentThinking)) currentThinking = null;
      } else {
        const defaults = agentDefaultModel(agent);
        currentThinking = currentModel === defaults.model ? defaults.thinking : modelChoice(agent, currentModel, null).thinking;
      }
    }
    if (thinkBtn) currentThinking = thinkBtn.dataset.mtpThinkVal || null;
    paintSelection();
    close();
    trigger.focus({ preventScroll: true });
    onChange(currentModel, currentThinking);
  });
  return { refresh:paintSelection };
}
