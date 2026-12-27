import { escapeHtml } from "./store.js";

/**
 * Eases vertical height transitions when a container's content appears, collapses, or resizes,
 * while suppressing animation during window resizes, horizontal reflows, hidden tabs, or reduced motion.
 */
export function attachSmoothHeight(boxEl, contentEl, options = {}) {
  if (!boxEl || !contentEl || typeof ResizeObserver === "undefined") return () => {};
  const reduced =
    typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
  if (reduced) return () => {};

  const duration = options.duration ?? 220;
  const easing = options.easing ?? "cubic-bezier(0.2, 0.8, 0.2, 1)";
  let width = !document.hidden && contentEl.offsetWidth > 0 ? contentEl.offsetWidth : 0;
  let height = width > 0 ? contentEl.offsetHeight : 0;
  let animation = null;
  let suppressed = false;
  let raf1 = 0;
  let raf2 = 0;

  const settle = () => {
    animation = null;
    boxEl.style.overflow = "";
  };

  const cancelAnim = () => {
    const cur = animation;
    animation = null;
    cur?.cancel();
    boxEl.style.overflow = "";
  };

  const cancelFrames = () => {
    if (raf1) cancelAnimationFrame(raf1);
    if (raf2) cancelAnimationFrame(raf2);
    raf1 = 0;
    raf2 = 0;
  };

  const syncDimensions = () => {
    if (document.hidden) return;
    const nw = contentEl.offsetWidth;
    if (nw > 0) {
      width = nw;
      height = contentEl.offsetHeight;
    }
  };

  const suppressFrames = () => {
    suppressed = true;
    cancelFrames();
    raf1 = requestAnimationFrame(() => {
      raf1 = 0;
      raf2 = requestAnimationFrame(() => {
        raf2 = 0;
        suppressed = false;
        syncDimensions();
      });
    });
  };

  const onResize = () => {
    cancelAnim();
    suppressFrames();
  };

  const onVisibility = () => {
    cancelAnim();
    if (document.hidden) {
      cancelFrames();
      suppressed = false;
      return;
    }
    syncDimensions();
    suppressFrames();
  };

  const observer = new ResizeObserver(() => {
    const nw = contentEl.offsetWidth;
    const nh = contentEl.offsetHeight;
    if (document.hidden || nw === 0) {
      cancelAnim();
      return;
    }
    const widthChanged = width > 0 && Math.abs(nw - width) >= 1;
    if (suppressed || widthChanged || width === 0) {
      cancelAnim();
      width = nw;
      height = nh;
      return;
    }
    const from = animation ? boxEl.getBoundingClientRect().height : height;
    width = nw;
    height = nh;
    const prev = animation;
    animation = null;
    prev?.cancel();
    if (Math.abs(nh - from) < 2 || typeof boxEl.animate !== "function") {
      settle();
      return;
    }
    boxEl.style.overflow = "clip";
    animation = boxEl.animate([{ height: `${from}px` }, { height: `${nh}px` }], {
      duration,
      easing,
    });
    const cur = animation;
    cur.onfinish = cur.oncancel = () => {
      if (animation === cur) settle();
    };
  });

  observer.observe(contentEl);
  window.addEventListener("resize", onResize);
  document.addEventListener("visibilitychange", onVisibility);

  return () => {
    observer.disconnect();
    window.removeEventListener("resize", onResize);
    document.removeEventListener("visibilitychange", onVisibility);
    cancelFrames();
    cancelAnim();
  };
}

/**
 * Portal-based floating context menu with viewport clamping, keyboard navigation,
 * Shift+F10 anchor resolution, and target highlight attribute (`data-menu-open`).
 */
