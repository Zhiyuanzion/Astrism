// A widget keeps the same rendering root while expanded. Only an explicitly
// applied source edit replaces its preview; the Agent transcript is untouched.
import { escapeHtml } from "./compiler.js";

const SOURCE_PREFIX = "astrism.iris.source.v1";
const hydrated = new WeakMap();
const labels = { markup: "UI Markup", json: "UI Spec · JSON", html: "HTML · CSS · JS" };
const icons = {
  edit: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><path d="m5 4-4 4 4 4m6-8 4 4-4 4M9.4 2.5 6.6 13.5"/></svg>',
  expand: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><path d="M6 2H2v4m8-4h4v4M2 10v4h4m8-4v4h-4"/></svg>',
  collapse: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><path d="M2 6h4V2m8 4h-4V2M6 14v-4H2m8 4v-4h4"/></svg>',
};

export function renderArtifact(body, source, meta) {
  const data = escapeHtml(JSON.stringify({ ...meta, source }));
  const title = meta.title || "Iris " + meta.tier[0].toUpperCase() + meta.tier.slice(1);
  return `<dialog role="group" class="iris-artifact" aria-label="${escapeHtml(title)}" data-iris-artifact="${data}">
    <header class="iris-artifact-bar">
      <strong class="iris-artifact-title">${escapeHtml(title)}</strong>
      <span class="iris-artifact-modified" hidden>本地修改</span>
      <button type="button" class="msg-action-btn iris-artifact-tool" data-artifact-edit aria-label="编辑源代码" title="编辑源代码" aria-pressed="false">${icons.edit}</button>
      <button type="button" class="msg-action-btn iris-artifact-tool" data-artifact-expand aria-label="展开预览" title="展开预览">${icons.expand}</button>
    </header>
    <div class="iris-artifact-layout">
      <div class="iris-artifact-source" hidden>
        <div class="iris-artifact-source-head"><strong>${escapeHtml(labels[meta.format] || "源代码")}</strong>
          <button type="button" class="btn btn-sm" data-artifact-reset>恢复原版</button>
          <button type="button" class="btn btn-sm btn-primary" data-artifact-run>预览</button>
        </div>
        <textarea spellcheck="false" aria-label="Iris 源代码"></textarea>
        <p class="iris-artifact-status" role="status" aria-live="polite"></p>
      </div>
      <div class="iris-artifact-preview">${body}</div>
    </div>
  </dialog>`;
}

function sourceKey(meta) {
  if (!meta.sessionId || !meta.widgetId) return "";
  return SOURCE_PREFIX + ":" + JSON.stringify([meta.sessionId, meta.widgetId, meta.format]);
}

function readSource(meta) {
  const key = sourceKey(meta);
  if (!key) return meta.source;
  try {
    const saved = JSON.parse(localStorage.getItem(key) || "null");
    // A regenerated widget with changed source must not inherit an old edit.
    return saved?.original === meta.source && typeof saved.edited === "string" ? saved.edited : meta.source;
  } catch {
    return meta.source;
  }
}

function saveSource(meta, source) {
  const key = sourceKey(meta);
  if (!key) return false;
  try {
    if (source === meta.source) localStorage.removeItem(key);
    else localStorage.setItem(key, JSON.stringify({ original: meta.source, edited: source }));
    return true;
  } catch {
    return false;
  }
}

