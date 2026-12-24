import { getService } from "./plugins/services.js";
import { escapeHtml, subscribeStore } from "./store.js";
import { showConfirmDialog } from "./ui-utils.js";
import { BUILTIN_AGENT_KEYS } from "../plugins/agents/shared.js";

const GLOBAL_OPTIONS = {
  sendKey: ["发送快捷键", { enter: "Enter", ctrl: "Ctrl + Enter" }],
  busy: ["回复中默认操作", { queue: "排队", steer: "插话" }],
  commands: ["命令与工具详情", { collapsed: "默认折叠", expanded: "默认展开" }],
  citations: ["记忆引用", { collapsed: "默认折叠", expanded: "默认展开", hidden: "隐藏" }],
  attachments: ["消息附件", { preview: "图片缩略图", compact: "仅文件名" }],
};

const GLOBAL_HINTS = {
  sendKey: "Shift + Enter 始终换行。适用于普通对话和群聊。",
  busy: "插话支持运行中的 Codex、Claude Code、Pi、OMP 纯文本，其余消息排队。Alt + Enter 可直接插话。",
};

// Fallback descriptors used only before the plugin host boots (or in isolated
// tests that mount views without booting the plugin host).
const LEGACY_ACCESS_FALLBACK = {
  codex: {
    key: "codex",
    name: "Codex",
    permissions: [
      { value: "inherit", label: "跟随 CLI", hint: "沿用本机 CLI 的审批策略与沙箱。需要审批时由你决定。", danger: false },
      { value: "readonly", label: "只读", hint: "只读沙箱，禁止提权。无法写入项目。", danger: false },
      { value: "ask", label: "严格审批", hint: "工作区内可写，执行不受信任的命令前请求审批。", danger: false },
      { value: "auto", label: "按需审批", hint: "工作区内可写，需要额外权限时请求审批。", danger: false },
      {
        value: "yolo",
        label: "YOLO",
        hint: "不等待审批，允许完全访问本机。仅用于可信任务。",
        danger: true,
        confirmMessage: "启用 YOLO 后，普通 Codex 对话将跳过命令审批并获得完整文件和网络访问权限，可能修改或删除工作区以外的文件。此选择将在重启后保留。确定启用？",
      },
    ],
  },
  claude: {
    key: "claude",
    name: "Claude Code",
    permissions: [
      { value: "inherit", label: "跟随 CLI", hint: "使用 Claude Code 本机权限配置。", danger: false },
      { value: "default", label: "标准", hint: "使用标准权限规则，需要授权时询问。", danger: false },
      { value: "acceptEdits", label: "自动编辑", hint: "自动允许工作区编辑和部分文件操作，其他操作仍可能询问。", danger: false },
      { value: "auto", label: "自动审核", hint: "由 Claude Code 自动审核操作，需本机版本、模型和账号支持。", danger: false },
      { value: "plan", label: "计划", hint: "先分析并制定计划。", danger: false },
      { value: "dontAsk", label: "不询问并拒绝", hint: "自动拒绝需要询问的操作，已允许的操作照常执行。", danger: false },
      {
        value: "bypassPermissions",
        label: "YOLO",
        hint: "跳过常规权限检查，可能修改或删除工作区外的文件。",
        danger: true,
        confirmMessage: "Claude Code 将跳过常规权限检查，可能修改或删除工作区外的文件。此设置重启后保留。确定启用？",
      },
    ],
  },
};

export function agentServiceKey(agent) {
  const key = String(agent || "").trim().toLowerCase().replace(/^custom:/, "");
  if (key === "antigravity" || key === "agy") return "agy";
  if (key === "claude-code") return "claude";
  return key;
}

export function getAgentCapabilities(agent) {
  const raw = String(agent || "").trim().toLowerCase().replace(/^custom:/, "");
  const key = agentServiceKey(agent);
  return getService("agent:" + key) || (raw && raw !== key ? getService("agent:" + raw) : undefined);
}

function normalizePermissions(cap) {
  if (!cap || !Array.isArray(cap.permissions)) return [];
  return cap.permissions
    .map((p) => {
      if (typeof p === "string") return { value: p, label: p, hint: "", danger: false };
      if (!p || !p.value) return null;
      return {
        value: String(p.value),
        label: String(p.label || p.value),
        hint: String(p.hint || ""),
        danger: Boolean(p.danger),
        confirmMessage: p.confirmMessage ? String(p.confirmMessage) : "",
      };
    })
    .filter(Boolean);
}

