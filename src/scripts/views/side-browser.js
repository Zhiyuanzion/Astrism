import { api } from "../api.js";
import { appendFileActions, releaseFilePreview, renderFileContent } from "./file-preview.js";

const WIDTH_KEY = "astrism.sideBrowserWidth";
const MIN_WIDTH = 280;
const MIN_MAIN = 280;
const NEW_TAB_ID = "__newtab__";

const EXT_TONE = {
  js: "js", mjs: "js", cjs: "js", jsx: "js",
  ts: "ts", tsx: "ts",
  md: "md", markdown: "md", mdx: "md",
  json: "json", yaml: "json", yml: "json", toml: "json",
  css: "css", scss: "css", less: "css",
  html: "html", htm: "html", xml: "html", svg: "html",
  py: "py", rs: "rs", go: "go",
  pdf: "pdf",
  png: "img", jpg: "img", jpeg: "img", gif: "img", webp: "img", bmp: "img", ico: "img", avif: "img",
  docx: "doc", docm: "doc", xlsx: "sheet", xlsm: "sheet", pptx: "ppt", pptm: "ppt",
};

let activeSideBrowser = null;

export function getActiveSideBrowser() {
  return activeSideBrowser;
}

function el(tag, cls, text) {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (text != null) node.textContent = text;
  return node;
}

function fileExt(name) {
  const base = String(name || "").split(/[\\/]/).pop() || "";
  const idx = base.lastIndexOf(".");
  return idx > 0 ? base.slice(idx + 1).toLowerCase() : "";
}

function fileBadgeHtml(name) {
  const ext = fileExt(name);
  const tone = EXT_TONE[ext] || "file";
  const label = (ext || "TXT").slice(0, 4).toUpperCase();
  return `<span class="sb-file-badge is-${tone}" aria-hidden="true">${label}</span>`;
}

function builtinMeta(node) {
  if (!node) return null;
  switch (node.id) {
    case "galaxia-panel":
      return {
        id: "panel:galaxia",
        kind: "galaxia",
        title: "Galaxia",
        iconHtml: `<span class="sb-tab-glyph is-galaxia" aria-hidden="true"><svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M12 2v3M12 19v3M4.9 4.9l2.1 2.1M17 17l2.1 2.1M2 12h3M19 12h3M4.9 19.1 7 17M17 7l2.1-2.1"/></svg></span>`,
        close: () => {
          const btn = node.querySelector("[data-galaxia-close]");
          if (btn) btn.click();
          else node.hidden = true;
        },
      };
    case "lumen-panel":
      return {
        id: "panel:lumen",
        kind: "lumen",
        title: "Lumen",
        iconHtml: `<span class="sb-tab-glyph is-lumen" aria-hidden="true"><svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="8"/><path d="m14.8 9.2-1.8 4.4-4.4 1.8 1.8-4.4Z"/></svg></span>`,
        close: () => {
          const btn = node.querySelector("[data-lumen-close]");
          if (btn) btn.click();
          else node.remove();
        },
      };
    case "herdr-sidechat":
      return {
        id: "panel:sidechat",
        kind: "sidechat",
        title: "旁聊",
        iconHtml: `<span class="sb-tab-glyph is-sidechat" aria-hidden="true"><svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><path d="M4 4h16v12H9l-5 4z"/><path d="M8 8h8M8 11h5"/></svg></span>`,
        close: () => {
          const btn = node.querySelector("[data-sidechat-close]");
          if (btn) btn.click();
          else node.hidden = true;
        },
      };
    case "dev-browser-panel":
      return {
        id: "panel:devbrowser",
        kind: "devbrowser",
        title: "开发浏览器",
        iconHtml: `<span class="sb-tab-glyph is-devbrowser" aria-hidden="true"><svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3a14 14 0 0 1 0 18M12 3a14 14 0 0 0 0 18"/></svg></span>`,
        close: () => {
          const btn = node.querySelector("[data-browser-close]");
          if (btn) btn.click();
          else node.hidden = true;
        },
      };
    case "project-files-dock":
      return {
        id: "panel:files",
        kind: "files",
        title: "文件",
        iconHtml: `<span class="sb-tab-glyph is-files" aria-hidden="true"><svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><path d="M3 6a2 2 0 0 1 2-2h5l2 3h7a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z"/></svg></span>`,
        close: () => {
          const btn = node.querySelector("[data-close]");
          if (btn) btn.click();
          else node.remove();
        },
      };
    case "code-preview-panel":
      return {
        id: "panel:code-preview",
        kind: "code-preview",
        title: "源码预览",
        iconHtml: fileBadgeHtml("txt"),
        close: () => {
          const btn = node.querySelector("[data-close]");
          if (btn) btn.click();
          else node.remove();
        },
      };
    case "project-git-review":
      return {
        id: "panel:git",
        kind: "git",
        title: "Git",
        iconHtml: `<span class="sb-tab-glyph is-git" aria-hidden="true"><svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><circle cx="6" cy="6" r="2.5"/><circle cx="18" cy="18" r="2.5"/><path d="M13 6h3a2 2 0 0 1 2 2v7.5M6 8.5V18"/></svg></span>`,
        close: () => {
          const btn = node.querySelector("[data-close]");
          if (btn) btn.click();
          else node.remove();
        },
      };
    default:
      return null;
  }
}

