// Local packages are data, rendered with textContent. They never supply code,
// CSS, URLs, IPC method names, or references to another plugin's storage.
export const API_VERSION = 2;
export function parseBoolSetting(value, fallback = true) {
  if (typeof value === "boolean") return value;
  const s = String(value ?? "").trim().toLowerCase();
  if (s === "true" || s === "1" || s === "on" || s === "yes") return true;
  if (s === "false" || s === "0" || s === "off" || s === "no") return false;
  return fallback;
}
export const ID = /^[a-z][a-z0-9-]{1,47}$/;
export const reserved = new Set(["herdr", "settings", "plugins", "constructor", "prototype"]);
export const PACKAGE_LIMIT = 128 * 1024;
export const CODE_PACKAGE_LIMIT = 8 * 1024 * 1024;
export const targets = {
  workspace: "工作区",
  stella: "Stella 助手",
  swarmRooms: "多代理群聊",
  galaxia: "Galaxia",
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

// Dedicated multi-element SVG logos for built-in non-agent plugins.
export const customLogos = {
  // Aureole: luminous open halo and escaping light. Keep the existing icon key.
  aster: `<circle cx="11.6" cy="12.4" r="9.85" stroke="currentColor" stroke-width=".65" opacity=".33"/><path d="M18.85 7.12A8.54 8.54 0 1 1 15.56 4.4" fill="none" stroke="currentColor" stroke-width="2.72" stroke-linecap="round"/><path d="M18.6 1.8q.38 2.22 2.6 2.6-2.22.38-2.6 2.6-.38-2.22-2.6-2.6 2.22-.38 2.6-2.6Z" fill="currentColor"/>`,
  polarizer: `<circle cx="12" cy="12" r="9.1" fill="currentColor" fill-opacity=".10" stroke="currentColor" stroke-width="1.6"/><path d="m6.2 15.9 9.7-9.7M8.9 18.6l9.7-9.7M5.1 11.3l6.2-6.2m1.4 13.8 6.2-6.2" stroke="currentColor" stroke-width="1.55" stroke-linecap="round"/>`,
  // Magpie: sleek minimal magpie silhouette with swept wing & long tail
  magpie: `<path d="M17.4 7.1 20.6 7.8 17.6 9.3" fill="currentColor"/><path d="M15.4 5.5c1.6 0 2.5 1.1 2.4 2.6-.1 2.2-1.7 4.4-4.2 5.6L4.2 19.5c-.4.2-.8-.2-.5-.6l5.4-6.3L6 6.4c-.2-.4.2-.8.6-.6l5.4 2.7c.9-1.8 2-3 3.4-3Z" fill="currentColor" fill-opacity="0.16" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/><path d="M9.1 12.6c1.8-.3 3.3-1 4.5-2.1" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round"/><circle cx="15.5" cy="7.6" r="0.85" fill="currentColor"/>`,
  // aria2: clean dual-chevron high-speed download mark over a pill dock
  aria2: `<path d="M8.5 4.8 12 8.3l3.5-3.5" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" opacity="0.45"/><path d="M12 4.5v9.8" stroke="currentColor" stroke-width="1.75" stroke-linecap="round"/><path d="M7.2 9.8 12 14.6l4.8-4.8" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/><rect x="4.5" y="17" width="15" height="3.2" rx="1.6" fill="currentColor" fill-opacity="0.16" stroke="currentColor" stroke-width="1.55"/>`,
  // Iris: prismatic aperture eye with concentric lens ring & light sparkle
  trail: '<g stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><circle cx="5" cy="18" r="2.4"/><circle cx="19" cy="6" r="2.4"/><path d="M7.5 18H16a3 3 0 0 0 0-6H8a3 3 0 0 1 0-6h8.5"/></g>',
  iris: `<path d="M2.6 12C5 7.4 8.3 5.4 12 5.4s7 2 9.4 6.6c-2.4 4.6-5.7 6.6-9.4 6.6S5 16.6 2.6 12Z" fill="currentColor" fill-opacity="0.12" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round"/><circle cx="12" cy="12" r="4.1" fill="currentColor" fill-opacity="0.18" stroke="currentColor" stroke-width="1.55"/><circle cx="12" cy="12" r="1.65" fill="currentColor"/><path d="M12 7.9v1.3M12 14.8v1.3M7.9 12h1.3M14.8 12h1.3" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" opacity="0.65"/><path d="M18.6 4.2l.55 1.45 1.45.55-1.45.55-.55 1.45-.55-1.45-1.45-.55 1.45-.55Z" fill="currentColor"/>`,
  // Lumen: radiant diamond prism beacon with balanced optical rays
  lumen: `<path d="M12 5.2 17.6 12 12 18.8 6.4 12 12 5.2Z" fill="currentColor" fill-opacity="0.16" stroke="currentColor" stroke-width="1.65" stroke-linejoin="round"/><path d="M12 8.4 14.8 12 12 15.6 9.2 12 12 8.4Z" fill="currentColor" fill-opacity="0.32"/><circle cx="12" cy="12" r="1.35" fill="currentColor"/><path d="M12 2.4v1.5M12 20.1v1.5M2.4 12h1.5M20.1 12h1.5M5.2 5.2l1.1 1.1M17.7 17.7l1.1 1.1M18.8 5.2l-1.1 1.1M6.3 17.7l-1.1 1.1" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" opacity="0.72"/>`,
  // Mirage: reflective horizon ripples with luminous memory star & crescent
  mirage: `<path d="M14.4 12.2A5.2 5.2 0 0 1 9.1 5.1a5.6 5.6 0 1 0 7.2 7.1 5 5 0 0 1-1.9 0Z" fill="currentColor" fill-opacity="0.18" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round"/><path d="M16.8 4.1l.65 1.85 1.85.65-1.85.65-.65 1.85-.65-1.85-1.85-.65 1.85-.65Z" fill="currentColor"/><path d="M4 16.4c2.4-1.1 4.8 1.1 7.2 0s4.8 1.1 8.8 0" fill="none" stroke="currentColor" stroke-width="1.55" stroke-linecap="round"/><path d="M6.2 19.6c2.1-.8 4.1.8 6.2 0s3.8.8 5.6 0" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" opacity="0.58"/>`,
  // Legacy alias for Mirage
  dreaming: `<path d="M14.4 12.2A5.2 5.2 0 0 1 9.1 5.1a5.6 5.6 0 1 0 7.2 7.1 5 5 0 0 1-1.9 0Z" fill="currentColor" fill-opacity="0.18" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round"/><path d="M16.8 4.1l.65 1.85 1.85.65-1.85.65-.65 1.85-.65-1.85-1.85-.65 1.85-.65Z" fill="currentColor"/><path d="M4 16.4c2.4-1.1 4.8 1.1 7.2 0s4.8 1.1 8.8 0" fill="none" stroke="currentColor" stroke-width="1.55" stroke-linecap="round"/><path d="M6.2 19.6c2.1-.8 4.1.8 6.2 0s3.8.8 5.6 0" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" opacity="0.58"/>`,
  // Stella: crisp four-point companion star
  stella: `<path d="M12 2.4L14.35 9.65L21.6 12L14.35 14.35L12 21.6L9.65 14.35L2.4 12L9.65 9.65L12 2.4Z" fill="currentColor" fill-opacity="0.22" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round"/><circle cx="12" cy="12" r="2" fill="currentColor"/>`,
  // Galaxia: tilted dual-orbit star cluster with Stella star core & orbiting agents
  galaxia: `<ellipse cx="12" cy="12" rx="9.2" ry="4.6" transform="rotate(-28 12 12)" fill="none" stroke="currentColor" stroke-width="1.35" opacity="0.55"/><ellipse cx="12" cy="12" rx="8.6" ry="3.8" transform="rotate(34 12 12)" fill="none" stroke="currentColor" stroke-width="1.2" stroke-dasharray="3 2.5" opacity="0.42"/><path d="M12 6.8l1.25 3.95L17.2 12l-3.95 1.25L12 17.2l-1.25-3.95L6.8 12l3.95-1.25Z" fill="currentColor" fill-opacity="0.24" stroke="currentColor" stroke-width="1.45" stroke-linejoin="round"/><circle cx="19.2" cy="7.4" r="1.5" fill="currentColor"/><circle cx="4.8" cy="16.4" r="1.35" fill="currentColor" opacity="0.88"/><circle cx="18.1" cy="16.8" r="1.15" fill="currentColor" opacity="0.72"/>`,
  // Spark: kinetic twin-spark flash with predictive velocity arc
  spark: `<path d="M11.6 3.2 13.4 9l5.8 1.8-5.8 1.8-1.8 5.8-1.8-5.8L4 10.8 9.8 9Z" fill="currentColor" fill-opacity="0.2" stroke="currentColor" stroke-width="1.55" stroke-linejoin="round"/><path d="M18.2 14.4l.75 2.05 2.05.75-2.05.75-.75 2.05-.75-2.05-2.05-.75 2.05-.75Z" fill="currentColor"/><path d="M5.2 18.6c2.1.7 4.4.6 6.4-.3" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-dasharray="2.2 2.2" opacity="0.68"/>`,
  // Legacy alias for Spark
  predict: `<path d="M11.6 3.2 13.4 9l5.8 1.8-5.8 1.8-1.8 5.8-1.8-5.8L4 10.8 9.8 9Z" fill="currentColor" fill-opacity="0.2" stroke="currentColor" stroke-width="1.55" stroke-linejoin="round"/><path d="M18.2 14.4l.75 2.05 2.05.75-2.05.75-.75 2.05-.75-2.05-2.05-.75 2.05-.75Z" fill="currentColor"/><path d="M5.2 18.6c2.1.7 4.4.6 6.4-.3" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-dasharray="2.2 2.2" opacity="0.68"/>`,
  // Local LLM: compute chip / neural core mark with perimeter pins
  "local-llm": `<rect x="6.5" y="6.5" width="11" height="11" rx="2.4" fill="currentColor" fill-opacity="0.16" stroke="currentColor" stroke-width="1.65"/><rect x="9.6" y="9.6" width="4.8" height="4.8" rx="1" fill="currentColor" fill-opacity="0.38" stroke="currentColor" stroke-width="1.3"/><path d="M9.5 3.2v3.3M14.5 3.2v3.3M9.5 17.5v3.3M14.5 17.5v3.3M3.2 9.5h3.3M3.2 14.5h3.3M17.5 9.5h3.3M17.5 14.5h3.3" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>`,
};

export function glyph(icon, size = 18) {
  if (Object.hasOwn(customLogos, icon)) {
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" aria-hidden="true">${customLogos[icon]}</svg>`;
  }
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
    p.length > 200 ||
    p.includes("\\") ||
    p.includes("%") ||
    p.startsWith("/")
  )
    return false;
  if (!p.split("/").every((seg) => seg && seg !== "." && seg !== ".." && /^[a-zA-Z0-9._-]+$/.test(seg)))
    return false;
  return /\.(?:js|mjs|css|json|svg|txt)$/i.test(p);
}