function resolveAccessDescriptor(agent, capabilities) {
  if (capabilities === null) return null;
  const key = agentServiceKey(agent);
  if (!key) return null;
  const source = capabilities !== undefined ? capabilities : getAgentCapabilities(agent);
  const fallback = capabilities === undefined ? LEGACY_ACCESS_FALLBACK[key] : null;
  const cap = source || fallback;
  if (!cap) return null;
  const permissions = normalizePermissions(cap);
  if (!permissions.length) return null;
  return {
    key,
    name: String(cap.name || key),
    label: `${cap.name || key} 对话权限`,
    permissions,
  };
}

export function isSendKey(e) {
  return e.key === "Enter" && !e.shiftKey && !e.altKey && !e.isComposing && e.keyCode !== 229 &&
    (chatDisplay.sendKey === "enter" || e.ctrlKey || e.metaKey);
}

const STORAGE_KEY = "herdr.chatDisplay";
let saved;
try { saved = JSON.parse(localStorage.getItem(STORAGE_KEY)); } catch { /* Use defaults. */ }

export const chatDisplay = {};
for (const [name, [, choices]] of Object.entries(GLOBAL_OPTIONS)) {
  chatDisplay[name] = Object.hasOwn(choices, saved?.[name]) ? saved[name] : Object.keys(choices)[0];
}
for (const key of BUILTIN_AGENT_KEYS) {
  if (typeof saved?.[key] === "string" && saved[key]) chatDisplay[key] = saved[key];
  else if (LEGACY_ACCESS_FALLBACK[key]) chatDisplay[key] = LEGACY_ACCESS_FALLBACK[key].permissions[0].value;
}
if (saved && typeof saved === "object") {
  for (const [k, v] of Object.entries(saved)) {
    if (!Object.hasOwn(GLOBAL_OPTIONS, k) && !Object.hasOwn(chatDisplay, k) && typeof v === "string" && v) {
      chatDisplay[k] = v;
    }
  }
}

function ensureAgentValue(descriptor) {
  const { key, permissions } = descriptor;
  const current = chatDisplay[key];
  if (current && permissions.some((p) => p.value === current)) return current;
  chatDisplay[key] = permissions[0].value;
  return chatDisplay[key];
}

export function agentPermissionFor(agent, capabilities) {
  const descriptor = resolveAccessDescriptor(agent, capabilities);
  if (!descriptor) return "inherit";
  return ensureAgentValue(descriptor);
}

let status;
async function saveChoice(name, value, descriptor = null) {
  if (chatDisplay[name] === value) return false;
  if (descriptor) {
    const perm = descriptor.permissions.find((p) => p.value === value);
    if (!perm) return false;
    if (perm.danger) {
      const prompt = perm.confirmMessage || `启用 ${perm.label} 后，${descriptor.name} 将放宽常规权限检查。此选择将在重启后保留。确定启用？`;
      const confirmed = await showConfirmDialog({
        title: `启用 ${perm.label} 模式`,
        message: prompt,
        confirmLabel: "确认启用",
        cancelLabel: "取消",
        danger: true,
      });
      if (!confirmed) return false;
    }
  }
  chatDisplay[name] = value;
  applyDisplay(name);
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(chatDisplay));
    if (status) status.textContent = "已保存到本机";
  } catch {
    if (status) status.textContent = "保存失败，仅本次生效";
  }
  window.dispatchEvent(new Event("chat-display-saved"));
  return true;
}

const SHIELD_SVG = `<svg class="access-shield-svg" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"/></svg>`;
const SHIELD_ALERT_SVG = `<svg class="access-shield-svg" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"/><line x1="12" y1="8" x2="12" y2="12"/><line x1="12" y1="16" x2="12.01" y2="16"/></svg>`;
const CARET_SVG = `<svg class="access-caret" width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" aria-hidden="true"><polyline points="6 9 12 15 18 9"/></svg>`;
const CHECK_SVG = `<svg class="access-option-check" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="20 6 9 17 4 12"/></svg>`;

const accessPickers = new WeakMap();
let activeAccessClose = null;

function closeActiveAccessMenu() {
  if (activeAccessClose) {
    const fn = activeAccessClose;
    activeAccessClose = null;
    fn();
  }
}

