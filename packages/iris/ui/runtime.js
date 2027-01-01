// Iris 3-Tier runtime: Light reactive state + Standard interactive controls &
// per-session localStorage persistence + Boost sandboxed iframe bridge hydration.
import { isSafeStateKey, normalizeTier } from "./compiler.js";
import { hydrateBoostFallback, hydrateBoostShell } from "./boost-sandbox.js";
import { hydrateArtifact } from "./artifact.js";
import { renderArtifactPreview } from "./renderer.js";

const STATE_KEY_PREFIX = "astrism.iris.state.v1";
const hydratedRoots = new WeakMap();

export function buildStateKey(sessionId, widgetId) {
  const sid = String(sessionId || "global").trim() || "global";
  const wid = String(widgetId || "").trim();
  if (!wid) return "";
  return `${STATE_KEY_PREFIX}:${sid}:${wid}`;
}

function getStorage() {
  try {
    if (typeof localStorage !== "undefined") return localStorage;
  } catch {
    return null;
  }
  return null;
}

export function loadWidgetState(sessionId, widgetId) {
  const key = buildStateKey(sessionId, widgetId);
  const store = getStorage();
  if (!key || !store) return null;
  try {
    const raw = store.getItem(key);
    if (!raw) return null;
    const parsed = JSON.parse(raw);
    return parsed && typeof parsed === "object" ? parsed : null;
  } catch {
    return null;
  }
}

export function saveWidgetState(sessionId, widgetId, data) {
  const key = buildStateKey(sessionId, widgetId);
  const store = getStorage();
  if (!key || !store) return false;
  try {
    store.setItem(key, JSON.stringify(data));
    return true;
  } catch {
    return false;
  }
}

export function clearWidgetState(sessionId, widgetId) {
  const key = buildStateKey(sessionId, widgetId);
  const store = getStorage();
  if (!key || !store) return false;
  try {
    store.removeItem(key);
    return true;
  } catch {
    return false;
  }
}

function cloneState(source) {
  const out = Object.create(null);
  if (!source || typeof source !== "object") return out;
  for (const [k, v] of Object.entries(source)) {
    if (!isSafeStateKey(k)) continue;
    if (typeof v === "string" || typeof v === "number" || typeof v === "boolean") {
      out[k] = v;
    }
  }
  return out;
}

function toPlainObject(state) {
  const out = {};
  for (const key of Object.keys(state)) {
    if (isSafeStateKey(key)) out[key] = state[key];
  }
  return out;
}

function parseBoolString(raw) {
  if (typeof raw === "boolean") return raw;
  const s = String(raw ?? "").trim().toLowerCase();
  return s === "true" || s === "1" || s === "yes" || s === "on";
}

function coerceValue(raw, current) {
  if (typeof current === "number") {
    const n = Number(raw);
    return Number.isFinite(n) ? n : current;
  }
  if (typeof current === "boolean") {
    return parseBoolString(raw);
  }
  if (raw === "true" || raw === "false") return raw === "true";
  return String(raw ?? "");
}

function formatStateValue(val) {
  if (typeof val === "boolean") return val ? "是" : "否";
  if (val === undefined || val === null) return "";
  return String(val);
}

