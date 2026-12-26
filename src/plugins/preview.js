// A standalone browser preview uses only fixtures and stores no plaintext keys.
import { bundled } from "./registry.js";
const key = "hub.plugins.preview.v1";
const entries = new Map();
let saved = {};
try {
  saved = JSON.parse(localStorage.getItem(key) || "{}") || {};
} catch {}
for (const { manifest: m } of bundled) {
  if (!m.permissions.includes("native")) continue;
  const settings = {};
  for (const field of m.fields || []) {
    if (field.type === "password") settings[field.presence] = !!field.defaultConfigured;
    else settings[field.key] = field.default;
  }
  const old = saved[m.id];
  entries.set(m.id, {
    id: m.id,
    apiVersion: m.apiVersion,
    commands: m.commands,
    enabled: old?.enabled ?? !m.defaultDisabled,
    settings: { ...settings, ...old?.settings },
  });
}

export async function invokePreview(cmd, { id, command, params = {}, enabled, settings }) {
  if (cmd === "plugin_list") return structuredClone([...entries.values()]);
  const plugin = bundled.find((p) => p.manifest.id === id);
  const entry = entries.get(id);
  if (!entry || !plugin) throw Error("未注册的插件");
  if (cmd === "plugin_configure") {
    const next = structuredClone(entry);
    if (typeof enabled === "boolean") next.enabled = enabled;
    for (const field of plugin.manifest.fields || []) {
      if (field.type === "password") {
        if (settings?.url && settings.url !== entry.settings.url) next.settings[field.presence] = false;
        if (Object.hasOwn(settings || {}, field.key)) next.settings[field.presence] = !!settings[field.key];
      } else if (Object.hasOwn(settings || {}, field.key)) next.settings[field.key] = settings[field.key];
    }
    const persisted = { ...saved, [id]: { enabled: next.enabled, settings: next.settings } };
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