function getOrCreateAccessPicker(access) {
  let state = accessPickers.get(access);
  if (!state) {
    const root = document.createElement("div");
    root.className = "access-picker";
    root.innerHTML = `
      <button type="button" class="model-picker-trigger access-picker-trigger" aria-haspopup="menu" aria-expanded="false">
        <span class="access-shield-icon">${SHIELD_SVG}</span>
        <span class="model-picker-label access-picker-label"></span>
        ${CARET_SVG}
      </button>
      <div class="model-popover access-picker-menu is-hidden" role="menu">
        <div class="access-popover-header">
          <span class="access-popover-title"></span>
          <button type="button" class="icon-mini-btn access-popover-close" title="收起" aria-label="收起">✕</button>
        </div>
        <div class="model-popover-list access-popover-list"></div>
      </div>
    `;
    const trigger = root.querySelector(".access-picker-trigger");
    const shieldIcon = root.querySelector(".access-shield-icon");
    const labelEl = root.querySelector(".access-picker-label");
    const menu = root.querySelector(".access-picker-menu");
    const titleEl = root.querySelector(".access-popover-title");
    const closeBtn = root.querySelector(".access-popover-close");
    const listEl = root.querySelector(".access-popover-list");

    let cleanupOpen = null;
    let currentDescriptor = null;

    const close = (restoreFocus = false) => {
      if (menu.classList.contains("is-hidden")) return;
      menu.classList.add("is-hidden");
      menu.classList.remove("is-down", "is-align-right");
      trigger.setAttribute("aria-expanded", "false");
      if (cleanupOpen) {
        cleanupOpen();
        cleanupOpen = null;
      }
      if (activeAccessClose === close) activeAccessClose = null;
      if (restoreFocus && document.contains(trigger)) {
        trigger.focus({ preventScroll: true });
      }
    };

    const syncSelection = () => {
      const descriptor = currentDescriptor;
      if (!descriptor) return;
      const mode = ensureAgentValue(descriptor);
      const current = descriptor.permissions.find((p) => p.value === mode);
      access.value = access.dataset.mode = mode;
      access.title = current?.hint || "";
      labelEl.textContent = current?.label || mode;
      trigger.dataset.mode = mode;
      trigger.title = current?.hint || descriptor.label;
      trigger.classList.toggle("is-danger", Boolean(current?.danger));
      trigger.setAttribute("aria-label", `${descriptor.label}：${current?.label || mode}`);
      shieldIcon.innerHTML = current?.danger ? SHIELD_ALERT_SVG : SHIELD_SVG;
      for (const btn of listEl.querySelectorAll(".access-option-btn")) {
        const active = btn.dataset.accessVal === mode;
        btn.classList.toggle("is-active", active);
        btn.setAttribute("aria-checked", String(active));
      }
    };

    const open = () => {
      if (!currentDescriptor) return;
      for (const p of document.querySelectorAll(".model-popover")) {
        if (p !== menu) p.classList.add("is-hidden");
      }
      closeActiveAccessMenu();
      menu.classList.remove("is-hidden", "is-down", "is-align-right");
      const rect = trigger.getBoundingClientRect();
      if (rect.top < 240 && window.innerHeight - rect.bottom > rect.top) {
        menu.classList.add("is-down");
      }
      if (rect.left + 292 > window.innerWidth - 8) {
        menu.classList.add("is-align-right");
      }
      trigger.setAttribute("aria-expanded", "true");
      activeAccessClose = close;

      const options = [...listEl.querySelectorAll(".access-option-btn")];
      const activeIdx = Math.max(0, options.findIndex((b) => b.classList.contains("is-active")));
      options[activeIdx]?.focus({ preventScroll: true });

      const onPointerDown = (e) => {
        if (!root.contains(e.target)) close(false);
      };
      const onKeyDown = (e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          close(true);
          return;
        }
        if (!options.length) return;
        const idx = options.indexOf(document.activeElement);
        if (e.key === "ArrowDown") {
          e.preventDefault();
          options[(idx + 1 + options.length) % options.length].focus({ preventScroll: true });
        } else if (e.key === "ArrowUp") {
          e.preventDefault();
          options[(idx - 1 + options.length) % options.length].focus({ preventScroll: true });
        } else if (e.key === "Home") {
          e.preventDefault();
          options[0].focus({ preventScroll: true });
        } else if (e.key === "End") {
          e.preventDefault();
          options[options.length - 1].focus({ preventScroll: true });
        }
      };
      window.addEventListener("pointerdown", onPointerDown, true);
      window.addEventListener("keydown", onKeyDown, true);
      cleanupOpen = () => {
        window.removeEventListener("pointerdown", onPointerDown, true);
        window.removeEventListener("keydown", onKeyDown, true);
      };
    };

    trigger.addEventListener("click", (e) => {
      e.stopPropagation();
      if (menu.classList.contains("is-hidden")) open();
      else close(false);
    });
    menu.addEventListener("click", (e) => e.stopPropagation());
    closeBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      close(true);
    });
    listEl.addEventListener("click", async (e) => {
      const btn = e.target.closest(".access-option-btn");
      if (!btn || !currentDescriptor) return;
      const descriptor = currentDescriptor;
      const value = btn.dataset.accessVal;
      close(true);
      await saveChoice(descriptor.key, value, descriptor);
      if (currentDescriptor === descriptor) syncSelection();
    });

    state = {
      root,
      titleEl,
      listEl,
      menu,
      close,
      syncSelection,
      setDescriptor(descriptor) {
        currentDescriptor = descriptor;
      },
      getDescriptor() {
        return currentDescriptor;
      },
    };
    accessPickers.set(access, state);
  }
  if (access.parentNode && state.root.previousElementSibling !== access) {
    access.after(state.root);
  }
  return state;
}