export function applyAction(state, initialState, spec = {}) {
  const action = String(spec.action ?? "").toLowerCase();
  const target = isSafeStateKey(spec.target) ? spec.target : "";

  if (action === "set") {
    if (!target) return { changed: false, state, message: "缺少目标状态键" };
    const nextVal = coerceValue(spec.value, state[target]);
    state[target] = nextVal;
    return { changed: true, state, message: `已设置 ${target} = ${formatStateValue(nextVal)}` };
  }

  if (action === "toggle") {
    if (!target) return { changed: false, state, message: "缺少目标状态键" };
    const cur = state[target];
    if (spec.value !== undefined && spec.value !== "") {
      const alt = String(spec.value);
      state[target] = String(cur ?? "") === alt ? String(initialState[target] ?? "") : alt;
    } else {
      state[target] = !parseBoolString(cur);
    }
    return { changed: true, state, message: `已切换 ${target} → ${formatStateValue(state[target])}` };
  }

  if (action === "increment") {
    if (!target) return { changed: false, state, message: "缺少目标状态键" };
    const step = Number.isFinite(Number(spec.step)) ? Number(spec.step) : 1;
    const base = Number.isFinite(Number(state[target])) ? Number(state[target]) : 0;
    let next = base + step;
    // Round decimal addition at the precision supplied by the operands,
    // not at a fixed three decimals. Avoid multiplying finite large values.
    const places = (value) => {
      const [mantissa, exponent = "0"] = String(value).split("e");
      return Math.max(0, (mantissa.split(".")[1]?.length || 0) - Number(exponent));
    };
    const precision = Math.max(places(base), places(step));
    if (Number.isFinite(next) && precision <= 100) next = Number(next.toFixed(precision));
    if (Number.isFinite(spec.min)) next = Math.max(spec.min, next);
    if (Number.isFinite(spec.max)) next = Math.min(spec.max, next);
    if (!Number.isFinite(next)) return { changed: false, state, message: "数值增量超出有限范围" };
    state[target] = next;
    return { changed: true, state, message: `${target} 已更新为 ${state[target]}` };
  }

  if (action === "reset") {
    for (const key of Object.keys(state)) delete state[key];
    Object.assign(state, cloneState(initialState));
    return { changed: true, state, message: "已重置为初始状态" };
  }

  if (action === "copy") {
    const text =
      spec.text !== undefined && spec.text !== ""
        ? String(spec.text)
        : target && Object.prototype.hasOwnProperty.call(state, target)
          ? String(state[target])
          : JSON.stringify(toPlainObject(state), null, 2);
    return { changed: false, state, copyText: text, message: "已复制内容" };
  }

  if (action === "dispatch") {
    return {
      changed: false,
      state,
      dispatch: true,
      message: spec.label ? `已回传操作：${spec.label}` : "已回传操作",
    };
  }

  if (action === "submit") {
    const snapshot = toPlainObject(spec.values ? { ...state, ...cloneState(spec.values) } : state);
    Object.assign(state, cloneState(snapshot));
    const count = Object.keys(snapshot).length;
    return { changed: true, state, dispatch: true, message: `已提交 ${count} 项表单状态` };
  }

  return { changed: false, state, message: `忽略未知动作: ${action}` };
}

function readInitialState(rootEl) {
  const raw = rootEl.getAttribute("data-iris-initial-state") || "{}";
  try {
    const parsed = JSON.parse(raw);
    return cloneState(parsed);
  } catch {
    return Object.create(null);
  }
}

function parseSortableValue(text) {
  const cleaned = String(text ?? "").trim();
  const numMatch = cleaned.match(/^[-+]?\d+(?:\.\d+)?/);
  if (numMatch && cleaned.replace(numMatch[0], "").trim().match(/^(?:%|ms|s|kb|mb|gb|tok|tok\/s)?$/i)) {
    return { kind: "num", value: Number(numMatch[0]) };
  }
  return { kind: "str", value: cleaned };
}