export function createContextMenuController() {
  let menuEl = null;
  let markedTarget = null;
  let previousFocus = null;
  let cleanupListeners = null;

  function close() {
    if (cleanupListeners) {
      cleanupListeners();
      cleanupListeners = null;
    }
    if (markedTarget) {
      markedTarget.removeAttribute("data-menu-open");
      markedTarget = null;
    }
    if (menuEl) {
      menuEl.remove();
      menuEl = null;
    }
    if (previousFocus && document.contains(previousFocus)) {
      previousFocus.focus({ preventScroll: true });
    }
    previousFocus = null;
  }

  function anchorFromEvent(event, fallbackEl) {
    const isKeyboard = event.button !== 2 && event.clientX === 0 && event.clientY === 0;
    if (!isKeyboard) return { x: event.clientX, y: event.clientY };
    const target = fallbackEl || (event.currentTarget instanceof Element ? event.currentTarget : null);
    const rect = target?.getBoundingClientRect();
    return rect ? { x: rect.left + 16, y: rect.top + Math.min(rect.height, 30) } : { x: 24, y: 24 };
  }

  function open({ anchor, header = "", items = [], highlightEl = null }) {
    close();
    previousFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;

    if (highlightEl) {
      markedTarget = highlightEl;
      markedTarget.setAttribute("data-menu-open", "1");
    }

    const panel = document.createElement("div");
    panel.className = "hub-ctx-menu";
    panel.setAttribute("role", "menu");
    panel.tabIndex = -1;

    if (header) {
      const head = document.createElement("div");
      head.className = "hub-ctx-header";
      head.textContent = header;
      head.title = header;
      panel.appendChild(head);
    }

    const actionHandlers = [];
    for (const item of items) {
      if (item.separator) {
        const sep = document.createElement("div");
        sep.className = "hub-ctx-sep";
        panel.appendChild(sep);
        continue;
      }
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = `hub-ctx-item ${item.danger ? "is-danger" : ""}`;
      btn.setAttribute("role", "menuitem");
      if (item.disabled) btn.disabled = true;

      const labelSpan = document.createElement("span");
      labelSpan.textContent = item.label;
      btn.appendChild(labelSpan);

      if (item.shortcut) {
        const scSpan = document.createElement("span");
        scSpan.className = "hub-ctx-shortcut";
        scSpan.textContent = item.shortcut;
        btn.appendChild(scSpan);
      }

      btn.addEventListener("click", (e) => {
        e.stopPropagation();
        const fn = item.onSelect;
        close();
        fn?.();
      });
      panel.appendChild(btn);
      if (!item.disabled) actionHandlers.push(btn);
    }

    document.body.appendChild(panel);
    menuEl = panel;

    const vw = window.visualViewport?.width ?? window.innerWidth;
    const vh = window.visualViewport?.height ?? window.innerHeight;
    const rect = panel.getBoundingClientRect();
    const left = Math.max(8, Math.min(anchor.x, vw - rect.width - 8));
    const top = Math.max(8, Math.min(anchor.y, vh - rect.height - 8));
    panel.style.left = `${left}px`;
    panel.style.top = `${top}px`;

    if (actionHandlers.length) {
      actionHandlers[0].focus({ preventScroll: true });
    } else {
      panel.focus({ preventScroll: true });
    }

    const onKeyDown = (e) => {
      if (e.key === "Escape") {
        e.preventDefault();
        close();
        return;
      }
      if (!actionHandlers.length) return;
      const idx = actionHandlers.indexOf(document.activeElement);
      if (e.key === "ArrowDown") {
        e.preventDefault();
        actionHandlers[(idx + 1) % actionHandlers.length].focus();
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        actionHandlers[(idx - 1 + actionHandlers.length) % actionHandlers.length].focus();
      } else if (e.key === "Home") {
        e.preventDefault();
        actionHandlers[0].focus();
      } else if (e.key === "End") {
        e.preventDefault();
        actionHandlers[actionHandlers.length - 1].focus();
      }
    };

    const onPointerDown = (e) => {
      if (!panel.contains(e.target)) close();
    };

    const onBlur = () => close();

    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("blur", onBlur);

    cleanupListeners = () => {
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("blur", onBlur);
    };
  }

  return { open, close, anchorFromEvent };
}