function parseFields(raw) {
  if (raw === undefined) return [];
  if (!Array.isArray(raw) || raw.length > 32) throw Error("fields 最多 32 项");
  const seen = new Set();
  return raw.map((f) => {
    const key = typeof f?.key === "string" && /^[a-zA-Z][\w]{0,39}$/.test(f.key) ? f.key : null;
    const types = ["text", "url", "number", "password", "checkbox"];
    if (!key || seen.has(key) || !types.includes(f.type) || typeof f.label !== "string" || !f.label)
      throw Error("fields 包含无效字段定义");
    seen.add(key);
    const def = f.type === "checkbox" ? Boolean(f.default) : f.type === "number" ? Number(f.default) || 0 : String(f.default ?? "");
    const out = { key, label: f.label.slice(0, 60), type: f.type, default: def };
    if (f.type === "number" && typeof f.min === "number") out.min = f.min;
    if (f.type === "number" && typeof f.max === "number") out.max = f.max;
    if (f.reloadOnChange) out.reloadOnChange = true;
    return out;
  });
}

function buildCodePackage(data, sourceText, opts) {
  const entry = data.entry ?? (typeof data.code === "string" ? "index.js" : "");
  if (!isSafeRelPath(entry) || !/\.(?:js|mjs)$/i.test(entry)) throw Error("代码插件 entry 必须是包内 .js 或 .mjs 路径");
  const files = {};
  if (data.files !== undefined) {
    if (!data.files || typeof data.files !== "object" || Array.isArray(data.files)) throw Error("files 必须是路径到文本的对象");
    for (const [k, v] of Object.entries(data.files)) {
      if (!isSafeRelPath(k) || typeof v !== "string") throw Error("插件文件包含非法路径或非文本内容：" + k);
      files[k] = v;
    }
  }
  if (typeof data.code === "string") {
    if (data.code.length > 2 * 1024 * 1024) throw Error("入口代码不能超过 2 MB");
    files[entry] = data.code;
  }
  const keys = Object.keys(files);
  if (!keys.length || keys.length > 64 || !Object.hasOwn(files, entry)) throw Error("代码插件需要包含入口文件 entry");
  let total = 0;
  for (const k of keys) {
    const size = new TextEncoder().encode(files[k]).length;
    if (size > 2 * 1024 * 1024) throw Error("单个插件文件不能超过 2 MB：" + k);
    total += size;
  }
  if (total > CODE_PACKAGE_LIMIT) throw Error("代码插件总体积不能超过 8 MB");
  if (data.style !== undefined && (!isSafeRelPath(data.style) || !data.style.endsWith(".css"))) {
    throw Error("style 必须是包内 .css 相对路径");
  }
  const granted = Array.isArray(data.permissions) && data.permissions.length ? [...new Set(data.permissions)] : ["view"];
  for (const p of granted) {
    if (p === "native" || !Object.hasOwn(permissions, p)) throw Error("本地代码插件不能声明权限 " + p);
  }
  const services = data.services === undefined ? [] : data.services;
  if (!Array.isArray(services) || services.length > 32 || services.some((s) => typeof s !== "string" || !/^[a-zA-Z][\w]{1,60}$/.test(s)))
    throw Error("services 声明无效");
  const fields = parseFields(data.fields);
  const manifest = validateManifest({
    id: data.id,
    apiVersion: data.apiVersion,
    name: string(data.name, 60),
    description: string(data.description, 400),
    author: data.author ? string(data.author) : "本地插件",
    version: string(data.version, 40),
    icon: Object.hasOwn(icons, data.icon) ? data.icon : "blocks",
    accent: "violet",
    category: data.category ? string(data.category, 30) : "本地",
    permissions: granted,
    fields,
    services,
  });
  const baseUrl = typeof opts.baseUrl === "string" ? opts.baseUrl : "";
  const entryUrl = baseUrl ? baseUrl + entry : "";
  const styleUrl = baseUrl && data.style ? baseUrl + data.style : undefined;
  return {
    manifest,
    actions: [],
    entry,
    files,
    runtime: true,
    source: JSON.stringify(data),
    local: true,
    style: styleUrl,
    load: async () => {
      if (!entryUrl) throw Error("插件代码尚未安装到本机存储，请重新导入安装");
      const mod = await import(entryUrl);
      if (typeof mod?.activate !== "function") throw Error("插件入口必须导出 activate(ctx)");
      return {
        activate: (ctx) => mod.activate(ctx),
      };
    },
  };
}
  let data;
  try {
    data = JSON.parse(text);
  } catch {
    throw Error("无法读取 JSON 插件清单");
  }
  plain(data, [
    "id", "name", "version", "apiVersion", "description", "author", "icon", "actions", "notes",
    "entry", "code", "files", "permissions", "fields", "services", "style", "category",
  ]);
  const hasCode =
    typeof data.code === "string" || data.files !== undefined || typeof data.entry === "string";
  if (hasCode) return buildCodePackage(data, text, opts);
  if (byteLen > PACKAGE_LIMIT) throw Error("本地工具清单不能超过 128 KB，大代码请放入代码插件包");
  if (!Array.isArray(data.actions) || data.actions.length > 32 || (!data.actions.length && !data.notes))
    throw Error("需要操作或便签，操作最多 32 个");
  if (data.notes !== undefined && typeof data.notes !== "boolean") throw Error("notes 应为布尔值");
  const granted = new Set(["view", "search", "commands"]);
  if (data.notes) granted.add("storage");
  const actions = data.actions.map((a) => {
    if (a?.type === "open" && typeof a.target === "string" && Object.hasOwn(targets, a.target)) {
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
