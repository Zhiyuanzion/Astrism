// Strict sandboxed iframe renderer and postMessage bridge for Iris Boost tier.
// Security invariants:
//   - iframe sandbox="allow-scripts" ONLY (NO allow-same-origin, NO allow-top-navigation, NO allow-popups)
//   - strict CSP meta tag: default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:;
//   - per-iframe unique nonce token + event.source identity verification on every postMessage.

export const BOOST_CSP =
  "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:;";
export const BOOST_MIN_HEIGHT = 120;
export const BOOST_MAX_HEIGHT = 720;
export const BOOST_DEFAULT_HEIGHT = 280;
export const BOOST_MAX_STATE_BYTES = 64 * 1024;
export const BOOST_CHANNEL = "iris-boost";

const THEME_VAR_NAMES = [
  "--ink",
  "--ink-soft",
  "--ink-muted",
  "--surface-panel",
  "--surface-paper",
  "--surface-subtle",
  "--surface-hover",
  "--surface-input",
  "--line",
  "--line-strong",
  "--blue",
  "--blue-soft",
  "--success",
  "--success-soft",
  "--gold",
  "--gold-soft",
  "--danger",
  "--danger-soft",
  "--font-sans",
  "--font-mono",
  "--radius-sm",
  "--radius-md",
];

