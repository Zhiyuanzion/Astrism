// A standalone browser preview uses only fixtures and stores no plaintext keys.
import { bundled, hydrateManagedAgent } from "./registry.js";
const key = "hub.plugins.preview.v1";
const entries = new Map();
let saved = {};
try {
  saved = JSON.parse(localStorage.getItem(key) || "{}") || {};
} catch {}
function applyDefaults(entry, listing) {
  const plugin = hydrateManagedAgent(listing, entry);
  for (const field of plugin.manifest.fields || []) {
    if (field.type === "password") entry.settings[field.presence] ??= !!field.defaultConfigured;
    else entry.settings[field.key] ??= field.default;
  }
}
for (const listing of bundled) {
  const m = listing.manifest;
  if (!m.permissions.includes("native")) continue;
  const old = saved[m.id];
  const downloadable = listing.managed === true;
  const installed = !downloadable || old?.installed === true && Boolean(old.agentPackage?.definition);
  const entry = {
    id: m.id,
    downloadable,
    installed,
    packageVersion: installed && downloadable ? old.agentPackage.version : null,
    agentPackage: installed && downloadable ? old.agentPackage : null,
    apiVersion: m.apiVersion,
    commands: m.commands,
    enabled: installed && (old?.enabled ?? !m.defaultDisabled),
    settings: { ...old?.settings },
  };
  applyDefaults(entry, listing);
  entries.set(m.id, entry);
}

export async function invokePreview(cmd, { id, command, params = {}, enabled, settings }) {
  if (cmd === "plugin_list") return structuredClone([...entries.values()]);
  const listing = bundled.find((p) => p.manifest.id === id);
  const entry = entries.get(id);
  if (!entry || !listing) throw Error("未注册的插件");
  const plugin = hydrateManagedAgent(listing, entry);
  if (["plugin_configure", "plugin_agent_install", "plugin_agent_uninstall"].includes(cmd)) {
    const next = structuredClone(entry);
    if (cmd !== "plugin_configure") {
      if (!entry.downloadable) throw Error("该插件无需下载");
      // Preview downloads the same versioned, non-executable adapter manifest.
      if (cmd === "plugin_agent_install") {
        const manifest = await fetch(`https://raw.githubusercontent.com/Zhiyuanzion/Astrism/main/market/${id}/package-v1.json`).then(r => {
          if (!r.ok) throw Error("读取适配器清单失败");
          return r.json();
        });
        if (manifest.id !== id || manifest.apiVersion !== entry.apiVersion
          || manifest.agent !== listing.catalog.key || manifest.bridge !== "astrism-managed"
          || !Array.isArray(manifest.definition?.fields) || !Array.isArray(manifest.definition?.permissions))
          throw Error("适配器清单版本不匹配");
        next.agentPackage = manifest;
        next.packageVersion = manifest.version;
        next.installed = next.enabled = true;
        applyDefaults(next, listing);
      } else {
        next.packageVersion = null;
        next.agentPackage = null;
        next.installed = next.enabled = false;
      }
    } else if (!entry.installed) throw Error("请先下载此适配器");
    if (typeof enabled === "boolean") next.enabled = enabled;
    for (const field of plugin.manifest.fields || []) {
      if (field.type === "password") {
        if (settings?.url && settings.url !== entry.settings.url) next.settings[field.presence] = false;
        if (Object.hasOwn(settings || {}, field.key)) next.settings[field.presence] = !!settings[field.key];
      } else if (Object.hasOwn(settings || {}, field.key)) next.settings[field.key] = settings[field.key];
    }
    const persisted = { ...saved, [id]: { installed: next.installed, agentPackage: next.agentPackage, enabled: next.enabled, settings: next.settings } };
    localStorage.setItem(key, JSON.stringify(persisted));
    saved = persisted;
    entries.set(id, next);
    return structuredClone(next);
  }
  if (!entry.enabled || !entry.commands.includes(command)) throw Error("插件已停用或命令不可用");
  if (!plugin.preview) return {};
  try {
    const module = await plugin.preview();
    const result = module.preview(command, { ...entry.settings, ...params });
    return structuredClone(result);
  } catch (err) {
    if (err?.message === "预览不支持此命令") throw err;
    if (command === "quotas") return { items: [], lowest_remaining_pct: null, usage: null, fetched_at_ms: Date.now() };
    if (command === "history") return { items: [], rows: [], raw: [] };
    if (command === "models" || command === "test") return [];
    return {};
  }
}