export function paintAccess(access, agent, capabilities) {
  if (!access) return;
  access.classList.add("access-native-select");
  const picker = getOrCreateAccessPicker(access);
  const descriptor = resolveAccessDescriptor(agent, capabilities);
  access.hidden = !descriptor;
  picker.root.hidden = !descriptor;
  if (!descriptor) {
    picker.close(false);
    picker.setDescriptor(null);
    access.dataset.agent = "";
    access.dataset.signature = "";
    picker.root.dataset.agent = "";
    return;
  }
  const { key, label, permissions } = descriptor;
  picker.setDescriptor(descriptor);
  const signature = `${key}|${label}|${permissions.map((p) => `${p.value}:${p.label}:${p.hint}:${p.danger ? 1 : 0}`).join(",")}`;
  if (access.dataset.signature !== signature) {
    access.dataset.agent = key;
    access.dataset.signature = signature;
    access.setAttribute("aria-label", label);
    access.replaceChildren(...permissions.map((p) => new Option(p.label, p.value)));

    picker.root.dataset.agent = key;
    picker.titleEl.textContent = label;
    picker.menu.setAttribute("aria-label", label);
    picker.listEl.innerHTML = permissions
      .map(
        (p) => `
      <button type="button" class="access-option-btn${p.danger ? " is-danger" : ""}" role="menuitemradio" aria-checked="false" data-access-val="${escapeHtml(p.value)}">
        <span class="access-option-head">
          <span class="access-option-title-wrap">
            <span class="access-option-title">${escapeHtml(p.label)}</span>
            ${p.danger ? `<span class="access-danger-badge">高风险</span>` : ""}
          </span>
          ${CHECK_SVG}
        </span>
        ${p.hint ? `<span class="access-option-hint">${escapeHtml(p.hint)}</span>` : ""}
      </button>`,
      )
      .join("");
  }
  access.onchange = async () => {
    const nextValue = access.value;
    picker.syncSelection();
    await saveChoice(key, nextValue, descriptor);
    if (picker.getDescriptor() === descriptor) picker.syncSelection();
  };
  picker.syncSelection();
}

function renderOptionRow(parent, name, label, choices, hintText, signal) {
  const row = document.createElement("div");
  row.className = "chat-display-row";
  row.textContent = label;
  const group = document.createElement("div");
  group.className = "theme-segmented";
  group.dataset.chatDisplay = name;
  group.setAttribute("role", "group");
  group.setAttribute("aria-label", label);
  const hint = document.createElement("small");
  const paint = () => {
    hint.textContent = hintText || "";
    hint.classList.remove("is-danger");
    for (const button of group.children) {
      const active = button.value === chatDisplay[name];
      button.classList.toggle("is-active", active);
      button.setAttribute("aria-pressed", String(active));
    }
  };
  for (const [value, title] of Object.entries(choices)) {
    const button = document.createElement("button");
    button.type = "button";
    button.className = "theme-seg-btn";
    button.textContent = title;
    button.value = value;
    button.onclick = () => saveChoice(name, value);
    group.append(button);
  }
  window.addEventListener("chat-display-saved", paint, signal ? { signal } : undefined);
  paint();
  row.append(group);
  parent.append(row);
  if (hintText) parent.append(hint);
}