export function formatShortDateTime(raw) {
  if (!raw) return "";
  const ts = Date.parse(raw);
  if (Number.isNaN(ts)) return String(raw);
  const d = new Date(ts);
  const pad = (n) => String(n).padStart(2, "0");
  return `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function isQuotaResetPending(resetAt, nowMs = Date.now()) {
  if (!resetAt) return false;
  const ts = Date.parse(resetAt);
  return Number.isFinite(ts) && ts <= nowMs;
}

export function formatRelativeCountdown(resetAt, nowMs = Date.now()) {
  if (!resetAt) return { short: "", full: "", pending: false };
  const ts = Date.parse(resetAt);
  if (Number.isNaN(ts)) return { short: String(resetAt), full: String(resetAt), pending: false };
  const full = formatShortDateTime(resetAt);
  const diffMs = ts - nowMs;
  if (diffMs <= 0) {
    return { short: "待重置", full, pending: true };
  }
  const totalMin = Math.ceil(diffMs / 60000);
  if (totalMin < 60) {
    return { short: `↻ ${totalMin}m`, full, pending: false };
  }
  const totalHr = Math.floor(totalMin / 60);
  const remMin = totalMin % 60;
  if (totalHr < 24) {
    return {
      short: remMin > 0 ? `↻ ${totalHr}h${remMin}m` : `↻ ${totalHr}h`,
      full,
      pending: false,
    };
  }
  const days = Math.floor(totalHr / 24);
  const remHr = totalHr % 24;
  return {
    short: remHr > 0 ? `↻ ${days}d${remHr}h` : `↻ ${days}d`,
    full,
    pending: false,
  };
}

export function isStaleTimestamp(raw, nowMs = Date.now(), thresholdMs = 15 * 60 * 1000) {
  if (!raw) return false;
  const ts = Date.parse(raw);
  if (Number.isNaN(ts)) return false;
  return nowMs - ts > thresholdMs;
}

export function renderHighlightedMatch(text, query) {
  const source = String(text ?? "");
  const q = String(query ?? "").trim();
  if (!q) return escapeHtml(source);
  const lower = source.toLowerCase();
  const qLower = q.toLowerCase();
  let cursor = 0;
  let out = "";
  while (cursor < source.length) {
    const idx = lower.indexOf(qLower, cursor);
    if (idx === -1) {
      out += escapeHtml(source.slice(cursor));
      break;
    }
    if (idx > cursor) out += escapeHtml(source.slice(cursor, idx));
    out += `<mark>${escapeHtml(source.slice(idx, idx + q.length))}</mark>`;
    cursor = idx + q.length;
  }
  return out;
}

let dialogSeq = 0;

function openAppDialog({
  title = "确认操作",
  message = "",
  confirmLabel = "确定",
  cancelLabel = "取消",
  danger = false,
  alertOnly = false,
} = {}) {
  return new Promise((resolve) => {
    const previousFocus =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const seq = ++dialogSeq;
    const titleId = `hub-confirm-title-${seq}`;
    const msgId = `hub-confirm-msg-${seq}`;

    const backdrop = document.createElement("dialog");
    backdrop.className = "hub-confirm-backdrop";
    backdrop.dataset.hubDialog = alertOnly ? "alert" : "confirm";
    backdrop.setAttribute("aria-labelledby", titleId);
    backdrop.setAttribute("aria-describedby", msgId);

    const dialog = document.createElement("div");
    dialog.className = `hub-confirm-dialog${danger ? " is-danger" : ""}`;
    dialog.setAttribute("role", danger || alertOnly ? "alertdialog" : "dialog");
    dialog.setAttribute("aria-modal", "true");
    dialog.setAttribute("aria-labelledby", titleId);
    dialog.setAttribute("aria-describedby", msgId);
    dialog.tabIndex = -1;

    const head = document.createElement("div");
    head.className = "hub-confirm-head";

    if (danger || alertOnly) {
      const iconWrap = document.createElement("span");
      iconWrap.className = `hub-confirm-icon${danger ? " is-danger" : " is-info"}`;
      iconWrap.setAttribute("aria-hidden", "true");
      iconWrap.innerHTML = danger
        ? `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M10.29 3.86 1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0Z"/><line x1="12" y1="9" x2="12" y2="13"/><line x1="12" y1="17" x2="12.01" y2="17"/></svg>`
        : `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><line x1="12" y1="16" x2="12" y2="12"/><line x1="12" y1="8" x2="12.01" y2="8"/></svg>`;
      head.appendChild(iconWrap);
    }

    const titleEl = document.createElement("h3");
    titleEl.id = titleId;
    titleEl.className = "hub-confirm-title";
    titleEl.textContent = String(title || (alertOnly ? "提示" : "确认操作"));
    head.appendChild(titleEl);

    const bodyEl = document.createElement("p");
    bodyEl.id = msgId;
    bodyEl.className = "hub-confirm-message";
    bodyEl.textContent = String(message ?? "");

    const actions = document.createElement("div");
    actions.className = "hub-confirm-actions";

    let cancelBtn = null;
    if (!alertOnly) {
      cancelBtn = document.createElement("button");
      cancelBtn.type = "button";
      cancelBtn.className = "btn btn-sm hub-confirm-cancel";
      cancelBtn.textContent = String(cancelLabel || "取消");
      actions.appendChild(cancelBtn);
    }

    const okBtn = document.createElement("button");
    okBtn.type = "button";
    okBtn.className = `btn btn-sm hub-confirm-ok ${danger ? "btn-danger is-solid-danger" : "btn-primary"}`;
    okBtn.textContent = String(confirmLabel || (alertOnly ? "知道了" : "确定"));
    actions.appendChild(okBtn);

    dialog.append(head, bodyEl, actions);
    backdrop.appendChild(dialog);
    document.body.appendChild(backdrop);
    if (typeof backdrop.showModal === "function") backdrop.showModal();

    let settled = false;
    const focusables = cancelBtn ? [cancelBtn, okBtn] : [okBtn];

    const finish = (confirmed) => {
      if (settled) return;
      settled = true;
      backdrop.removeEventListener("keydown", onKeyDown, true);
      if (backdrop.open && typeof backdrop.close === "function") backdrop.close();
      backdrop.remove();
      if (previousFocus && document.contains(previousFocus)) {
        previousFocus.focus({ preventScroll: true });
      }
      resolve(alertOnly ? undefined : Boolean(confirmed));
    };

    backdrop.addEventListener("cancel", (e) => {
      e.preventDefault();
      e.stopPropagation();
      finish(false);
    });

    const onKeyDown = (e) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        finish(false);
        return;
      }
      if (e.key === "Tab") {
        e.preventDefault();
        const idx = focusables.indexOf(document.activeElement);
        const step = e.shiftKey ? -1 : 1;
        const next = idx === -1 ? 0 : (idx + step + focusables.length) % focusables.length;
        focusables[next].focus({ preventScroll: true });
        return;
      }
      if (e.key === "Enter" && !e.isComposing) {
        if (document.activeElement === cancelBtn || document.activeElement === okBtn) {
          return;
        }
        e.preventDefault();
        e.stopPropagation();
        finish(true);
      }
    };

    cancelBtn?.addEventListener("click", () => finish(false));
    okBtn.addEventListener("click", () => finish(true));
    backdrop.addEventListener("click", (e) => {
      if (e.target === backdrop) finish(false);
    });
    // Scope keyboard handling to the dialog receiving focus. Covered dialogs
    // must not react to events intended for the topmost modal.
    backdrop.addEventListener("keydown", onKeyDown, true);

    const initialFocus = danger && cancelBtn ? cancelBtn : okBtn;
    initialFocus.focus({ preventScroll: true });
  });
}

