import { agentAvatarUrl, agentDefinitions, agentDispatchKey, resolveAgentDef } from "../../plugins/agents/shared.js";
import { getAgentCapabilities } from "../chat-display.js";
import { api } from "../api.js";
import { escapeHtml, notifyStore, subscribeStore } from "../store.js";
import { getService } from "../plugins/services.js";
import { messageIcon } from "./herdr-messages.js";
import { mountAureoleEffort } from "./aureole-effort.js";
import { modelLogoHtml } from "../model-logos.js";

export const AGENT_CATALOG_CACHE = new Map();
let lastGatewayCatalog, lastGatewayThinking;
subscribeStore(topic => {
  if (topic !== "plugin:modelGateway") return;
  const gateway = getService("modelGateway");
  if (!gateway || (gateway.models === lastGatewayCatalog && gateway.settings.nativeDefaultThinking === lastGatewayThinking)) return;
  lastGatewayCatalog = gateway.models;
  lastGatewayThinking = gateway.settings.nativeDefaultThinking;
  // Shared model catalog already contains provider-qualified model IDs and reasoning info.
  // Preserve the existing native picker defaults, not another network request.
  const old = AGENT_CATALOG_CACHE.get("native");
  AGENT_CATALOG_CACHE.set("native", {
    ...old, source: "Astrism · Aureole", fetchedAt: Date.now(), thinkingEmbedded: false,
    models: gateway.models.map(m => ({ id: m.id, label: m.display_name, sub: m.owned_by,
      context_length: m.context_length, thinking: m.reasoning_levels })),
    configuredModel: null, configuredThinking: lastGatewayThinking || null,
    problem: gateway.error && !gateway.models.length ? "failed" : null, warning: gateway.error || "",
  });
  notifyStore("native-models");
});
export const THINKING_LABELS = { none: "关闭", off: "无", on: "开启", minimal: "极简", low: "低", medium: "中", high: "高", xhigh: "极高", max: "Max", ultra: "Ultra", persistent: "持续" };
const PROBLEM_LABELS = {
  missing: "CLI 未安装",
  timeout: "读取超时",
  auth: "需要登录",
  failed: "读取失败",
  empty: "无可用模型",
};
const EMPTY_CATALOG_RETRY_MS = 30_000;

function resolvePicker(agent, options = []) {
  const own = getAgentCapabilities(agent)?.picker || resolveAgentDef(agent, { fuzzy: true })?.picker;
  if (own) return own;
  // Cross-provider options may use an active plugin's custom picker. An
  // uninstalled or disabled plugin publishes no picker and cannot take over.
  for (const def of agentDefinitions()) {
    const picker = resolveAgentDef(def.key)?.picker;
    if (picker?.matchesOptions?.(options)) return picker;
  }
  return null;
}

const MODEL_NOISE_TAG_RE = /^(reasoning|vision|new|free|beta|fast|preview|thinking|tools|audio|image|video|default|默认|\d+(?:\.\d+)?[km]|[\d.]+\s*档.*|(?:x\d+(?:\.\d+)?|\d+(?:\.\d+)?x)(?:\s*credits?)?)$/i;

function unwrapJsonModelTuple(raw) {
  const s = String(raw || "").trim();
  if (!s.startsWith("[") || !s.endsWith("]")) return null;
  try {
    const arr = JSON.parse(s);
    if (Array.isArray(arr) && arr.length >= 2 && typeof arr[0] === "string" && typeof arr[1] === "string") {
      return { route: arr[0].trim(), modelId: arr[1].trim() };
    }
  } catch {}
  return null;
}

