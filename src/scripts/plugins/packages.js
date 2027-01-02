import { createAgentPlugin } from "../../plugins/agents/factory.js";
// V2 packages can contain an ES module and assets, or declarative tools.
// Installed modules execute in the application webview as trusted extensions.
export const API_VERSION = 2;
export function parseBoolSetting(value, fallback = true) {
  if (typeof value === "boolean") return value;
  const s = String(value ?? "").trim().toLowerCase();
  if (s === "true" || s === "1" || s === "on" || s === "yes") return true;
  if (s === "false" || s === "0" || s === "off" || s === "no") return false;
  return fallback;
}
export const ID = /^[a-z][a-z0-9-]{1,47}$/;
export const reserved = new Set(["herdr", "settings", "plugins", "constructor", "prototype", "workspace", "gateway", "hypernova", "bridge", "trace"]);
export const PACKAGE_LIMIT = 128 * 1024;
export const targets = {
  workspace: "工作区",
  newChat: "新对话",
  settings: "设置",
  plugins: "插件管理",
};
export const permissions = {
  view: "侧栏页面",
  settings: "独立设置",
  metrics: "顶栏指标",
  search: "快捷搜索",
  commands: "命令面板",
  storage: "插件本地存储",
  native: "本机服务",
  events: "事件订阅",
  services: "共享服务",
  workspace: "工作区导航",
  poll: "后台刷新",
  copy: "复制文本",
};
export const icons = {
  chart: "M4 19V5h16v14zM8 15v-3m4 3V8m4 7v-5",
  download: "M12 3v12m-5-5 5 5 5-5M4 16v4h16v-4",
  blocks: "M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 17h6m-3-3v6",
  note: "M5 3h14v18H5zM9 8h6m-6 4h6m-6 4h4",
  compass: "M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0M16 8l-3 5-5 3 3-5z",
};

