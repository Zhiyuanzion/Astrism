// Hub Plugin API v2 entry for Iris (3-tier visualization service: Light / Standard / Boost).
import { IRIS_TIERS, hasMarkup, normalizeTier } from "./compiler.js";
import { renderMarkdownWithUi, renderBoostArtifact } from "./renderer.js";
import { hydrateContainer, loadWidgetState, saveWidgetState } from "./runtime.js";

const TIER_LABELS = {
  light: "Light",
  standard: "Standard",
  boost: "Boost",
};

function toBool(value, fallback = true) {
  if (typeof value === "boolean") return value;
  const s = String(value ?? "").trim().toLowerCase();
  if (s === "true" || s === "1" || s === "on" || s === "yes") return true;
  if (s === "false" || s === "0" || s === "off" || s === "no") return false;
  return fallback;
}

export async function activate(ctx) {
  const migratedKey = "hub.plugin.iris.nativeSettingsMigrated";
  let migrated = false;
  try { migrated = localStorage.getItem(migratedKey) === "1"; } catch {}
  if (!migrated) {
    let legacy = null;
    try { legacy = JSON.parse(localStorage.getItem("hub.plugin.iris.settings") || "null"); } catch {}
    if (legacy?.settings && typeof legacy.settings === "object") {
      const patch = {};
      if (["light", "standard", "boost"].includes(legacy.settings.tier)) patch.tier = legacy.settings.tier;
      if (typeof legacy.settings.enableInChat === "boolean") patch.enableInChat = legacy.settings.enableInChat;
      if (typeof legacy.settings.allowJsonFence === "boolean") patch.allowJsonFence = legacy.settings.allowJsonFence;
      if (Object.keys(patch).length) await ctx.settings.update(patch);
    }
    try { localStorage.setItem(migratedKey, "1"); } catch {}
  }

  const isChatEnabled = () => toBool(ctx.settings.get().enableInChat, true);
  const allowJsonFence = () => toBool(ctx.settings.get().allowJsonFence, true);
  const getTier = () => normalizeTier(ctx.settings.get().tier, "standard");

  const setTier = async (nextTier) => {
    const normalized = normalizeTier(nextTier, getTier());
    await ctx.settings.update({ tier: normalized });
    return normalized;
  };

  const updateStatus = () => {
    const enabled = isChatEnabled();
    const tierLabel = TIER_LABELS[getTier()] || "Standard";
    ctx.status("active", enabled ? `对话流 Iris 已就绪 · ${tierLabel}` : `对话流渲染已关闭 · ${tierLabel}`);
  };

  ctx.services.provide("iris", {
    isChatEnabled,
    getTier,
    setTier,
    hasMarkup,
    renderMarkdown(raw, options = {}) {
      return renderMarkdownWithUi(raw, {
        streaming: Boolean(options.streaming),
        renderMarkdown: options.renderMarkdown,
        allowJsonFence: options.allowJsonFence ?? allowJsonFence(),
        tier: options.tier ? normalizeTier(options.tier, getTier()) : getTier(),
        sessionId: options.sessionId || "",
        widgetId: options.widgetId || "",
        maxNodes: options.maxNodes,
        showWarnings: options.showWarnings,
      });
    },
    renderBoostHtml(html, options = {}) {
      return renderBoostArtifact(html, {
        ...options,
        tier: options.tier ? normalizeTier(options.tier, getTier()) : getTier(),
      });
    },
    hydrate(container, options = {}) {
      return hydrateContainer(container, {
        signal: options.signal ?? ctx.signal,
        tier: options.tier ? normalizeTier(options.tier, getTier()) : getTier(),
        sessionId: options.sessionId || "",
        widgetId: options.widgetId || "",
        copyText: options.copyText ?? ((text) => ctx.copy(text)),
        onAction: options.onAction,
        onStateChange: options.onStateChange,
        onSwitchTier: options.onSwitchTier ?? ((next) => setTier(next)),
        getTheme: options.getTheme,
      });
    },
    loadWidgetState,
    saveWidgetState,
  });

  ctx.commands.register("toggle-chat", "切换对话流 Iris 渲染", async () => {
    const next = !isChatEnabled();
    await ctx.settings.update({ enableInChat: next });
  });

  ctx.commands.register("cycle-tier", "切换 Iris 档位（Light / Standard / Boost）", async () => {
    const cur = getTier();
    const next = IRIS_TIERS[(IRIS_TIERS.indexOf(cur) + 1) % IRIS_TIERS.length];
    await setTier(next);
  });

  ctx.commands.register("settings", "配置 Iris 可视化", () => ctx.settings.open());

  ctx.settings.onChange(() => {
    updateStatus();
    ctx.changed();
  });

  updateStatus();

  return {
    refresh: () => updateStatus(),
    dispose: () => {},
  };
}