function panelIdForMenuLabel(label) {
  if (label === "Galaxia") return "panel:galaxia";
  if (label === "Lumen") return "panel:lumen";
  if (label === "旁聊") return "panel:sidechat";
  if (label === "开发浏览器") return "panel:devbrowser";
  if (label === "浏览项目文件") return "panel:files";
  if (label === "Git") return "panel:git";
  return null;
}

function menuItemIconSvg(label) {
  const svg = (inner) => `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${inner}</svg>`;
  switch (label) {
    case "Lumen":
      return svg('<circle cx="12" cy="12" r="8"/><path d="m14.8 9.2-1.8 4.4-4.4 1.8 1.8-4.4Z"/>');
    case "Galaxia":
      return svg('<circle cx="12" cy="12" r="3"/><path d="M12 2v3M12 19v3M4.9 4.9l2.1 2.1M17 17l2.1 2.1M2 12h3M19 12h3M4.9 19.1 7 17M17 7l2.1-2.1"/>');
    case "浏览项目文件":
      return svg('<path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8Z"/><polyline points="14 3 14 8 19 8"/>');
    case "项目终端":
      return svg('<rect x="3" y="4" width="18" height="16" rx="2"/><polyline points="7 9 10 12 7 15"/><line x1="12" y1="15" x2="17" y2="15"/>');
    case "开发浏览器":
      return svg('<circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3a14 14 0 0 1 0 18M12 3a14 14 0 0 0 0 18"/>');
    case "旁聊":
      return svg('<path d="M4 4h16v12H9l-5 4z"/><path d="M8 8h8M8 11h5"/>');
    case "查找对话内容":
      return svg('<circle cx="11" cy="11" r="7"/><line x1="20" y1="20" x2="16.2" y2="16.2"/>');
    case "Git":
      return svg('<circle cx="6" cy="6" r="2.5"/><circle cx="18" cy="18" r="2.5"/><path d="M13 6h3a2 2 0 0 1 2 2v7.5M6 8.5V18"/>');
    case "功能地图":
      return svg('<circle cx="5" cy="6" r="2.2"/><circle cx="12" cy="12" r="2.2"/><circle cx="19" cy="18" r="2.2"/><path d="M7 7.4l3.2 3.2M13.8 13.4l3.2 3.2"/>');
    case "星图":
      return svg('<path d="M12 3.5l1.9 5.6 5.6 1.9-5.6 1.9L12 18.5l-1.9-5.6L4.5 11l5.6-1.9Z"/>');
    case "Stella 面板":
      return svg('<rect x="3" y="3" width="18" height="18" rx="2"/><line x1="15" y1="3" x2="15" y2="21"/>');
    default:
      return svg('<rect x="4" y="4" width="16" height="16" rx="3"/>');
  }
}