export function showConfirmDialog({
  title = "确认操作",
  message = "",
  confirmLabel = "确定",
  cancelLabel = "取消",
  danger = false,
} = {}) {
  return openAppDialog({ title, message, confirmLabel, cancelLabel, danger, alertOnly: false });
}

export function showAlertDialog({
  title = "提示",
  message = "",
  okLabel = "知道了",
} = {}) {
  return openAppDialog({ title, message, confirmLabel: okLabel, danger: false, alertOnly: true });
}

export async function copyTextToClipboard(text) {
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

const copyBtnFeedback = new WeakMap();

export async function copyWithButtonFeedback(btn, text, renderIcon) {
  if (!btn) return false;
  const state = copyBtnFeedback.get(btn) || { title: btn.title || "复制" };
  copyBtnFeedback.set(btn, state);
  const ok = await copyTextToClipboard(text);
  if (!btn.isConnected) return ok;
  clearTimeout(state.timer);
  const status = ok ? "done" : "failed";
  btn.dataset.feedback = status;
  btn.title = ok ? "已复制" : "复制失败";
  btn.setAttribute("aria-label", btn.title);
  if (typeof renderIcon === "function") btn.innerHTML = renderIcon(status);
  state.timer = setTimeout(() => {
    delete btn.dataset.feedback;
    btn.title = state.title;
    btn.setAttribute("aria-label", btn.title);
    if (typeof renderIcon === "function") btn.innerHTML = renderIcon("copy");
  }, 1400);
  return ok;
}