function escapeAttr(value) {
  return String(value ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

function escapeJsonForScript(value) {
  return JSON.stringify(value)
    .replace(/</g, "\\u003c")
    .replace(/>/g, "\\u003e")
    .replace(/&/g, "\\u0026")
    .replace(/\u2028/g, "\\u2028")
    .replace(/\u2029/g, "\\u2029");
}

function sanitizeCssValue(raw) {
  return String(raw ?? "")
    .replace(/[<>;{}]/g, "")
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .trim()
    .slice(0, 200);
}

export function clampBoostHeight(value, fallback = BOOST_DEFAULT_HEIGHT) {
  const n = Number(value);
  if (!Number.isFinite(n)) return fallback;
  return Math.max(BOOST_MIN_HEIGHT, Math.min(BOOST_MAX_HEIGHT, Math.round(n)));
}

export function createBoostNonce() {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID().replace(/-/g, "");
  }
  if (typeof crypto !== "undefined" && typeof crypto.getRandomValues === "function") {
    const bytes = new Uint8Array(16);
    crypto.getRandomValues(bytes);
    return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
  }
  return `${Date.now().toString(36)}${Math.random().toString(36).slice(2, 12)}`;
}

export function readHostTheme() {
  const vars = {};
  let isDark = false;
  if (typeof window === "undefined" || typeof document === "undefined") {
    return { isDark, vars };
  }
  const root = document.documentElement;
  const themeAttr = String(root.getAttribute("data-theme") || root.dataset?.theme || "").toLowerCase();
  if (themeAttr.includes("dark") || root.classList.contains("dark")) {
    isDark = true;
  } else if (themeAttr.includes("light")) {
    isDark = false;
  } else if (typeof window.matchMedia === "function") {
    isDark = window.matchMedia("(prefers-color-scheme: dark)").matches;
  }
  try {
    const cs = window.getComputedStyle(root);
    for (const name of THEME_VAR_NAMES) {
      const val = sanitizeCssValue(cs.getPropertyValue(name));
      if (val) vars[name] = val;
    }
  } catch {
    // Headless environments may not implement getComputedStyle fully.
  }
  return { isDark, vars };
}

function buildThemeCss(theme) {
  const lines = [];
  const vars = theme?.vars || {};
  for (const name of THEME_VAR_NAMES) {
    if (vars[name]) lines.push(`  ${name}: ${sanitizeCssValue(vars[name])};`);
  }
  const fallback = theme?.isDark
    ? [
        "  --iris-bg: var(--surface-paper, #1b1d24);",
        "  --iris-bg-subtle: var(--surface-subtle, #23262f);",
        "  --iris-fg: var(--ink, #e8eaed);",
        "  --iris-fg-soft: var(--ink-soft, #c6cad3);",
        "  --iris-fg-muted: var(--ink-muted, #9298a6);",
        "  --iris-border: var(--line, rgba(255,255,255,0.12));",
        "  --iris-accent: var(--blue, #6ea8fe);",
        "  --iris-accent-soft: var(--blue-soft, rgba(110,168,254,0.16));",
        "  color-scheme: dark;",
      ]
    : [
        "  --iris-bg: var(--surface-paper, #ffffff);",
        "  --iris-bg-subtle: var(--surface-subtle, #f6f7f9);",
        "  --iris-fg: var(--ink, #1c1f26);",
        "  --iris-fg-soft: var(--ink-soft, #3f4654);",
        "  --iris-fg-muted: var(--ink-muted, #697282);",
        "  --iris-border: var(--line, rgba(28,31,38,0.12));",
        "  --iris-accent: var(--blue, #2b6be6);",
        "  --iris-accent-soft: var(--blue-soft, rgba(43,107,230,0.12));",
        "  color-scheme: light;",
      ];
  return `:root {\n${lines.join("\n")}\n${fallback.join("\n")}\n}`;
}

export function buildBoostSrcdoc({ html = "", title = "", nonce = "", theme = null } = {}) {
  const safeNonce = String(nonce || createBoostNonce());
  const safeTitle = escapeAttr(title || "Iris Boost");
  const effectiveTheme = theme || readHostTheme();
  const themeCss = buildThemeCss(effectiveTheme);
  const initialThemeJson = escapeJsonForScript(effectiveTheme);
  const nonceJson = escapeJsonForScript(safeNonce);
  const channelJson = escapeJsonForScript(BOOST_CHANNEL);

  // Strip any raw <meta http-equiv="Content-Security-Policy"> injected by model so ours wins.
  const cleanedHtml = String(html ?? "").replace(
    /<meta\b[^>]*http-equiv\s*=\s*["']?content-security-policy["']?[^>]*>/gi,
    "",
  );

  const preambleScript = `<script>
(function () {
  var CHANNEL = ${channelJson};
  var NONCE = ${nonceJson};
  var MIN_H = ${BOOST_MIN_HEIGHT};
  var MAX_H = ${BOOST_MAX_HEIGHT};
  var stateCache = null;
  var stateListeners = [];
  var themeListeners = [];
  var pendingLoads = Object.create(null);
  var reqSeq = 0;

  function applyTheme(t) {
    if (!t || typeof t !== "object") return;
    var root = document.documentElement;
    if (t.vars && typeof t.vars === "object") {
      Object.keys(t.vars).forEach(function (k) {
        if (/^--[a-z0-9-]+$/i.test(k)) root.style.setProperty(k, String(t.vars[k]));
      });
    }
    root.dataset.theme = t.isDark ? "dark" : "light";
    root.style.colorScheme = t.isDark ? "dark" : "light";
    bridge.theme = t;
    themeListeners.slice().forEach(function (cb) {
      try { cb(t); } catch (_) {}
    });
  }

  function post(type, extra) {
    var msg = Object.assign({ channel: CHANNEL, nonce: NONCE, type: type }, extra || {});
    try { window.parent.postMessage(msg, "*"); } catch (_) {}
  }

  function measureHeight() {
    var doc = document.documentElement;
    var body = document.body;
    var h = Math.max(
      body ? body.scrollHeight : 0,
      body ? body.offsetHeight : 0,
      doc ? doc.scrollHeight : 0
    );
    return Math.max(MIN_H, Math.min(MAX_H, Math.ceil(h || 0)));
  }

  var rafPending = false;
  function scheduleResize(explicit) {
    if (typeof explicit === "number" && isFinite(explicit)) {
      post("iris:resize", { height: Math.max(MIN_H, Math.min(MAX_H, Math.ceil(explicit))) });
      return;
    }
    if (rafPending) return;
    rafPending = true;
    (window.requestAnimationFrame || function (fn) { return setTimeout(fn, 16); })(function () {
      rafPending = false;
      post("iris:resize", { height: measureHeight() });
    });
  }

  var bridge = {
    theme: ${initialThemeJson},
    get state() { return stateCache; },
    onTheme: function (cb) {
      if (typeof cb === "function") {
        themeListeners.push(cb);
        try { cb(bridge.theme); } catch (_) {}
      }
      return function () {
        var i = themeListeners.indexOf(cb);
        if (i >= 0) themeListeners.splice(i, 1);
      };
    },
    onState: function (cb) {
      if (typeof cb === "function") {
        stateListeners.push(cb);
        if (stateCache !== null) {
          try { cb(stateCache); } catch (_) {}
        }
      }
      return function () {
        var i = stateListeners.indexOf(cb);
        if (i >= 0) stateListeners.splice(i, 1);
      };
    },
    saveState: function (state) {
      stateCache = state;
      post("iris:state:save", { state: state });
    },
    loadState: function () {
      return new Promise(function (resolve) {
        var id = String(++reqSeq);
        var timer = setTimeout(function () {
          delete pendingLoads[id];
          resolve(stateCache);
        }, 1200);
        pendingLoads[id] = function (val) {
          clearTimeout(timer);
          resolve(val);
        };
        post("iris:state:load", { requestId: id });
      });
    },
    sendAction: function (action, payload) {
      post("iris:action", {
        action: String(action || "custom"),
        payload: payload === undefined ? null : payload
      });
    },
    resize: function (height) {
      scheduleResize(height);
    }
  };

  window.addEventListener("message", function (ev) {
    if (ev.source !== window.parent) return;
    var data = ev.data;
    if (!data || data.channel !== CHANNEL || data.nonce !== NONCE) return;
    if (data.type === "iris:theme") {
      applyTheme(data.theme);
    } else if (data.type === "iris:state:load") {
      stateCache = data.state === undefined ? null : data.state;
      if (data.requestId && pendingLoads[data.requestId]) {
        var fn = pendingLoads[data.requestId];
        delete pendingLoads[data.requestId];
        fn(stateCache);
      }
      stateListeners.slice().forEach(function (cb) {
        try { cb(stateCache); } catch (_) {}
      });
    }
  });

  Object.defineProperty(window, "IrisBridge", {
    value: Object.freeze(bridge),
    writable: false,
    configurable: false
  });

  function boot() {
    applyTheme(bridge.theme);
    post("iris:ready");
    scheduleResize();
    if (typeof ResizeObserver === "function" && document.body) {
      var ro = new ResizeObserver(function () { scheduleResize(); });
      ro.observe(document.body);
    }
    if (typeof MutationObserver === "function" && document.body) {
      var mo = new MutationObserver(function () { scheduleResize(); });
      mo.observe(document.body, { childList: true, subtree: true, attributes: true });
    }
  }
  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", boot, { once: true });
  } else {
    boot();
  }
  window.addEventListener("load", function () { scheduleResize(); }, { once: true });
})();
</script>`;

  return `<!doctype html>
<html lang="zh-CN" data-theme="${effectiveTheme?.isDark ? "dark" : "light"}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="${BOOST_CSP}">
<title>${safeTitle}</title>
<style>
${themeCss}
*, *::before, *::after { box-sizing: border-box; }
html, body {
  margin: 0;
  padding: 0;
  background: transparent;
  color: var(--iris-fg);
  font-family: var(--font-sans, system-ui, -apple-system, "Segoe UI", sans-serif);
  font-size: 13px;
  line-height: 1.5;
}
body {
  padding: 12px 14px;
  overflow-x: auto;
}
button, input, select, textarea { font: inherit; color: inherit; }
</style>
${preambleScript}
</head>
<body>
${cleanedHtml}
</body>
</html>`;
}

export function renderBoostHtml(html, options = {}) {
  const tier = String(options.tier ?? "boost").toLowerCase();
  const title = String(options.title ?? "").trim() || "Iris Boost 交互界面";
  const widgetId = String(options.widgetId ?? "").trim();
  const sessionId = String(options.sessionId ?? "").trim();
  const height = clampBoostHeight(options.height, BOOST_DEFAULT_HEIGHT);
  const rawHtml = String(html ?? "");

  if (tier !== "boost") {
    return `<section class="iris-boost-card iris-boost-fallback" data-iris-boost-fallback="true" data-iris-widget-id="${escapeAttr(widgetId)}" data-iris-session-id="${escapeAttr(sessionId)}" data-iris-boost-title="${escapeAttr(title)}">
      <header class="iris-boost-head">
        <div class="iris-boost-title-wrap">
          <span class="iris-boost-badge is-locked">Boost</span>
          <strong class="iris-boost-title">${escapeAttr(title)}</strong>
        </div>
        <button type="button" class="iris-btn is-tone-violet iris-boost-switch-btn" data-iris-switch-boost="boost">切换到 Boost 档并渲染</button>
      </header>
      <p class="iris-boost-fallback-note">此组件包含自定义交互 HTML/CSS/JS，将在无同源严格 CSP 沙箱 iframe 中运行。当前档位为 <code>${escapeAttr(tier)}</code>，切换至 <strong>Boost</strong> 档即可安全渲染。</p>
    </section>`;
  }

  const nonce = options.nonce || createBoostNonce();
  const srcdoc = buildBoostSrcdoc({
    html: rawHtml,
    title,
    nonce,
    theme: options.theme,
  });
  const frameUrl = globalThis.__TAURI__ && new URL("./iris_frame.html", import.meta.url).href
    .replace(/^astrism-plugin:/, "astrism-frame:")
    .replace(/^(https?:\/\/)astrism-plugin\.localhost\//, "$1astrism-frame.localhost/");
  const source = frameUrl
    ? `src="${escapeAttr(frameUrl)}#${escapeAttr(nonce)}" data-iris-document="${escapeAttr(srcdoc)}"`
    : `srcdoc="${escapeAttr(srcdoc)}"`;

  return `<section class="iris-boost-card iris-boost-shell" data-iris-boost-shell="true" data-iris-boost-nonce="${escapeAttr(nonce)}" data-iris-widget-id="${escapeAttr(widgetId)}" data-iris-session-id="${escapeAttr(sessionId)}" data-iris-boost-title="${escapeAttr(title)}">
    <header class="iris-boost-head">
      <div class="iris-boost-title-wrap">
        <span class="iris-boost-badge">Boost 沙箱</span>
        <strong class="iris-boost-title">${escapeAttr(title)}</strong>
      </div>
      <div class="iris-boost-head-actions">
        <span class="iris-boost-status" role="status" aria-live="polite" hidden></span>
        <button type="button" class="iris-boost-auto" hidden>自动尺寸</button>
        <button type="button" class="iris-boost-icon-btn" data-iris-boost-reload title="重载沙箱组件" aria-label="重载沙箱组件">↻</button>
      </div>
    </header>
    <div class="iris-boost-frame-wrap">
      <iframe
        class="iris-boost-frame"
        title="${escapeAttr(title)}"
        sandbox="allow-scripts"
        referrerpolicy="no-referrer"
        style="height:${height}px"
        ${source}
      ></iframe>
    </div>
    <button type="button" class="iris-boost-grip" aria-label="调整组件大小" title="拖动或用方向键调整大小，双击恢复自动尺寸"></button>
  </section>`;
}

function bindSize(shell, frame, session, widget, signal) {
  const grip = shell.querySelector(".iris-boost-grip");
  const reset = shell.querySelector(".iris-boost-auto");
  if (!frame || !grip || !reset) return;
  const card = shell.closest(".iris-artifact") || shell;
  const key = session && widget && "astrism.iris.size.v1:" + JSON.stringify([session, widget]);
  let drag, size;
  function apply(width, height) {
    if (!Number.isFinite(width) || !Number.isFinite(height)) return;
    size = { width: Math.max(240, Math.round(width)), height: Math.max(BOOST_MIN_HEIGHT, Math.round(height)) };
    card.style.setProperty("--iris-card-width", size.width + "px");
    shell.style.setProperty("--iris-frame-height", size.height + "px");
    reset.hidden = false;
  }
  function save() {
    if (!key) return;
    try {
      if (size) localStorage.setItem(key, JSON.stringify(size));
      else localStorage.removeItem(key);
    } catch { /* Sizing also works without storage. */ }
  }
  function auto() {
    size = null;
    card.style.removeProperty("--iris-card-width");
    shell.style.removeProperty("--iris-frame-height");
    reset.hidden = true;
    save();
  }
  try {
    const saved = key && JSON.parse(localStorage.getItem(key));
    if (saved) apply(saved.width, saved.height);
  } catch { /* Ignore invalid saved dimensions. */ }
  const dimensions = () => ({
    width: card.offsetWidth, height: frame.offsetHeight,
    max: card.parentElement.clientWidth,
  });
  grip.addEventListener("pointerdown", event => {
    if (event.button !== 0 || drag) return;
    grip.setPointerCapture(event.pointerId);
    drag = { ...dimensions(), x: event.clientX, y: event.clientY, id: event.pointerId };
  }, { signal });
  grip.addEventListener("pointermove", event => {
    if (drag?.id !== event.pointerId) return;
    apply(Math.min(drag.max, drag.width + event.clientX - drag.x), drag.height + event.clientY - drag.y);
  }, { signal });
  grip.addEventListener("lostpointercapture", () => { drag = null; save(); }, { signal });
  grip.addEventListener("keydown", event => {
    const step = event.shiftKey ? 50 : 10;
    const delta = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] }[event.key];
    if (!delta) return;
    event.preventDefault();
    const { width, height, max } = dimensions();
    apply(Math.min(max, width + delta[0]), height + delta[1]);
    save();
  }, { signal });
  grip.addEventListener("dblclick", auto, { signal });
  reset.addEventListener("click", auto, { signal });
}

const hydratedBoosts = new WeakMap();

export function hydrateBoostShell(shellEl, options = {}) {
  if (!shellEl || typeof shellEl.querySelector !== "function") return () => {};
  const existing = hydratedBoosts.get(shellEl);
  if (existing) return existing;

  const controller = new AbortController();
  const { signal } = controller;
  let statusTimer = 0;

  const nonce = shellEl.getAttribute("data-iris-boost-nonce") || "";
  const iframe = shellEl.querySelector("iframe.iris-boost-frame");
  const statusEl = shellEl.querySelector(".iris-boost-status");
  const widgetId = options.widgetId || shellEl.getAttribute("data-iris-widget-id") || "";
  const sessionId = options.sessionId || shellEl.getAttribute("data-iris-session-id") || "";
  bindSize(shellEl, iframe, sessionId, widgetId, signal);

  const loadState = () => {
    if (typeof options.loadState === "function") return options.loadState(sessionId, widgetId);
    return null;
  };
  const saveState = (next) => {
    if (typeof options.saveState !== "function") return;
    try {
      const serialized = JSON.stringify(next);
      if (serialized && serialized.length <= BOOST_MAX_STATE_BYTES) {
        options.saveState(sessionId, widgetId, next);
      }
    } catch {
      // Ignore non-serializable payloads from untrusted iframe code.
    }
  };

  const showStatus = (message, isError = false) => {
    if (!statusEl) return;
    statusEl.hidden = !message;
    statusEl.textContent = message || "";
    statusEl.classList.toggle("is-error", isError);
    clearTimeout(statusTimer);
    if (message) {
      statusTimer = setTimeout(() => {
        if (!signal.aborted && statusEl.isConnected) statusEl.hidden = true;
      }, 3000);
    }
  };

  const postToFrame = (type, extra = {}) => {
    if (!iframe?.contentWindow) return;
    try {
      iframe.contentWindow.postMessage({ channel: BOOST_CHANNEL, nonce, type, ...extra }, "*");
    } catch {
      // Frame may already be detached.
    }
  };

  const pushTheme = () => {
    const theme = typeof options.getTheme === "function" ? options.getTheme() : readHostTheme();
    postToFrame("iris:theme", { theme });
  };

  let awaitingDocument = iframe?.hasAttribute("data-iris-document");
  const onMessage = (event) => {
    if (!iframe || event.source !== iframe.contentWindow) return;
    const data = event.data;
    if (!data || typeof data !== "object" || data.channel !== BOOST_CHANNEL || data.nonce !== nonce) {
      return;
    }

    switch (data.type) {
      case "iris:bootstrap":
        if (awaitingDocument && event.origin === "null" && event.ports[0]) {
          awaitingDocument = false;
          event.ports[0].postMessage(iframe.dataset.irisDocument);
          event.ports[0].close();
        }
        break;
      case "iris:ready":
        pushTheme();
        postToFrame("iris:state:load", { state: loadState() });
        break;
      case "iris:state:load":
        postToFrame("iris:state:load", {
          requestId: data.requestId,
          state: loadState(),
        });
        break;
      case "iris:state:save":
        saveState(data.state);
        showStatus("状态已保存");
        break;
      case "iris:resize": {
        const nextH = clampBoostHeight(data.height, BOOST_DEFAULT_HEIGHT);
        if (iframe.style.height !== `${nextH}px`) iframe.style.height = `${nextH}px`;
        break;
      }
      case "iris:action": {
        const actionName = String(data.action || "custom").slice(0, 80);
        if (typeof options.onAction === "function") {
          options.onAction(
            {
              source: "boost",
              action: actionName,
              payload: data.payload ?? null,
              widgetId,
              sessionId,
              message: `Boost 动作：${actionName}`,
            },
            data.payload ?? null,
            shellEl,
          );
        }
        showStatus(`已触发 ${actionName}`);
        break;
      }
      default:
        break;
    }
  };

  const onReload = (event) => {
    const btn = event.target?.closest?.("[data-iris-boost-reload]");
    if (!btn || !shellEl.contains(btn) || !iframe) return;
    if (iframe.hasAttribute("data-iris-document")) {
      awaitingDocument = true;
      // A same-URL assignment with a fragment can be a hash navigation only.
      const url = new URL(iframe.src);
      url.searchParams.set("reload", createBoostNonce());
      iframe.src = url.href;
    } else {
      iframe.srcdoc = iframe.srcdoc;
    }
    showStatus("已重载沙箱");
  };

  if (typeof window !== "undefined") {
    window.addEventListener("message", onMessage, { signal });
  }
  shellEl.addEventListener("click", onReload, { signal });

  let themeObserver = null;
  if (typeof MutationObserver === "function" && typeof document !== "undefined" && document.documentElement) {
    themeObserver = new MutationObserver(() => pushTheme());
    themeObserver.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["data-theme", "class", "style"],
    });
  }

  const dispose = () => {
    if (signal.aborted) return;
    clearTimeout(statusTimer);
    themeObserver?.disconnect();
    controller.abort();
    hydratedBoosts.delete(shellEl);
    shellEl.removeAttribute("data-iris-hydrated");
    if (options.signal) options.signal.removeEventListener("abort", dispose);
  };

  if (options.signal) {
    if (options.signal.aborted) {
      dispose();
      return dispose;
    }
    options.signal.addEventListener("abort", dispose, { once: true });
  }

  shellEl.setAttribute("data-iris-hydrated", "true");
  hydratedBoosts.set(shellEl, dispose);
  return dispose;
}

export function hydrateBoostFallback(el, options = {}) {
  if (!el || typeof el.addEventListener !== "function") return () => {};
  const existing = hydratedBoosts.get(el);
  if (existing) return existing;

  const controller = new AbortController();
  const { signal } = controller;

  const onClick = (event) => {
    const btn = event.target?.closest?.("[data-iris-switch-boost]");
    if (!btn || !el.contains(btn)) return;
    if (typeof options.onSwitchTier === "function") {
      options.onSwitchTier("boost", el);
    }
  };

  el.addEventListener("click", onClick, { signal });

  const dispose = () => {
    if (signal.aborted) return;
    controller.abort();
    hydratedBoosts.delete(el);
    if (options.signal) options.signal.removeEventListener("abort", dispose);
  };

  if (options.signal) {
    if (options.signal.aborted) {
      dispose();
      return dispose;
    }
    options.signal.addEventListener("abort", dispose, { once: true });
  }

  hydratedBoosts.set(el, dispose);
  return dispose;
}
