// Isolated sandbox state runtime for Intelligent UI instances.
// Strict allowlist actions only; zero eval, zero network access, zero host API mutation.
import { isSafeStateKey } from "./compiler.js";

const hydratedRoots = new WeakMap();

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

// Pure state transition helper (also unit-tested directly in Node).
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
    if (Number.isFinite(spec.min)) next = Math.max(spec.min, next);
    if (Number.isFinite(spec.max)) next = Math.min(spec.max, next);
    // Avoid floating point drift like 0.30000000000000004
    state[target] = Math.round(next * 1000) / 1000;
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

  if (action === "submit") {
    const snapshot = toPlainObject(spec.values ? { ...state, ...cloneState(spec.values) } : state);
    Object.assign(state, cloneState(snapshot));
    const count = Object.keys(snapshot).length;
    return { changed: true, state, message: `已提交 ${count} 项表单状态` };
  }

  return { changed: false, state, message: `忽略未知动作: ${action}` };
}

function readInitialState(rootEl) {
  const raw = rootEl.getAttribute("data-iui-initial-state") || "{}";
  try {
    const parsed = JSON.parse(raw);
    return cloneState(parsed);
  } catch {
    return Object.create(null);
  }
}

export function hydrateRoot(rootEl, options = {}) {
  if (!rootEl || typeof rootEl.querySelectorAll !== "function") return () => {};
  const existing = hydratedRoots.get(rootEl);
  if (existing) return existing;

  const controller = new AbortController();
  const signal = controller.signal;
  const externalSignal = options.signal;
  let statusTimer = 0;

  const initialState = readInitialState(rootEl);
  const state = cloneState(initialState);

  // Also absorb initial DOM input values for fields declared without explicit initial state
  for (const input of rootEl.querySelectorAll("[data-iui-input]")) {
    const name = input.getAttribute("data-iui-input");
    if (!isSafeStateKey(name)) continue;
    if (!Object.prototype.hasOwnProperty.call(state, name)) {
      const val = input.type === "number" ? Number(input.value || 0) : input.value;
      state[name] = Number.isNaN(val) ? 0 : val;
      initialState[name] = state[name];
    }
  }

  const getInputBounds = (target) => {
    const el = rootEl.querySelector(`[data-iui-input="${CSS.escape(target)}"]`);
    if (el && el.type === "number") {
      return {
        min: el.min !== "" ? Number(el.min) : undefined,
        max: el.max !== "" ? Number(el.max) : undefined,
      };
    }
    const prog = rootEl.querySelector(`[data-iui-bind-progress="${CSS.escape(target)}"]`);
    if (prog) {
      const max = Number(prog.getAttribute("data-iui-max"));
      if (Number.isFinite(max) && max > 0) return { min: 0, max };
    }
    return {};
  };

  const syncDom = () => {
    for (const el of rootEl.querySelectorAll("[data-iui-bind]")) {
      const key = el.getAttribute("data-iui-bind");
      if (key && Object.prototype.hasOwnProperty.call(state, key)) {
        el.textContent = formatStateValue(state[key]);
      }
    }

    for (const prog of rootEl.querySelectorAll("[data-iui-bind-progress]")) {
      const key = prog.getAttribute("data-iui-bind-progress");
      if (!key || !Object.prototype.hasOwnProperty.call(state, key)) continue;
      const max = Math.max(0.0001, Number(prog.getAttribute("data-iui-max")) || 100);
      const val = Math.max(0, Math.min(max, Number(state[key]) || 0));
      const pct = Math.max(0, Math.min(100, (val / max) * 100));
      const fill = prog.querySelector(".iui-progress-fill");
      if (fill) fill.style.width = `${pct.toFixed(1)}%`;
      const track = prog.querySelector('[role="progressbar"]');
      if (track) track.setAttribute("aria-valuenow", String(val));
    }

    for (const input of rootEl.querySelectorAll("[data-iui-input]")) {
      const key = input.getAttribute("data-iui-input");
      if (!key || !Object.prototype.hasOwnProperty.call(state, key)) continue;
      const next = String(state[key] ?? "");
      if (document.activeElement !== input && input.value !== next) {
        input.value = next;
      }
    }
  };

  const showStatus = (message, isError = false) => {
    const statusEl = rootEl.querySelector(".iui-status");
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
    if (typeof options.onAction === "function" && actionInfo) options.onAction(actionInfo, snapshot, rootEl);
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

  const onInput = (event) => {
    const el = event.target?.closest?.("[data-iui-input]");
    if (!el || !rootEl.contains(el)) return;
    const key = el.getAttribute("data-iui-input");
    if (!isSafeStateKey(key)) return;
    const value = el.type === "number" ? Number(el.value || 0) : el.value;
    state[key] = Number.isNaN(value) ? 0 : value;
    syncDom();
    notify({ action: "input", target: key, value: state[key] });
  };

  const onClick = async (event) => {
    const btn = event.target?.closest?.("button[data-iui-action]");
    if (!btn || !rootEl.contains(btn)) return;
    const action = btn.getAttribute("data-iui-action");
    if (action === "submit") return; // handled by form submit

    const target = btn.getAttribute("data-iui-target") || "";
    const bounds = target ? getInputBounds(target) : {};
    const result = applyAction(state, initialState, {
      action,
      target,
      value: btn.getAttribute("data-iui-value") ?? undefined,
      step: btn.getAttribute("data-iui-step") ?? undefined,
      text: btn.getAttribute("data-iui-copy-text") ?? undefined,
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

    if (result.changed) syncDom();
    showStatus(result.message);
    notify({ action, target, message: result.message });
  };

  const onSubmit = (event) => {
    const form = event.target?.closest?.("form[data-iui-form]");
    if (!form || !rootEl.contains(form)) return;
    event.preventDefault();
    const values = Object.create(null);
    for (const input of form.querySelectorAll("[data-iui-input]")) {
      const name = input.getAttribute("data-iui-input");
      if (!isSafeStateKey(name)) continue;
      const val = input.type === "number" ? Number(input.value || 0) : input.value;
      values[name] = Number.isNaN(val) ? 0 : val;
    }
    const formId = form.getAttribute("data-iui-form") || "form";
    const result = applyAction(state, initialState, { action: "submit", values });
    syncDom();
    showStatus(`${result.message} (${formId})`);
    notify({ action: "submit", target: formId, values: toPlainObject(values), message: result.message });
  };

  rootEl.addEventListener("input", onInput, { signal });
  rootEl.addEventListener("change", onInput, { signal });
  rootEl.addEventListener("click", onClick, { signal });
  rootEl.addEventListener("submit", onSubmit, { signal });

  syncDom();
  if (typeof options.onStateChange === "function") options.onStateChange(toPlainObject(state), rootEl);

  const dispose = () => {
    if (signal.aborted) return;
    clearTimeout(statusTimer);
    controller.abort();
    hydratedRoots.delete(rootEl);
    rootEl.removeAttribute("data-iui-hydrated");
    if (externalSignal) externalSignal.removeEventListener("abort", dispose);
  };

  if (externalSignal) {
    if (externalSignal.aborted) {
      dispose();
      return dispose;
    }
    externalSignal.addEventListener("abort", dispose, { once: true });
  }

  rootEl.setAttribute("data-iui-hydrated", "true");
  hydratedRoots.set(rootEl, dispose);
  return dispose;
}

export function hydrateContainer(container, options = {}) {
  if (!container || typeof container.querySelectorAll !== "function") return () => {};
  const disposers = [];
  if (container.matches?.(".iui-root")) {
    disposers.push(hydrateRoot(container, options));
  }
  for (const el of container.querySelectorAll(".iui-root")) {
    disposers.push(hydrateRoot(el, options));
  }
  return () => {
    for (const fn of disposers) fn();
  };
}