export function hydrateRoot(rootEl, options = {}) {
  if (!rootEl || typeof rootEl.querySelectorAll !== "function") return () => {};
  const existing = hydratedRoots.get(rootEl);
  if (existing) return existing;

  const controller = new AbortController();
  const signal = controller.signal;
  const externalSignal = options.signal;
  let statusTimer = 0;

  const tier = normalizeTier(options.tier || rootEl.getAttribute("data-iris-tier"), "standard");
  const isStandard = tier === "standard" || tier === "boost";
  const sessionId = options.sessionId || rootEl.getAttribute("data-iris-session-id") || "";
  const widgetId = options.widgetId || rootEl.getAttribute("data-iris-widget-id") || "";
  const canPersist = isStandard && Boolean(sessionId) && Boolean(widgetId);

  const persisted = canPersist ? loadWidgetState(sessionId, widgetId) || {} : options.localState?.current || {};
  const persistedMeta = {
    values: persisted.values && typeof persisted.values === "object" ? persisted.values : {},
    tabs: persisted.tabs && typeof persisted.tabs === "object" ? persisted.tabs : {},
    checks: persisted.checks && typeof persisted.checks === "object" ? persisted.checks : {},
    tables: persisted.tables && typeof persisted.tables === "object" ? persisted.tables : {},
  };

  const initialState = readInitialState(rootEl);
  const state = cloneState(initialState);

  for (const input of rootEl.querySelectorAll("[data-iris-input]")) {
    const name = input.getAttribute("data-iris-input");
    if (!isSafeStateKey(name)) continue;
    if (!Object.prototype.hasOwnProperty.call(state, name)) {
      const val = input.type === "number" ? Number(input.value || 0) : input.value;
      state[name] = Number.isNaN(val) ? 0 : val;
      initialState[name] = state[name];
    }
  }

  // Restore persisted form/input state for Standard/Boost tiers
  if ((canPersist || options.localState) && persistedMeta.values) {
    for (const [k, v] of Object.entries(cloneState(persistedMeta.values))) {
      state[k] = v;
    }
  }

  const persist = () => {
    if (!canPersist && !options.localState) return;
    persistedMeta.values = toPlainObject(state);
    if (options.localState) options.localState.current = persistedMeta;
    if (canPersist) saveWidgetState(sessionId, widgetId, persistedMeta);
  };

  const getInputBounds = (target) => {
    const el = rootEl.querySelector(`[data-iris-input="${CSS.escape(target)}"]`);
    if (el && el.type === "number") {
      return {
        min: el.min !== "" ? Number(el.min) : undefined,
        max: el.max !== "" ? Number(el.max) : undefined,
      };
    }
    const prog = rootEl.querySelector(`[data-iris-bind-progress="${CSS.escape(target)}"]`);
    if (prog) {
      const max = Number(prog.getAttribute("data-iris-max"));
      if (Number.isFinite(max) && max > 0) return { min: 0, max };
    }
    return {};
  };

  const syncDom = () => {
    for (const el of rootEl.querySelectorAll("[data-iris-bind]")) {
      const key = el.getAttribute("data-iris-bind");
      if (key && Object.prototype.hasOwnProperty.call(state, key)) {
        el.textContent = formatStateValue(state[key]);
      }
    }

    for (const prog of rootEl.querySelectorAll("[data-iris-bind-progress]")) {
      const key = prog.getAttribute("data-iris-bind-progress");
      if (!key || !Object.prototype.hasOwnProperty.call(state, key)) continue;
      const max = Math.max(0.0001, Number(prog.getAttribute("data-iris-max")) || 100);
      const val = Math.max(0, Math.min(max, Number(state[key]) || 0));
      const pct = Math.max(0, Math.min(100, (val / max) * 100));
      const fill = prog.querySelector(".iris-progress-fill");
      if (fill) fill.style.width = `${pct.toFixed(1)}%`;
      const track = prog.querySelector('[role="progressbar"]');
      if (track) track.setAttribute("aria-valuenow", String(val));
    }

    for (const input of rootEl.querySelectorAll("[data-iris-input]")) {
      const key = input.getAttribute("data-iris-input");
      if (!key || !Object.prototype.hasOwnProperty.call(state, key)) continue;
      const next = String(state[key] ?? "");
      if (document.activeElement !== input && input.value !== next) {
        input.value = next;
      }
    }
  };

  const showStatus = (message, isError = false) => {
    const statusEl = rootEl.querySelector(".iris-status");
    if (!statusEl) return;
    statusEl.hidden = !message;
    statusEl.textContent = message || "";
    statusEl.classList.toggle("is-error", isError);
    clearTimeout(statusTimer);
    if (message) {
      statusTimer = setTimeout(() => {
        if (!signal.aborted && statusEl.isConnected) statusEl.hidden = true;
      }, 3200);
    }
  };

  const notify = (actionInfo) => {
    const snapshot = toPlainObject(state);
    if (typeof options.onStateChange === "function") options.onStateChange(snapshot, rootEl);
    if (typeof options.onAction === "function" && actionInfo) {
      options.onAction({ ...actionInfo, widgetId, sessionId }, snapshot, rootEl);
    }
  };

  const doCopy = async (text) => {
    if (typeof options.copyText === "function") {
      await options.copyText(text);
      return;
    }
    if (typeof navigator !== "undefined" && navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      return;
    }
    throw Error("当前环境不支持剪贴板复制");
  };

  // ---- Standard: Tabs ----
  const activateTab = (tabsEl, tabId, shouldPersist = true) => {
    const tabsKey = tabsEl.getAttribute("data-iris-tabs") || "";
    const btns = [...tabsEl.querySelectorAll(":scope > .iris-tablist > [data-iris-tab-btn]")];
    const panels = [...tabsEl.querySelectorAll(":scope > .iris-tabpanels > [data-iris-tab-panel]")];
    if (!btns.length) return;
    const exists = btns.some((b) => b.getAttribute("data-iris-tab-btn") === tabId);
    const activeId = exists ? tabId : btns[0].getAttribute("data-iris-tab-btn");
    for (const btn of btns) {
      const selected = btn.getAttribute("data-iris-tab-btn") === activeId;
      btn.setAttribute("aria-selected", selected ? "true" : "false");
      btn.tabIndex = selected ? 0 : -1;
    }
    for (const panel of panels) {
      panel.hidden = panel.getAttribute("data-iris-tab-panel") !== activeId;
    }
    if (shouldPersist && tabsKey) {
      persistedMeta.tabs[tabsKey] = activeId;
      persist();
    }
  };

  if (isStandard) {
    for (const tabsEl of rootEl.querySelectorAll("[data-iris-tabs]")) {
      const tabsKey = tabsEl.getAttribute("data-iris-tabs") || "";
      const savedTab = tabsKey ? persistedMeta.tabs[tabsKey] : "";
      if (savedTab) activateTab(tabsEl, savedTab, false);
    }
  }

  // ---- Standard: Checklist ----
  const updateChecklistProgress = (listEl) => {
    const inputs = [...listEl.querySelectorAll("[data-iris-check-input]")];
    const done = inputs.filter((i) => i.checked).length;
    const badge = listEl.querySelector("[data-iris-check-progress]");
    if (badge) badge.textContent = `${done} / ${inputs.length}`;
    for (const inp of inputs) {
      inp.closest(".iris-check-item")?.classList.toggle("is-checked", inp.checked);
    }
  };

  if (isStandard) {
    for (const listEl of rootEl.querySelectorAll("[data-iris-checklist]")) {
      const listKey = listEl.getAttribute("data-iris-checklist") || "";
      const savedMap = listKey && persistedMeta.checks[listKey];
      if (savedMap && typeof savedMap === "object") {
        for (const inp of listEl.querySelectorAll("[data-iris-check-input]")) {
          const itemId = inp.getAttribute("data-iris-check-input");
          if (itemId && Object.prototype.hasOwnProperty.call(savedMap, itemId)) {
            inp.checked = Boolean(savedMap[itemId]);
          }
        }
      }
      updateChecklistProgress(listEl);
    }
  }

  // ---- Standard: Table sort & filter ----
  const applyTableView = (tableCard, tableState) => {
    const table = tableCard.querySelector("table.iris-table");
    const tbody = table?.querySelector("tbody");
    if (!tbody) return;
    const rows = [...tbody.querySelectorAll("tr[data-iris-row-idx]")];
    if (!rows.length) return;

    const filterStr = String(tableState.filter || "").trim().toLowerCase();
    const sortCol = Number.isInteger(tableState.sortCol) ? tableState.sortCol : -1;
    const sortDir = tableState.sortDir === "asc" || tableState.sortDir === "desc" ? tableState.sortDir : "none";

    // Sort
    rows.sort((a, b) => {
      if (sortDir === "none" || sortCol < 0) {
        return Number(a.getAttribute("data-iris-row-idx")) - Number(b.getAttribute("data-iris-row-idx"));
      }
      const cellA = parseSortableValue(a.children[sortCol]?.textContent || "");
      const cellB = parseSortableValue(b.children[sortCol]?.textContent || "");
      let cmp;
      if (cellA.kind === "num" && cellB.kind === "num") {
        cmp = cellA.value - cellB.value;
      } else if (cellA.kind !== cellB.kind) {
        // Keep numeric and text values in distinct ordered groups. Mixing
        // numeric and lexical comparisons creates a non-transitive sort.
        cmp = cellA.kind === "num" ? -1 : 1;
      } else {
        cmp = String(cellA.value).localeCompare(String(cellB.value), "zh-CN");
      }
      return sortDir === "asc" ? cmp : -cmp;
    });
    for (const r of rows) tbody.appendChild(r);

    // Update header indicators
    for (const th of tableCard.querySelectorAll("th[data-iris-sort-col]")) {
      const col = Number(th.getAttribute("data-iris-sort-col"));
      const isActive = col === sortCol && sortDir !== "none";
      th.setAttribute("aria-sort", isActive ? (sortDir === "asc" ? "ascending" : "descending") : "none");
      const ind = th.querySelector(".iris-sort-ind");
      if (ind) ind.textContent = isActive ? (sortDir === "asc" ? "▲" : "▼") : "↕";
    }

    // Filter
    let visible = 0;
    for (const r of rows) {
      const match = !filterStr || (r.textContent || "").toLowerCase().includes(filterStr);
      r.hidden = !match;
      if (match) visible++;
    }
    const countEl = tableCard.querySelector("[data-iris-table-count]");
    if (countEl) countEl.textContent = `${visible} / ${rows.length}`;
  };

  if (isStandard) {
    for (const tableCard of rootEl.querySelectorAll("[data-iris-table]")) {
      const key = tableCard.getAttribute("data-iris-table") || "";
      const saved = key && persistedMeta.tables[key];
      if (!saved || typeof saved !== "object") continue;
      const filterInput = tableCard.querySelector("[data-iris-table-filter]");
      if (filterInput && typeof saved.filter === "string") filterInput.value = saved.filter;
      applyTableView(tableCard, saved);
    }
  }

  // ---- Event handlers ----
  const onInput = (event) => {
    const filterEl = event.target?.closest?.("[data-iris-table-filter]");
    if (filterEl && rootEl.contains(filterEl)) {
      const tableCard = filterEl.closest("[data-iris-table]");
      const key = tableCard?.getAttribute("data-iris-table") || "";
      if (tableCard && key) {
        const cur = (persistedMeta.tables[key] && typeof persistedMeta.tables[key] === "object")
          ? persistedMeta.tables[key]
          : { filter: "", sortCol: -1, sortDir: "none" };
        cur.filter = filterEl.value;
        persistedMeta.tables[key] = cur;
        applyTableView(tableCard, cur);
        persist();
      }
      return;
    }

    const checkEl = event.target?.closest?.("[data-iris-check-input]");
    if (checkEl && rootEl.contains(checkEl)) {
      const listEl = checkEl.closest("[data-iris-checklist]");
      const listKey = listEl?.getAttribute("data-iris-checklist") || "";
      const itemId = checkEl.getAttribute("data-iris-check-input") || "";
      if (listEl && listKey && itemId) {
        const map = (persistedMeta.checks[listKey] && typeof persistedMeta.checks[listKey] === "object")
          ? persistedMeta.checks[listKey]
          : {};
        map[itemId] = Boolean(checkEl.checked);
        persistedMeta.checks[listKey] = map;
        updateChecklistProgress(listEl);
        persist();
        notify({ action: "check", target: `${listKey}.${itemId}`, value: Boolean(checkEl.checked) });
      }
      return;
    }

    const el = event.target?.closest?.("[data-iris-input]");
    if (!el || !rootEl.contains(el)) return;
    const key = el.getAttribute("data-iris-input");
    if (!isSafeStateKey(key)) return;
    const value = el.type === "number" ? Number(el.value || 0) : el.value;
    state[key] = Number.isNaN(value) ? 0 : value;
    syncDom();
    persist();
    notify({ action: "input", target: key, value: state[key] });
  };

  const onClick = async (event) => {
    const tabBtn = event.target?.closest?.("[data-iris-tab-btn]");
    if (tabBtn && rootEl.contains(tabBtn)) {
      const tabsEl = tabBtn.closest("[data-iris-tabs]");
      const tabId = tabBtn.getAttribute("data-iris-tab-btn");
      if (tabsEl && tabId) {
        activateTab(tabsEl, tabId, true);
        notify({ action: "tab", target: tabsEl.getAttribute("data-iris-tabs") || "", value: tabId });
      }
      return;
    }

    const sortTh = event.target?.closest?.("th[data-iris-sort-col]");
    if (sortTh && rootEl.contains(sortTh)) {
      const tableCard = sortTh.closest("[data-iris-table]");
      const key = tableCard?.getAttribute("data-iris-table") || "";
      const col = Number(sortTh.getAttribute("data-iris-sort-col"));
      if (tableCard && key && Number.isInteger(col)) {
        const cur = (persistedMeta.tables[key] && typeof persistedMeta.tables[key] === "object")
          ? persistedMeta.tables[key]
          : { filter: "", sortCol: -1, sortDir: "none" };
        if (cur.sortCol !== col) {
          cur.sortCol = col;
          cur.sortDir = "asc";
        } else {
          cur.sortDir = cur.sortDir === "asc" ? "desc" : cur.sortDir === "desc" ? "none" : "asc";
        }
        persistedMeta.tables[key] = cur;
        applyTableView(tableCard, cur);
        persist();
      }
      return;
    }

    const btn = event.target?.closest?.("button[data-iris-action]");
    if (!btn || !rootEl.contains(btn)) return;
    const action = btn.getAttribute("data-iris-action");
    if (action === "submit") return;

    const target = btn.getAttribute("data-iris-target") || "";
    const bounds = target ? getInputBounds(target) : {};
    const result = applyAction(state, initialState, {
      action,
      target,
      label: btn.textContent?.trim() || "",
      value: btn.getAttribute("data-iris-value") ?? undefined,
      step: btn.getAttribute("data-iris-step") ?? undefined,
      text: btn.getAttribute("data-iris-copy-text") ?? undefined,
      min: bounds.min,
      max: bounds.max,
    });

    if (action === "copy") {
      try {
        await doCopy(result.copyText ?? "");
        showStatus(result.message);
        notify({ action: "copy", target, message: result.message });
      } catch (err) {
        showStatus(`复制失败：${err?.message || err}`, true);
        notify({ action: "copy", target, error: String(err?.message || err) });
      }
      return;
    }

    if (result.changed) {
      syncDom();
      persist();
    }
    showStatus(result.message);
    notify({
      action,
      target,
      value: btn.getAttribute("data-iris-value") ?? undefined,
      label: btn.textContent?.trim() || "",
      dispatch: Boolean(result.dispatch),
      message: result.message,
    });
  };

  const onKeydown = (event) => {
    const sortTh = event.target?.closest?.("th[data-iris-sort-col]");
    if (sortTh && rootEl.contains(sortTh) && (event.key === "Enter" || event.key === " ")) {
      event.preventDefault();
      sortTh.click();
      return;
    }
    const tabBtn = event.target?.closest?.("[data-iris-tab-btn]");
    if (tabBtn && rootEl.contains(tabBtn) && (event.key === "ArrowRight" || event.key === "ArrowLeft")) {
      event.preventDefault();
      const tabsEl = tabBtn.closest("[data-iris-tabs]");
      const btns = [...(tabsEl?.querySelectorAll(":scope > .iris-tablist > [data-iris-tab-btn]") || [])];
      const curIdx = btns.indexOf(tabBtn);
      if (curIdx >= 0 && btns.length > 1) {
        const nextIdx = (curIdx + (event.key === "ArrowRight" ? 1 : -1) + btns.length) % btns.length;
        const nextBtn = btns[nextIdx];
        activateTab(tabsEl, nextBtn.getAttribute("data-iris-tab-btn"), true);
        nextBtn.focus();
      }
    }
  };

  const onSubmit = (event) => {
    const form = event.target?.closest?.("form[data-iris-form]");
    if (!form || !rootEl.contains(form)) return;
    event.preventDefault();
    const values = Object.create(null);
    for (const input of form.querySelectorAll("[data-iris-input]")) {
      const name = input.getAttribute("data-iris-input");
      if (!isSafeStateKey(name)) continue;
      const val = input.type === "number" ? Number(input.value || 0) : input.value;
      values[name] = Number.isNaN(val) ? 0 : val;
    }
    const formId = form.getAttribute("data-iris-form") || "form";
    const result = applyAction(state, initialState, { action: "submit", values });
    syncDom();
    persist();
    showStatus(`${result.message} (${formId})`);
    notify({
      action: "submit",
      target: formId,
      values: toPlainObject(values),
      dispatch: true,
      message: result.message,
    });
  };

  rootEl.addEventListener("input", onInput, { signal });
  rootEl.addEventListener("change", onInput, { signal });
  rootEl.addEventListener("click", onClick, { signal });
  rootEl.addEventListener("keydown", onKeydown, { signal });
  rootEl.addEventListener("submit", onSubmit, { signal });

  syncDom();
  if (typeof options.onStateChange === "function") options.onStateChange(toPlainObject(state), rootEl);

  const dispose = () => {
    if (signal.aborted) return;
    clearTimeout(statusTimer);
    controller.abort();
    hydratedRoots.delete(rootEl);
    rootEl.removeAttribute("data-iris-hydrated");
    if (externalSignal) externalSignal.removeEventListener("abort", dispose);
  };

  if (externalSignal) {
    if (externalSignal.aborted) {
      dispose();
      return dispose;
    }
    externalSignal.addEventListener("abort", dispose, { once: true });
  }

  rootEl.setAttribute("data-iris-hydrated", "true");
  hydratedRoots.set(rootEl, dispose);
  return dispose;
}