export function installSideBrowser(container, { ctxMenu, getPlusItems }) {
  const host = container.querySelector(".harness-workspace");
  const resizer = container.querySelector("#side-browser-resizer");
  const aside = container.querySelector("#side-browser");
  const tabList = aside?.querySelector(".side-browser-tabs");
  const addBtn = aside?.querySelector("#side-browser-add");
  const collapseBtn = aside?.querySelector("#side-browser-collapse");
  const stage = aside?.querySelector("#side-browser-stage");
  if (!aside || !tabList || !stage) return null;

  const emptyEl = el("div", "sb-newtab");
  stage.append(emptyEl);

  const tabs = [];
  let activeId = NEW_TAB_ID;
  let collapsed = true;

  // Width persistence & smooth drag resize
  const applyWidth = (px, persist = false) => {
    const hostW = host?.clientWidth || 960;
    const maxW = Math.max(MIN_WIDTH, hostW - MIN_MAIN);
    const clamped = Math.round(Math.max(MIN_WIDTH, Math.min(maxW, px)));
    aside.style.setProperty("--side-browser-width", `${clamped}px`);
    if (persist) {
      try { localStorage.setItem(WIDTH_KEY, String(clamped)); } catch {}
    }
  };
  try {
    const saved = Number(localStorage.getItem(WIDTH_KEY));
    if (Number.isFinite(saved) && saved >= MIN_WIDTH) {
      aside.style.setProperty("--side-browser-width", `${Math.round(saved)}px`);
    }
  } catch {}

  if (resizer) {
    let dragging = null;
    resizer.addEventListener("pointerdown", (e) => {
      if (e.button !== 0 || aside.hidden) return;
      e.preventDefault();
      dragging = { id: e.pointerId, startX: e.clientX, startW: aside.getBoundingClientRect().width };
      resizer.classList.add("is-dragging");
      document.body.classList.add("is-resizing-col");
      try { resizer.setPointerCapture(e.pointerId); } catch {}
    });
    resizer.addEventListener("pointermove", (e) => {
      if (!dragging || e.pointerId !== dragging.id) return;
      applyWidth(dragging.startW + (dragging.startX - e.clientX), false);
    });
    const endDrag = (e) => {
      if (!dragging || (e.pointerId != null && e.pointerId !== dragging.id)) return;
      const finalW = aside.getBoundingClientRect().width;
      dragging = null;
      resizer.classList.remove("is-dragging");
      document.body.classList.remove("is-resizing-col");
      try { resizer.releasePointerCapture(e.pointerId); } catch {}
      if (finalW >= MIN_WIDTH) applyWidth(finalW, true);
    };
    resizer.addEventListener("pointerup", endDrag);
    resizer.addEventListener("pointercancel", endDrag);
    resizer.addEventListener("dblclick", () => {
      aside.style.removeProperty("--side-browser-width");
      try { localStorage.removeItem(WIDTH_KEY); } catch {}
    });
    resizer.addEventListener("keydown", (e) => {
      if (aside.hidden) return;
      if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
        e.preventDefault();
        const cur = aside.getBoundingClientRect().width;
        applyWidth(cur + (e.key === "ArrowLeft" ? 24 : -24), true);
      }
    });
  }

  function syncToggleButtons() {
    const isOpen = !aside.hidden;
    const toggleBtn = container.querySelector("#side-browser-toggle");
    if (toggleBtn) {
      toggleBtn.setAttribute("aria-expanded", String(isOpen));
      toggleBtn.classList.toggle("is-active", isOpen);
      toggleBtn.title = isOpen ? "收起右侧栏" : "展开右侧栏";
    }
  }

  function wrapMenuItems(items) {
    return (items || []).map((item) => {
      if (!item || item.separator) return item;
      const panelId = panelIdForMenuLabel(item.label);
      if (!panelId) return item;
      const existing = tabs.find((t) => t.id === panelId);
      return {
        ...item,
        shortcut: existing ? "✓" : item.shortcut,
        onSelect: () => {
          if (existing) {
            collapsed = false;
            activeId = existing.id;
            render();
            return;
          }
          collapsed = false;
          item.onSelect?.();
        },
      };
    });
  }

  function renderEmpty({ focusInput = false } = {}) {
    const prevInput = emptyEl.querySelector(".sb-newtab-input");
    const prevQuery = prevInput ? prevInput.value : "";

    emptyEl.replaceChildren();

    const searchWrap = el("div", "sb-newtab-search");
    const searchIcon = el("span", "sb-newtab-search-icon");
    searchIcon.innerHTML = `<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="11" cy="11" r="7"/><line x1="20" y1="20" x2="16.2" y2="16.2"/></svg>`;
    const input = document.createElement("input");
    input.type = "search";
    input.className = "sb-newtab-input";
    input.placeholder = "搜索工具、命令或输入本地路径";
    input.setAttribute("aria-label", "搜索工具或输入本地路径");
    input.value = prevQuery;
    searchWrap.append(searchIcon, input);

    const list = el("div", "sb-newtab-list");
    list.setAttribute("role", "list");

    const allItems = wrapMenuItems(getPlusItems?.() || []).filter((x) => x && !x.separator);

    const paintList = () => {
      const q = input.value.trim().toLowerCase();
      list.replaceChildren();
      const filtered = q
        ? allItems.filter((item) => item.label.toLowerCase().includes(q) || String(item.shortcut || "").toLowerCase().includes(q))
        : allItems;

      if (!filtered.length && q) {
        const looksLikePath = /^[a-z]:[\\/]|^\\\\|^\//i.test(input.value.trim());
        if (looksLikePath) {
          const openBtn = el("button", "sb-newtab-item");
          openBtn.type = "button";
          openBtn.innerHTML = `<span class="sb-newtab-item-icon">${menuItemIconSvg("浏览项目文件")}</span><span class="sb-newtab-item-label"></span><span class="sb-newtab-item-hint">回车预览</span>`;
          openBtn.querySelector(".sb-newtab-item-label").textContent = `打开文件：${input.value.trim()}`;
          openBtn.onclick = () => {
            const p = input.value.trim();
            void openFilePreview({ name: p.replaceAll("\\", "/").split("/").pop() || p, path: p, external: true, size: 0 });
          };
          list.append(openBtn);
        } else {
          list.append(el("p", "sb-newtab-none", "没有匹配的面板或工具"));
        }
        return;
      }

      for (const item of filtered) {
        const btn = el("button", "sb-newtab-item");
        btn.type = "button";
        btn.disabled = Boolean(item.disabled);
        btn.innerHTML = `<span class="sb-newtab-item-icon">${menuItemIconSvg(item.label)}</span><span class="sb-newtab-item-label"></span>`;
        btn.querySelector(".sb-newtab-item-label").textContent = item.label;
        if (item.shortcut) {
          const hint = el("span", `sb-newtab-item-hint${item.shortcut === "✓" ? " is-open" : ""}`, item.shortcut === "✓" ? "已打开" : item.shortcut);
          btn.append(hint);
        }
        btn.onclick = () => item.onSelect?.();
        list.append(btn);
      }
    };

    input.addEventListener("input", paintList);
    input.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        const first = list.querySelector(".sb-newtab-item:not(:disabled)");
        if (first) first.click();
      } else if (e.key === "Escape" && input.value) {
        e.preventDefault();
        input.value = "";
        paintList();
      }
    });

    paintList();
    emptyEl.append(searchWrap, list);

    if (focusInput) {
      requestAnimationFrame(() => {
        if (input.isConnected) input.focus({ preventScroll: true });
      });
    }
  }

  function render({ focusNewTab = false } = {}) {
    if (activeId && activeId !== NEW_TAB_ID && !tabs.some((t) => t.id === activeId)) {
      activeId = tabs.length ? tabs[tabs.length - 1].id : NEW_TAB_ID;
    }
    if (!activeId) {
      activeId = tabs.length ? tabs[tabs.length - 1].id : NEW_TAB_ID;
    }

    const showingNewTab = !collapsed && (activeId === NEW_TAB_ID || tabs.length === 0);

    aside.hidden = collapsed;
    syncToggleButtons();
    if (addBtn) {
      addBtn.classList.toggle("is-active", showingNewTab);
      addBtn.setAttribute("aria-pressed", String(showingNewTab));
    }

    // Update visibility of hosted panes
    for (const tab of tabs) {
      tab.el.classList.toggle("sb-tab-hidden", showingNewTab || tab.id !== activeId);
    }
    emptyEl.hidden = !showingNewTab;
    if (showingNewTab) renderEmpty({ focusInput: focusNewTab });

    // Render pill tabs
    tabList.replaceChildren();
    for (const tab of tabs) {
      const isActive = !showingNewTab && tab.id === activeId;
      const chip = el("div", `sb-tab${isActive ? " is-active" : ""}`);
      chip.setAttribute("role", "tab");
      chip.setAttribute("aria-selected", String(isActive));
      chip.dataset.sbTabId = tab.id;
      chip.title = tab.subtitle || tab.title;

      const mainBtn = el("button", "sb-tab-btn");
      mainBtn.type = "button";
      mainBtn.innerHTML = `${tab.iconHtml || ""}<span class="sb-tab-label"></span>`;
      mainBtn.querySelector(".sb-tab-label").textContent = tab.title;
      mainBtn.onclick = () => {
        activeId = tab.id;
        collapsed = false;
        render();
      };

      const closeBtn = el("button", "sb-tab-close", "×");
      closeBtn.type = "button";
      closeBtn.title = `关闭 ${tab.title}`;
      closeBtn.setAttribute("aria-label", `关闭 ${tab.title}`);
      closeBtn.onclick = (e) => {
        e.stopPropagation();
        closeTab(tab.id);
      };

      chip.append(mainBtn, closeBtn);
      tabList.append(chip);
    }

    const activeTabEl = tabList.querySelector(".sb-tab.is-active");
    activeTabEl?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  }

  function ensureBuiltinTab(node, { focus = true } = {}) {
    const meta = builtinMeta(node);
    if (!meta) return;
    let tab = tabs.find((t) => t.id === meta.id);
    if (!tab) {
      tab = { ...meta, el: node };
      tabs.push(tab);
    } else {
      tab.el = node;
    }
    if (focus) {
      activeId = tab.id;
      collapsed = false;
    }
    render();
  }

  function removeTabEntry(id) {
    const idx = tabs.findIndex((t) => t.id === id);
    if (idx < 0) return;
    tabs.splice(idx, 1);
    if (activeId === id) {
      activeId = tabs[idx]?.id || tabs[idx - 1]?.id || null;
    }
    if (!tabs.length) {
      collapsed = true;
    }
    render();
  }

  function closeTab(id) {
    const tab = tabs.find((t) => t.id === id);
    if (!tab) return;
    if (tab.kind === "file") {
      tab.close?.();
      removeTabEntry(id);
      return;
    }
    // Trigger underlying panel's close logic; MutationObserver cleans up tab entry.
    tab.close?.();
    // Safety net if close didn't immediately mutate
    if (tab.el && (tab.el.hidden || !tab.el.isConnected)) {
      removeTabEntry(id);
    }
  }

  function syncExistingBuiltins() {
    for (const child of Array.from(stage.children)) {
      const meta = builtinMeta(child);
      if (!meta) continue;
      if (!child.hidden) ensureBuiltinTab(child, { focus: false });
      else removeTabEntry(meta.id);
    }
  }

  const stageObserver = new MutationObserver((mutations) => {
    let changed = false;
    for (const m of mutations) {
      if (m.type === "childList") {
        for (const node of m.addedNodes) {
          if (node instanceof HTMLElement && builtinMeta(node) && !node.hidden) {
            ensureBuiltinTab(node, { focus: true });
            changed = true;
          }
        }
        for (const node of m.removedNodes) {
          if (node instanceof HTMLElement) {
            const meta = builtinMeta(node);
            if (meta) {
              removeTabEntry(meta.id);
              changed = true;
            }
          }
        }
      } else if (m.type === "attributes" && m.attributeName === "hidden" && m.target instanceof HTMLElement) {
        const meta = builtinMeta(m.target);
        if (!meta) continue;
        if (!m.target.hidden) {
          ensureBuiltinTab(m.target, { focus: true });
        } else {
          removeTabEntry(meta.id);
        }
        changed = true;
      }
    }
    if (!changed) syncToggleButtons();
  });

  stageObserver.observe(stage, {
    childList: true,
    subtree: false,
    attributes: true,
    attributeFilter: ["hidden"],
  });

  // Also observe `hidden` attribute on the pre-mounted built-in panels directly
  for (const id of ["#galaxia-panel", "#dev-browser-panel", "#herdr-sidechat"]) {
    const node = stage.querySelector(id);
    if (node) {
      stageObserver.observe(node, { attributes: true, attributeFilter: ["hidden"] });
    }
  }

  async function openFilePreview(item, { resolvePreview, sizeLabel, isAttachmentId } = {}) {
    const name = item.name || String(item.path || "文件").replaceAll("\\", "/").split("/").pop() || "文件";
    const key = `file:${item.path || item.id || name}`;
    const existing = tabs.find((t) => t.id === key);
    if (existing) {
      activeId = existing.id;
      collapsed = false;
      render();
      return;
    }

    const pane = el("section", "sb-file-pane");
    pane.dataset.sbFileTab = key;
    pane.setAttribute("aria-label", name);

    const pathBar = el("div", "sb-file-path-bar");
    const pathText = el("span", "sb-file-path-text", item.path || name);
    pathText.title = item.path || name;
    pathBar.append(pathText);

    const body = el("div", "panel-file-body sb-file-body", "正在读取…");

    const foot = el("footer", "sb-file-foot");
    const status = el("span", "sb-file-status", item.size && sizeLabel ? sizeLabel(item.size) : "本地文件");
    status.setAttribute("role", "status");
    const actions = el("div", "sb-file-foot-actions");
    foot.append(status, actions);

    pane.append(pathBar, body, foot);
    stage.append(pane);

    let disposed = false;
    const tab = {
      id: key,
      kind: "file",
      title: name,
      subtitle: item.path || name,
      iconHtml: fileBadgeHtml(name),
      el: pane,
      close: () => {
        disposed = true;
        releaseFilePreview(body);
        pane.remove();
      },
    };
    tabs.push(tab);
    activeId = key;
    collapsed = false;
    render();

    try {
      const file = item.external && item.path
        ? await api.localFilePreview(item.path)
        : await resolvePreview(item);
      if (disposed || !pane.isConnected) return;
      const { path, size } = file;
      if (path) {
        pathText.textContent = path;
        pathText.title = path;
      }
      if (size && sizeLabel) status.textContent = sizeLabel(size);
      renderFileContent(body, file, { includeText: true });
      if (path) {
        const copy = el("button", "btn btn-sm", "复制路径");
        copy.type = "button";
        copy.title = "复制文件路径";
        copy.onclick = async () => {
          try { await api.copyText(path); status.textContent = "路径已复制"; }
          catch { status.textContent = path; }
        };
        actions.append(copy);
        appendFileActions(actions, () => path);
      }
      if (isAttachmentId && isAttachmentId(item.id)) {
        const save = el("button", "btn btn-sm btn-primary", "保存到下载");
        save.type = "button";
        save.title = "另存到下载目录，不覆盖同名文件";
        save.onclick = async () => {
          save.disabled = true;
          try { status.textContent = "已保存至 " + await api.saveAttachment(item.id); }
          catch (e) { status.textContent = String(e?.message || e); save.disabled = false; }
        };
        actions.append(save);
      }
    } catch (e) {
      if (!disposed && pane.isConnected) {
        body.textContent = String(e?.message || e);
      }
    }
  }

  function toggle() {
    collapsed = !collapsed;
    render({ focusNewTab: !collapsed && (activeId === NEW_TAB_ID || tabs.length === 0) });
  }

  function open() {
    collapsed = false;
    render({ focusNewTab: activeId === NEW_TAB_ID || tabs.length === 0 });
  }

  function close() {
    collapsed = true;
    render();
  }

  addBtn?.addEventListener("click", (e) => {
    e.stopPropagation();
    activeId = NEW_TAB_ID;
    collapsed = false;
    render({ focusNewTab: true });
  });

  collapseBtn?.addEventListener("click", () => close());

  syncExistingBuiltins();
  render();

  function focusTab(id) {
    let tab = tabs.find((t) => t.id === id);
    if (!tab) {
      syncExistingBuiltins();
      tab = tabs.find((t) => t.id === id);
    }
    if (!tab) return false;
    activeId = tab.id;
    collapsed = false;
    render();
    return true;
  }

  function updateTab(id, { title, subtitle, fileName } = {}) {
    let tab = tabs.find((t) => t.id === id);
    if (!tab) {
      syncExistingBuiltins();
      tab = tabs.find((t) => t.id === id);
    }
    if (!tab) return false;
    if (title != null) tab.title = title;
    if (subtitle != null) tab.subtitle = subtitle;
    if (fileName != null) tab.iconHtml = fileBadgeHtml(fileName);
    render();
    return true;
  }

  const controller = {
    toggle,
    open,
    close,
    focusTab,
    updateTab,
    isOpen: () => !aside.hidden,
    openFilePreview,
    refreshEmpty: () => { if (!collapsed && !tabs.length) renderEmpty(); },
    stage,
    aside,
  };
  activeSideBrowser = controller;
  return controller;
}
