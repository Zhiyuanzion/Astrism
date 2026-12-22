// Local packages are data, rendered with textContent. They never supply code,
// CSS, URLs, IPC method names, or references to another plugin's storage.
export const API_VERSION = 1;
export const ID = /^[a-z][a-z0-9-]{1,47}$/;
export const reserved = new Set(["herdr", "settings", "plugins", "swarm", "constructor", "prototype"]);
export const PACKAGE_LIMIT = 128 * 1024;
export const targets = {
  workspace: "工作区",
  swarm: "Swarm",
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
  return m;
}

export function parsePackage(text) {
  if (new TextEncoder().encode(text).length > PACKAGE_LIMIT) throw Error("本地插件清单不能超过 128 KB");
  let data;
  try {
    data = JSON.parse(text);
  } catch {
    throw Error("无法读取 JSON 插件清单");
  }
  plain(data, ["id", "name", "version", "apiVersion", "description", "author", "icon", "actions", "notes"]);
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