function hydratePreview(container, options = {}) {
  if (!container || typeof container.querySelectorAll !== "function") return () => {};
  const disposers = [];

  if (container.matches?.(".iris-root")) {
    disposers.push(hydrateRoot(container, options));
  }
  for (const el of container.querySelectorAll(".iris-root")) {
    if (el.closest(".iris-artifact") && !container.matches?.(".iris-artifact-preview")) continue;
    disposers.push(hydrateRoot(el, options));
  }

  const boostOpts = {
    signal: options.signal,
    sessionId: options.sessionId,
    widgetId: options.widgetId,
    onAction: options.onAction,
    onSwitchTier: options.onSwitchTier,
    getTheme: options.getTheme,
    loadState: (sid, wid) => {
      const data = loadWidgetState(sid || options.sessionId, wid);
      return data?.boost ?? null;
    },
    saveState: (sid, wid, boostState) => {
      const effSid = sid || options.sessionId;
      if (!effSid || !wid) return;
      const existing = loadWidgetState(effSid, wid) || {};
      saveWidgetState(effSid, wid, { ...existing, boost: boostState });
    },
  };

  if (container.matches?.(".iris-boost-shell")) {
    disposers.push(hydrateBoostShell(container, boostOpts));
  }
  for (const el of container.querySelectorAll(".iris-boost-shell")) {
    if (el.closest(".iris-artifact") && !container.matches?.(".iris-artifact-preview")) continue;
    disposers.push(hydrateBoostShell(el, boostOpts));
  }

  if (container.matches?.(".iris-boost-fallback")) {
    disposers.push(hydrateBoostFallback(container, boostOpts));
  }
  for (const el of container.querySelectorAll(".iris-boost-fallback")) {
    if (el.closest(".iris-artifact") && !container.matches?.(".iris-artifact-preview")) continue;
    disposers.push(hydrateBoostFallback(el, boostOpts));
  }

  return () => {
    for (const fn of disposers) fn();
  };
}


export function hydrateContainer(container, options = {}) {
  if (!container || typeof container.querySelectorAll !== "function") return () => {};
  const disposers = [hydratePreview(container, options)];
  if (container.matches?.(".iris-artifact")) {
    disposers.push(hydrateArtifact(container, options, renderArtifactPreview, hydratePreview));
  }
  for (const el of container.querySelectorAll(".iris-artifact")) {
    const release = hydrateArtifact(el, options, renderArtifactPreview, hydratePreview);
    // A live preview may have moved to the next stream node.
    disposers.push(() => { if (!el.isConnected || container.contains(el)) release(); });
  }
  return () => { for (const fn of disposers) fn(); };
}