export function hydrateArtifact(el, options, renderPreview, hydratePreview) {
  if (hydrated.has(el)) return hydrated.get(el);
  const meta = JSON.parse(el.getAttribute("data-iris-artifact") || "{}");
  meta.sessionId ||= options.sessionId || "";
  meta.widgetId ||= options.widgetId || "";
  const controller = new AbortController();
  const { signal } = controller;
  const preview = el.querySelector(".iris-artifact-preview");
  const sourcePane = el.querySelector(".iris-artifact-source");
  const textarea = sourcePane.querySelector("textarea");
  const status = sourcePane.querySelector(".iris-artifact-status");
  const edit = el.querySelector("[data-artifact-edit]");
  const expand = el.querySelector("[data-artifact-expand]");
  const reset = el.querySelector("[data-artifact-reset]");
  const run = el.querySelector("[data-artifact-run]");
  const modified = el.querySelector(".iris-artifact-modified");
  const localState = {};
  let current = readSource(meta);
  let releasePreview = () => {};
  let expanded = false;

  const mount = (html) => {
    releasePreview();
    if (html !== undefined) preview.innerHTML = html;
    releasePreview = hydratePreview(preview, { ...options, ...meta, signal, localState });
  };

  const sync = () => {
    modified.hidden = current === meta.source;
    reset.disabled = current === meta.source && textarea.value === meta.source;
    run.disabled = current === textarea.value;
  };
  textarea.value = current;
  if (current !== meta.source) {
    try { mount(renderPreview(current, meta)); }
    catch { current = meta.source; textarea.value = current; mount(); }
  } else mount();
  sync();

  function apply(next) {
    try {
      // Preserve the existing renderer and sandbox policy. An invalid JSON
      // draft leaves the currently running preview and saved source intact.
      if (meta.format === "json") JSON.parse(next);
      const html = renderPreview(next, meta);
      mount(html);
      current = next;
      textarea.value = current;
      const saved = saveSource(meta, current);
      status.textContent = current === meta.source ? "已恢复原版" :
        saved ? "已保存" : "仅本次预览";
      status.classList.remove("is-error");
    } catch (error) {
      status.textContent = String(error?.message || error);
      status.classList.add("is-error");
    }
    sync();
  }

  function setExpanded(next) {
    if (expanded === next || signal.aborted) return;
    if (next && !el.isConnected) return;
    expanded = next;
    // The inline dialog is rendered via CSS, but is not an open dialog.
    // Only expansion enters the native modal top layer and focus trap.
    // Neither transition moves the preview DOM or remounts its iframe.
    if (next) {
      el.setAttribute("role", "dialog");
      el.classList.add("panel-file-view", "is-expanded");
      el.showModal();
    } else {
      el.close();
      el.setAttribute("role", "group");
      el.classList.remove("panel-file-view", "is-expanded");
    }
    expand.innerHTML = next ? icons.collapse : icons.expand;
    expand.title = next ? "收起预览" : "展开预览";
    expand.setAttribute("aria-label", expand.title);
    expand.focus({ preventScroll: true });
  }

  edit.addEventListener("click", () => {
    const opening = sourcePane.hidden;
    sourcePane.hidden = !opening;
    el.classList.toggle("is-editing", opening);
    edit.setAttribute("aria-pressed", String(opening));
    if (opening) {
      setExpanded(true);
      textarea.focus();
    }
  }, { signal });
  expand.addEventListener("click", () => setExpanded(!expanded), { signal });
  el.addEventListener("cancel", event => {
    event.preventDefault();
    event.stopPropagation();
    setExpanded(false);
  }, { signal });
  textarea.addEventListener("input", sync, { signal });
  run.addEventListener("click", () => apply(textarea.value), { signal });
  reset.addEventListener("click", () => apply(meta.source), { signal });

  const dispose = () => {
    if (signal.aborted) return;
    if (expanded && el.open) el.close();
    el.classList.remove("panel-file-view", "is-expanded");
    el.setAttribute("role", "group");
    expand.innerHTML = icons.expand;
    expand.title = "展开预览";
    expand.setAttribute("aria-label", expand.title);
    releasePreview();
    controller.abort();
    hydrated.delete(el);
    options.signal?.removeEventListener("abort", dispose);
  };
  hydrated.set(el, dispose);
  if (options.signal?.aborted) dispose();
  else options.signal?.addEventListener("abort", dispose, { once: true });
  return dispose;
}