export function glyph(icon, size = 18) {
  const path = Object.hasOwn(icons, icon) ? icons[icon] : icons.blocks;
  return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="${path}"/></svg>`;
}

function plain(obj, keys) {
  if (
    !obj ||
    typeof obj !== "object" ||
    Array.isArray(obj) ||
    Object.keys(obj).some((k) => !keys.includes(k))
  ) {
    throw Error("插件清单里有不支持的字段，请对照示例检查");
  }
}
function string(value, max = 100) {
  if (typeof value !== "string" || !value.trim() || value.length > max)
    throw Error("请检查插件清单中的名称、版本或文本长度");
  return value.trim();
}
export function validateManifest(m) {
  if (m?.apiVersion !== API_VERSION) throw Error("插件需要兼容 Hub Plugin API v" + API_VERSION);
  if (typeof m.id !== "string" || !ID.test(m.id) || reserved.has(m.id))
    throw Error("插件 ID 应为 2 至 48 位小写字母、数字或短横线，以字母开头");
  string(m.name, 60);
  string(m.description, 400);
  if (!/^\d+\.\d+\.\d+(?:-[\w.-]+)?$/.test(string(m.version, 40))) throw Error("插件版本需要使用 1.0.0 格式");
  if (!Array.isArray(m.permissions) || m.permissions.some((p) => !Object.hasOwn(permissions, p)))
    throw Error("存在未知权限");
  return { ...m, commands: Array.isArray(m.commands) ? m.commands : [] };
}

export function isSafeRelPath(p) {
  if (
    typeof p !== "string" ||
    !p ||
    p.includes("\\") ||
    p.includes("%") ||
    p.startsWith("/")
  )
    return false;
  if (!p.split("/").every((seg) => seg && seg !== "." && seg !== ".." && /^[a-zA-Z0-9._-]+$/.test(seg)))
    return false;
  return true;
}

function parseFields(raw = []) {
  if (!Array.isArray(raw)) throw Error("fields 应为数组");
  const seen = new Set();
  return raw.map((field) => {
    const key = field?.key;
    if (typeof key !== "string" || !/^[a-zA-Z][\w]*$/.test(key) || seen.has(key) ||
        !["text", "url", "number", "password", "checkbox", "select"].includes(field.type) ||
        !field.label || typeof field.label !== "string") throw Error("fields 包含无效字段定义");
    seen.add(key);
    const value = field.type === "checkbox" ? parseBoolSetting(field.default, false)
      : field.type === "number" ? Number(field.default) || 0 : String(field.default ?? "");
    return { ...field, default: value };
  });
}

function names(value, field) {
  if (value === undefined) return [];
  if (!Array.isArray(value) || value.some(name => typeof name !== "string" || !name.trim())) {
    throw Error(field + " 应为名称列表");
  }
  return [...new Set(value)];
}

// Native installation validates backend files, artifacts and process options.
// The webview resolves ES modules, styles and images within this generation.
function buildCodePackage(data, source, { baseUrl = "" }) {
  const entry = data.entry ?? (typeof data.code === "string" ? "index.js" : "");
  const hasBackend = Boolean(data.backend || data.agent);
  if ((!entry && !hasBackend) || (entry && (!isSafeRelPath(entry) || !/\.m?js$/i.test(entry)))) {
    throw Error("插件入口应为包内的 .js 或 .mjs 文件");
  }
  const files = baseUrl && Array.isArray(data.files)
    ? Object.fromEntries(data.files.map(path => [path, ""]))
    : data.files ?? {};
  if (typeof files !== "object" || Array.isArray(files)) throw Error("files 应为文件映射");
  for (const [path, text] of Object.entries(files)) {
    if (!isSafeRelPath(path) || typeof text !== "string") throw Error("插件文件无效 " + path);
  }
  if (typeof data.code === "string") files[entry] = data.code;
  if (entry && !Object.hasOwn(files, entry)) throw Error("插件入口不存在 " + entry);
  if (data.style && (!isSafeRelPath(data.style) || !data.style.endsWith(".css") || !Object.hasOwn(files, data.style))) {
    throw Error("style 应为包内的 .css 文件");
  }
  if (data.logo && (!isSafeRelPath(data.logo) || !/\.(?:svg|png|webp|jpe?g|gif)$/i.test(data.logo))) {
    throw Error("logo 应为包内图片");
  }
  const granted = names(data.permissions ?? (hasBackend ? [] : ["view"]), "permissions");
  if (granted.includes("native") && !hasBackend) throw Error("本机权限需要声明后端");
  const agent = data.agent;
  if (agent && (!agent.key || !agent.definition)) throw Error("缺少 Agent 定义");
  const modules = Object.entries(data.modules || {});
  if (modules.some(([name, path]) => !ID.test(name) || !isSafeRelPath(path) || !Object.hasOwn(files, path)))
    throw Error("插件 UI 模块路径无效");
  const fields = parseFields(data.fields ?? agent?.definition?.fields);
  if (fields.some(f => f.type === "password") && !granted.includes("native")) throw Error("密钥只能由本机后端保存");
  const manifest = validateManifest({
    id: data.id, apiVersion: data.apiVersion, name: data.name, version: data.version,
    description: data.description, author: data.author || "本地插件",
    icon: data.icon || "blocks",
    logo: baseUrl && data.logo ? baseUrl + data.logo : "",
    accent: data.accent || "violet",
    category: data.category || "本地",
    defaultDisabled: data.defaultDisabled === true,
    enableWarning: data.enableWarning,
    settingsPanel: data.settingsPanel === true,
    cliInstall: data.cliInstall,
    permissions: granted, fields,
    commands: names(data.commands ?? data.backend?.commands, "commands"),
    events: names(data.events, "events"),
    services: names(data.services, "services"),
    tools: Array.isArray(data.tools) ? data.tools : [],
  });
  return {
    manifest, source, entry, files, hasBackend, agentSpec: agent,
    runtime: true, local: true, actions: [],
    async loadModules() {
      return Promise.all(modules.map(async ([name, path]) => [name, await import(baseUrl + path)]));
    },
    style: baseUrl && data.style ? baseUrl + data.style : undefined,
    async load() {
      if (entry && !baseUrl) throw Error("插件代码尚未安装");
      const mod = entry ? await import(baseUrl + entry) : {};
      if (agent) {
        const def = {
          ...agent.definition, ...agent, ...data.presentation, ...mod.agentUI,
          name: manifest.name, avatar: manifest.logo, pluginId: manifest.id,
        };
        const base = createAgentPlugin(def);
        if (!mod.activate) return { ...base, discovery: mod.discovery };
        return {
          discovery: mod.discovery,
          activate(ctx) {
            const baseCtrl = base.activate(ctx) || {};
            const extraCtrl = mod.activate(ctx) || {};
            return {
              ...baseCtrl,
              ...extraCtrl,
              dispose() {
                try { extraCtrl.dispose?.(); } finally { baseCtrl.dispose?.(); }
              },
            };
          },
        };
      }
      if (entry && typeof mod.activate !== "function") throw Error("插件入口必须导出 activate(ctx)");
      return entry ? mod : { activate() {} };
    },
  };
}

export function parsePackage(text, opts = {}) {
  let data;
  try { data = JSON.parse(text); }
  catch { throw Error("无法读取 JSON 插件清单"); }
  if (data?.backend || data?.agent || data?.files || data?.entry || typeof data?.code === "string") {
    return buildCodePackage(data, text, opts);
  }
  plain(data, ["id", "name", "version", "apiVersion", "description", "author", "icon", "actions", "notes",
    "permissions", "fields", "services", "category"]);
  const byteLen = new TextEncoder().encode(text).length;
  if (byteLen > PACKAGE_LIMIT) throw Error("本地工具清单不能超过 128 KB，大代码请放入代码插件包");
  if (!Array.isArray(data.actions) || data.actions.length > 32 || (!data.actions.length && !data.notes))
    throw Error("需要操作或便签，操作最多 32 个");
  if (data.notes !== undefined && typeof data.notes !== "boolean") throw Error("notes 应为布尔值");
  const granted = new Set(["view", "search", "commands"]);
  if (data.notes) granted.add("storage");
  const actions = data.actions.map((a) => {
    if (a?.type === "open" && typeof a.target === "string" && (Object.hasOwn(targets, a.target) || ID.test(a.target) || a.target === "swarmRooms")) {
      plain(a, ["type", "label", "target"]);
      granted.add("workspace");
      return { type: "open", target: a.target, label: string(a.label) };
    }
    if (a?.type === "copy") {
      plain(a, ["type", "label", "text"]);
      granted.add("copy");
      return { type: "copy", label: string(a.label), text: string(a.text, 12000) };
    }
    throw Error("仅支持打开工作区页面和复制文本");
  });
  const manifest = validateManifest({
    id: data.id,
    apiVersion: data.apiVersion,
    name: string(data.name, 60),
    description: string(data.description, 400),
    author: data.author ? string(data.author) : "本地插件",
    version: string(data.version, 40),
    icon: Object.hasOwn(icons, data.icon) ? data.icon : "blocks",
    accent: "violet",
    category: "本地",
    permissions: [...granted],
    fields: [],
  });
  return {
    manifest,
    actions,
    source: JSON.stringify(data),
    local: true,
    load: async () => ({
      activate(ctx) {
        const root = ctx.root;
        root.classList.add("local-plugin-page");
        const title = document.createElement("h2"),
          intro = document.createElement("p"),
          buttons = document.createElement("div"),
          result = document.createElement("p");
        result.setAttribute("role", "status");
        title.textContent = manifest.name;
        intro.textContent = manifest.description;
        root.append(title, intro, buttons, result);
        for (const [index, action] of actions.entries()) {
          const run = async () => {
            if (action.type === "open") ctx.workspace.open(action.target);
            else {
              await ctx.copy(action.text);
              result.textContent = "已复制 " + action.label;
            }
          };
          ctx.commands.register("action-" + index, action.label, run);
          const button = document.createElement("button");
          button.className = "btn btn-sm";
          button.textContent = action.label;
          button.onclick = () =>
            run().catch((e) => {
              result.textContent = e.message;
            });
          buttons.append(button);
        }
        if (data.notes) {
          const note = document.createElement("textarea");
          note.className = "input";
          note.rows = 12;
          note.setAttribute("aria-label", "本地便签");
          note.placeholder = "输入便签，自动保存在本机…";
          note.value = ctx.storage.get("note", "");
          note.oninput = () => {
            try {
              ctx.storage.set("note", note.value);
              result.textContent = "已保存到本机";
            } catch {
              result.textContent = "本机空间不足，保存失败";
            }
          };
          root.append(note);
        }
      },
    }),
  };
}