function parseModelRowMeta(o, label) {
  const subRaw = String(o?.sub || "");
  const rateMatch = subRaw.match(/\b(?:x(\d+(?:\.\d+)?)|(\d+(?:\.\d+)?)x)(?:\s*credits?)?\b/i);
  const rate = rateMatch ? `${rateMatch[1] || rateMatch[2]}x` : "";

  const val = String(o?.value || "").trim();
  let provider = "";
  const tuple = unwrapJsonModelTuple(val);
  if (tuple) {
    provider = tuple.route;
  } else if (val.includes("/")) {
    const prefix = val.endsWith("/" + label)
      ? val.slice(0, -label.length - 1)
      : val.slice(0, val.lastIndexOf("/"));
    const trimmed = prefix.trim();
    if (trimmed && !/[[\]"{}]/.test(trimmed)) provider = trimmed;
  }
  if (!provider && subRaw) {
    const parts = subRaw.split(/\s*·\s*/).map((s) => s.trim()).filter(Boolean);
    provider = parts.find((p) => !MODEL_NOISE_TAG_RE.test(p)) || "";
  }
  return { provider, rate };
}

function renderModelOptionRow(o, { active, label, fallbackLogo }) {
  const { provider, rate } = parseModelRowMeta(o, label);
  return `<button type="button" class="model-option-btn ${active ? "is-active" : ""}" aria-pressed="${active}"
    title="${escapeHtml(o.value)}" data-mtp-model-val="${escapeHtml(o.value)}">
    ${modelLogoHtml(label, o.value, fallbackLogo)}
    <span class="mtp-name-line">
      <span class="mtp-title">${escapeHtml(label)}</span>
      ${provider ? `<span class="mtp-provider">${escapeHtml(provider)}</span>` : ""}
    </span>
    ${rate ? `<span class="mtp-rate">${escapeHtml(rate)}</span>` : ""}
  </button>`;
}

function catalogProblemMessage(cached) {
  if (!cached) return "";
  if (cached.warning) return cached.warning;
  if (cached.problem) return PROBLEM_LABELS[cached.problem] || `模型读取异常（${cached.problem}）`;
  if (cached.source === "error") return "读取模型失败，请刷新重试";
  return "";
}

export function shortModelName(id) {
  const tuple = unwrapJsonModelTuple(id);
  const s = tuple ? tuple.modelId : String(id || "").trim();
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
    contextWindows: Array.isArray(m.context_windows) ? m.context_windows : [],
    defaultContextWindow: m.default_context_window ? String(m.default_context_window) : null,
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
    onDemandModelOptions: Boolean(data.on_demand_model_options),
    configuredLabel: data.configured_label || "",
    problem,
    warning,
    configuredModel: data.configured_model || null,
    configuredThinking: data.configured_thinking || null,
    source: data.source === "pending" ? "none" : data.source || "none",
    fetchedAt: Date.now(),
  };
}

const modelOptionRequests = new Map();
async function ensureModelOptions(agent, modelId) {
  const cached = catalogFor(agent);
  const model = cached?.models?.find(m => m.id === modelId);
  if (!cached?.onDemandModelOptions || !model || Array.isArray(model.thinking)) return;
  const key = JSON.stringify([catalogKey(agent), modelId]);
  if (modelOptionRequests.has(key)) return modelOptionRequests.get(key);
  const request = api.herdrAgentCatalog(catalogKey(agent), modelId).then(data => {
    if (catalogFor(agent) !== cached) return;
    if (data?.option_problem) throw Error(data.option_problem);
    const selected = data?.models?.find(m => m.id === modelId);
    if (selected && Array.isArray(selected.thinking)) Object.assign(model, selected);
  }).finally(() => modelOptionRequests.delete(key));
  modelOptionRequests.set(key, request);
  return request;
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
  // Aureole uses the model gateway: static plugin presets do not prove that a provider/model accepts an effort.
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
  const picker = resolvePicker(agent, models);
  let entry = models.find((m) => m.id === model);
  if (!entry && picker?.matchModel) {
    entry = picker.matchModel(models, model);
    if (entry) model = entry.id;
  }
  if (!entry && ["pi", "omp"].includes(catalogKey(agent))) {
    const matches = models.filter((m) => m.id.endsWith("/" + model));
    if (matches.length === 1) {
      entry = matches[0];
      model = entry.id;
    }
  }
  if (picker?.normalizeChoice) {
    const opts = models.map((m) => ({ value: m.id, label: m.label || m.id, sub: m.sub || "", thinking: m.thinking }));
    return picker.normalizeChoice(model, thinking, opts);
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

export function mountModelThinkingPopover(hostEl, { agent = "", options = [], currentModel, currentThinking, currentContextWindow = null, onChange, hypernova, thinkingForModel = null, emptyLabel: customEmptyLabel = "" }) {
  if (!hostEl) return;
  const customMode = typeof thinkingForModel === "function";
  const cached = customMode ? null : catalogFor(agent);
  const cap = customMode ? null : getAgentCapabilities(agent);
  const picker = customMode ? null : resolvePicker(agent, options);
  const isEmbedded = !customMode && Boolean(cached?.thinkingEmbedded || cap?.thinkingEmbedded);
  const isAureole = !customMode && catalogKey(agent) === "native";
  hostEl.innerHTML = `
    <button type="button" class="model-picker-trigger popover-select-trigger is-compact" data-mtp-trigger aria-expanded="false">
      <span class="mtp-trigger-logo" data-mtp-logo hidden></span><span class="model-picker-label"></span><span class="mtp-level"></span>
      <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polyline points="6 9 12 15 18 9"/></svg>
    </button>
    <div class="model-popover mtp-menu is-hidden" data-mtp-menu>
      <div class="mtp-search">
        <svg width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" viewBox="0 0 24 24"><circle cx="10" cy="10" r="7"/><path d="m15 15 6 6"/></svg>
        <input type="search" placeholder="搜索模型或服务商" aria-label="搜索模型或服务商" autocomplete="off">
        <span data-mtp-count></span>
      </div>
      <div class="model-popover-list" data-mtp-models></div>
      <div class="mtp-context-section" data-mtp-context-section hidden></div>
      <div data-mtp-think-section></div>
      <div data-mtp-plugin-footer></div>
    </div>`;
  const trigger = hostEl.querySelector("[data-mtp-trigger]");
  trigger.disabled = !customMode && (!cached || cached.source === "pending");
  const menu = hostEl.querySelector("[data-mtp-menu]");
  const search = menu.querySelector("input");
  const list = menu.querySelector("[data-mtp-models]");
  const contextHost = menu.querySelector("[data-mtp-context-section]");
  const levelsHost = menu.querySelector("[data-mtp-think-section]");
  const footerHost = menu.querySelector("[data-mtp-plugin-footer]");
  let aureoleOrbit = null;
  let ordinaryOrbit = null;
  let groupedEntries = [];
  const pluginAddon = picker?.mount ? picker.mount({ hostEl, trigger, menu, list, search, levelsHost, footerHost, api }) : null;

  const paintSelection = () => {
    const selected = options.find((o) => o.value === currentModel);
    const hn = isAureole ? hypernova?.snapshot() : null;
    trigger.classList.toggle("is-hypernova-mode", Boolean(hn?.enabled));
    trigger.classList.toggle("is-persistent-mode", !hn?.enabled && currentThinking === "persistent");
    trigger.classList.toggle("is-ultra-mode", !hn?.enabled && currentThinking === "ultra");
    const levels = customMode ? (thinkingForModel(currentModel) || []) : catalogThinkingFor(agent, currentModel).levels;
    const nativeDefault = cached?.models.find((m) => m.id === currentModel)?.default_thinking;
    const problemMsg = customMode ? "" : catalogProblemMessage(cached);
    const baseTitle = currentModel || customEmptyLabel || "使用 Agent 默认模型";
    trigger.title = problemMsg ? `${baseTitle} — ${problemMsg}` : baseTitle;
    const formatted = picker?.formatTrigger ? picker.formatTrigger(selected, currentModel, currentThinking, options) : null;
    let displayLabel = "";
    if (formatted) {
      displayLabel = formatted.label;
      trigger.querySelector(".model-picker-label").textContent = displayLabel;
      trigger.querySelector(".mtp-level").textContent = formatted.level || "";
    } else {
      const emptyLabel = trigger.disabled
        ? "读取模型中…"
        : !options.length && (cached?.problem || cached?.source === "error")
          ? (PROBLEM_LABELS[cached?.problem] || "模型读取失败")
          : (customEmptyLabel || "默认模型");
      displayLabel = selected?.label || currentModel || cached?.configuredLabel || emptyLabel;
      trigger.querySelector(".model-picker-label").textContent = displayLabel;
      trigger.querySelector(".mtp-level").textContent = isAureole && hn?.enabled ? "Hypernova" : (isAureole && currentThinking) || levels.length ? THINKING_LABELS[currentThinking] || currentThinking || "默认" : "";
    }
    const logoEl = trigger.querySelector("[data-mtp-logo]");
    if (logoEl) {
      const triggerLogo = modelLogoHtml(displayLabel, currentModel || selected?.value || "", agentAvatarUrl(agent) || "");
      logoEl.innerHTML = triggerLogo;
      logoEl.hidden = !triggerLogo;
    }
    const cwOptions = Array.isArray(selected?.contextWindows) ? selected.contextWindows : [];
    if (contextHost) {
      if (cwOptions.length) {
        const activeCw = cwOptions.some((o) => o.value === currentContextWindow)
          ? currentContextWindow
          : (selected?.defaultContextWindow && cwOptions.some((o) => o.value === selected.defaultContextWindow)
              ? selected.defaultContextWindow
              : cwOptions[0].value);
        currentContextWindow = activeCw;
        contextHost.hidden = false;
        contextHost.innerHTML = `<span class="mtp-context-label">上下文窗口</span><div class="mtp-context-pills">${cwOptions
          .map((o) => `<button type="button" class="mtp-context-pill${o.value === activeCw ? " is-active" : ""}" data-mtp-context-val="${escapeHtml(o.value)}" aria-pressed="${o.value === activeCw}">${escapeHtml(o.label || o.value)}</button>`)
          .join("")}</div>`;
      } else {
        contextHost.hidden = true;
        contextHost.innerHTML = "";
      }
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
      pluginAddon?.paint?.();
      return;
    }
    if (picker?.paintEffort) {
      const handled = picker.paintEffort({
        levelsHost,
        currentModel,
        currentThinking,
        options,
        mountOrbit: mountAureoleEffort,
        onUpdate: (nextModel, nextThinking, meta) => {
          currentModel = nextModel;
          currentThinking = nextThinking;
          paintSelection();
          onChange(currentModel, currentThinking, meta);
        },
      });
      if (handled) {
        ordinaryOrbit = null;
        pluginAddon?.paint?.();
        return;
      }
    }
    // Embedded-effort catalogs encode effort in the model ID; reuse exact variant IDs.
    const groups = picker?.groupOptions ? picker.groupOptions(options) : [];
    const embeddedGroup = isEmbedded && groups.find(
      (g) => g.grouped && g.isEffort && g.variants.some((v) => v.value === currentModel)
    );
    const parsedSelected = isEmbedded && selected ? picker?.parseEmbeddedEffort?.(selected) : null;
    const ordinaryLevels = embeddedGroup ? embeddedGroup.variants.map((v) => v.effortKey) : levels;
    levelsHost.hidden = !ordinaryLevels.length;
    if (!ordinaryLevels.length) {
      pluginAddon?.paint?.();
      return;
    }
    if (!ordinaryOrbit || !levelsHost.firstElementChild) {
      levelsHost.innerHTML = "";
      ordinaryOrbit = (picker?.mountEffort || mountAureoleEffort)(levelsHost, {
        ordinary: true,
        mountOrbit: mountAureoleEffort,
        ...(picker?.orbitOptions || {}),
        onEffort: (effort) => {
          if (isEmbedded && picker?.groupOptions) {
            const group = picker.groupOptions(options).find(
              (g) => g.grouped && g.isEffort && g.variants.some((v) => v.value === currentModel)
            );
            const variant = group?.variants.find((v) => v.effortKey === effort);
            if (!variant) return;
            currentModel = variant.value;
            currentThinking = null;
          } else {
            currentThinking = effort;
          }
          paintSelection();
          if (isEmbedded) paintModels();
          onChange(currentModel, currentThinking, { preservePicker: true, contextWindow: currentContextWindow });
        },
      });
    }
    ordinaryOrbit.paint({
      levels: ordinaryLevels,
      effort: embeddedGroup ? parsedSelected?.effortKey : currentThinking,
      model: currentModel,
      modelLabel: selected?.label || "",
    });
    pluginAddon?.paint?.();
  };
  const paintModels = ({ resetScroll = false } = {}) => {
    const prevScroll = list.scrollTop;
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

    if (picker?.paintModels) {
      groupedEntries = isEmbedded && picker?.groupOptions && matches.length ? picker.groupOptions(matches) : [];
      const handled = picker.paintModels({
        menu,
        list,
        search,
        query,
        options,
        matches,
        groupedEntries,
        currentModel,
        configuredModel: cached?.configuredModel || null,
        problemMsg,
        message,
        countEl: menu.querySelector("[data-mtp-count]"),
      });
      if (handled) {
        if (options.length && problemMsg) list.insertAdjacentHTML("afterbegin", `<div class="account-note">${escapeHtml(problemMsg)}</div>`);
        list.scrollTop = resetScroll ? 0 : prevScroll;
        return;
      }
    }

    const fallbackLogo = agentAvatarUrl(agent) || "";
    if (isEmbedded && picker?.groupOptions && matches.length) {
      groupedEntries = picker.groupOptions(matches);
      menu.querySelector("[data-mtp-count]").textContent = String(groupedEntries.length);
      list.innerHTML = groupedEntries
        .map((entry, idx) => {
          if (!entry.grouped) {
            const o = entry.option;
            const active = o.value === currentModel || (picker?.matchesGroup?.(entry, currentModel));
            const label = shortModelName(o.label);
            return renderModelOptionRow(o, { active, label, fallbackLogo });
          }
          const activeVariant = entry.variants.find((v) => v.value === currentModel);
          const defaultVariant =
            activeVariant ||
            entry.variants.find((v) => v.value === cached?.configuredModel) ||
            entry.variants.find((v) => v.effortKey === "medium") ||
            entry.variants[0];
          const active = Boolean(activeVariant);
          return `<button type="button" class="model-option-btn is-group ${active ? "is-active" : ""}" aria-pressed="${active}"
            title="${escapeHtml(defaultVariant.value)}" data-mtp-group-idx="${idx}" data-mtp-model-val="${escapeHtml(defaultVariant.value)}">
            ${modelLogoHtml(entry.baseLabel, defaultVariant.value, fallbackLogo)}
            <span class="mtp-group-main">
              <span class="mtp-group-title">${escapeHtml(entry.baseLabel)}</span>
              <span class="mtp-group-effort">${escapeHtml(defaultVariant.effortLabel)}</span>
            </span>
          </button>`;
        })
        .join("");
    } else {
      groupedEntries = [];
      menu.querySelector("[data-mtp-count]").textContent = String(matches.length);
      list.innerHTML = matches.map((o) => {
        const active = o.value === currentModel;
        const label = shortModelName(o.label);
        return renderModelOptionRow(o, { active, label, fallbackLogo });
      }).join("") || `<div class="account-note">${escapeHtml(message)}</div>`;
    }
    if (options.length && problemMsg) list.insertAdjacentHTML("afterbegin", `<div class="account-note">${escapeHtml(problemMsg)}</div>`);
    list.scrollTop = resetScroll ? 0 : prevScroll;
  };
  const fitMenuHeight = () => {
    const tr = trigger.getBoundingClientRect();
    const clip = trigger.closest(".new-chat-stage, .chat-stage, main");
    const topEdge = Math.max(12, clip ? clip.getBoundingClientRect().top + 10 : 12);
    const avail = Math.floor(tr.top - topEdge - 10);
    menu.style.maxHeight = `${Math.max(240, Math.min(520, avail))}px`;
  };
  const close = () => {
    menu.classList.add("is-hidden");
    menu.style.removeProperty("max-height");
    trigger.setAttribute("aria-expanded", "false");
  };
  paintSelection();
  trigger.addEventListener("click", (event) => {
    event.stopPropagation();
    if (!menu.classList.contains("is-hidden")) return close();
    for (const p of document.querySelectorAll(".model-popover, .telemetry-popover, .context-popover")) p.classList.add("is-hidden");
    fitMenuHeight();
    menu.classList.remove("is-hidden");
    trigger.setAttribute("aria-expanded", "true");
    search.value = "";
    paintModels({ resetScroll: true });
    const selectedModel = currentModel;
    if (cached?.onDemandModelOptions) void ensureModelOptions(agent, selectedModel).then(() => {
      if (hostEl.isConnected && currentModel === selectedModel) paintSelection();
    }).catch(e => { if (currentModel === selectedModel) trigger.title = String(e.message || e); });
    search.focus({ preventScroll: true });
    const active = list.querySelector(".is-active");
    if (active) list.scrollTop = active.offsetTop - (list.clientHeight - active.offsetHeight) / 2;
  });
  search.addEventListener("input", () => paintModels({ resetScroll: true }));
  menu.addEventListener("keydown", (e) => {
    if (e.isComposing) return;
    if (e.key === "Escape") {
      e.preventDefault();
      close();
      trigger.focus();
    } else if (e.key === "Enter" && e.target === search) {
      e.preventDefault();
      (search.value.trim() ? list.querySelector("button:not(:disabled)") : list.querySelector(".is-active"))?.click();
    } else if (["ArrowUp", "ArrowDown"].includes(e.key) && !e.target.closest?.(".aureole-effort, [data-picker-control]")) {
      e.preventDefault();
      const next = e.key === "ArrowDown";
      if (e.target === search) (next ? list.firstElementChild : list.lastElementChild)?.focus();
      else (next ? e.target.nextElementSibling : e.target.previousElementSibling)?.focus();
    }
  });
  menu.addEventListener("click", (e) => {
    e.stopPropagation();
    if (e.target.closest?.("[data-picker-control]")) return;
    const groupBtn = e.target.closest("[data-mtp-group-idx]");
    if (groupBtn) {
      currentModel = groupBtn.dataset.mtpModelVal;
      currentThinking = null;
      paintSelection();
      paintModels();
      onChange(currentModel, currentThinking, { preservePicker: true });
      return;
    }
    const cwBtn = e.target.closest("[data-mtp-context-val]");
    if (cwBtn) {
      currentContextWindow = cwBtn.dataset.mtpContextVal || null;
      paintSelection();
      onChange(currentModel, currentThinking, { preservePicker: true, contextWindow: currentContextWindow });
      return;
    }
    const modelBtn = e.target.closest("[data-mtp-model-val]");
    const thinkBtn = e.target.closest("[data-mtp-think-val]");
    if (!modelBtn && !thinkBtn) return;
    if (modelBtn && modelBtn.dataset.mtpModelVal !== currentModel) {
      currentModel = modelBtn.dataset.mtpModelVal;
      const nextSelected = options.find((o) => o.value === currentModel);
      const nextCwList = Array.isArray(nextSelected?.contextWindows) ? nextSelected.contextWindows : [];
      if (!nextCwList.length) {
        currentContextWindow = null;
      } else if (!nextCwList.some((o) => o.value === currentContextWindow)) {
        currentContextWindow = nextSelected.defaultContextWindow || nextCwList[0].value;
      }
      if (customMode) {
        const nextLevels = thinkingForModel(currentModel) || [];
        if (currentThinking && !nextLevels.includes(currentThinking)) currentThinking = null;
      } else {
        const defaults = agentDefaultModel(agent);
        currentThinking = currentModel === defaults.model ? defaults.thinking : modelChoice(agent, currentModel, currentThinking).thinking;
      }
    }
    if (modelBtn && cached?.onDemandModelOptions) {
      const chosenModel = currentModel;
      paintSelection();
      paintModels();
      onChange(chosenModel, currentThinking, { preservePicker: true, contextWindow: currentContextWindow });
      void ensureModelOptions(agent, chosenModel).then(() => {
        if (hostEl.isConnected && currentModel === chosenModel) paintSelection();
      }).catch(e => { if (currentModel === chosenModel) trigger.title = String(e.message || e); });
      return;
    }
    if (thinkBtn) currentThinking = thinkBtn.dataset.mtpThinkVal || null;
    paintSelection();
    paintModels();
    onChange(currentModel, currentThinking, { preservePicker: true, contextWindow: currentContextWindow });
  });
  return { refresh: paintSelection };
}