function renderAgentAccessRow(parent, descriptor, signal) {
  const { key, label, permissions } = descriptor;
  const row = document.createElement("div");
  row.className = "chat-display-row";
  row.dataset.agentAccessRow = key;
  row.textContent = label;
  const group = document.createElement("div");
  group.className = "theme-segmented";
  group.dataset.chatDisplay = key;
  group.setAttribute("role", "group");
  group.setAttribute("aria-label", label);
  const hint = document.createElement("small");
  const paint = () => {
    const currentValue = ensureAgentValue(descriptor);
    const current = permissions.find((p) => p.value === currentValue);
    hint.textContent = `${current?.hint || ""} 仅影响普通对话，下一次发送生效。`.trim();
    hint.classList.toggle("is-danger", Boolean(current?.danger));
    for (const button of group.children) {
      const active = button.value === currentValue;
      button.classList.toggle("is-active", active);
      button.setAttribute("aria-pressed", String(active));
    }
  };
  for (const perm of permissions) {
    const button = document.createElement("button");
    button.type = "button";
    button.className = "theme-seg-btn";
    button.textContent = perm.label;
    button.value = perm.value;
    button.onclick = () => saveChoice(key, perm.value, descriptor);
    group.append(button);
  }
  window.addEventListener("chat-display-saved", paint, signal ? { signal } : undefined);
  paint();
  row.append(group);
  parent.append(row);
  parent.append(hint);
}

function collectActiveAgentDescriptors(pluginHostReady) {
  const out = [];
  for (const key of BUILTIN_AGENT_KEYS) {
    const cap = getService("agent:" + key);
    const descriptor = cap ? resolveAccessDescriptor(key, cap) : null;
    if (descriptor) out.push(descriptor);
  }
  if (!out.length && !pluginHostReady) {
    for (const key of Object.keys(LEGACY_ACCESS_FALLBACK)) {
      const descriptor = resolveAccessDescriptor(key, undefined);
      if (descriptor) out.push(descriptor);
    }
  }
  return out;
}

export function initChatDisplay(host) {
  status = host.querySelector("small");
  for (const name of ["sendKey", "busy"]) {
    const [label, choices] = GLOBAL_OPTIONS[name];
    renderOptionRow(host, name, label, choices, GLOBAL_HINTS[name]);
  }
  const agentsSlot = document.createElement("div");
  agentsSlot.dataset.chatDisplayAgents = "";
  host.append(agentsSlot);

  let pluginHostReady = BUILTIN_AGENT_KEYS.some((k) => Boolean(getService("agent:" + k)));
  let agentRowsAbort = null;
  let lastAgentsSig = "";

  const paintAgentRows = () => {
    const descriptors = collectActiveAgentDescriptors(pluginHostReady);
    const sig = JSON.stringify(
      descriptors.map((d) => [d.key, d.label, d.permissions.map((p) => [p.value, p.label, p.hint, p.danger])]),
    );
    if (sig === lastAgentsSig) return;
    lastAgentsSig = sig;
    agentRowsAbort?.abort();
    agentRowsAbort = new AbortController();
    agentsSlot.replaceChildren();
    for (const descriptor of descriptors) {
      renderAgentAccessRow(agentsSlot, descriptor, agentRowsAbort.signal);
    }
  };

  paintAgentRows();
  subscribeStore((topic) => {
    if (topic === "plugins" || String(topic).startsWith("plugin:agent:")) {
      pluginHostReady = true;
      paintAgentRows();
    }
  });

  for (const name of ["commands", "citations", "attachments"]) {
    const [label, choices] = GLOBAL_OPTIONS[name];
    renderOptionRow(host, name, label, choices, GLOBAL_HINTS[name]);
  }
}

function applyDisplay(name) {
  if (name === "attachments") {
    document.documentElement.dataset.chatAttachments = chatDisplay.attachments;
    return;
  }
  if (!["commands", "citations"].includes(name)) {
    window.dispatchEvent(new Event("chat-access-changed"));
    return;
  }
  const selector = name === "commands" ? ".tl-command-group, .tl-tool-node" : ".mem-sources";
  for (const node of document.querySelectorAll("#herdr-chat-pane :is(" + selector + ")")) {
    node.hidden = chatDisplay[name] === "hidden";
    node.open = chatDisplay[name] === "expanded";
  }
}
applyDisplay("attachments");
