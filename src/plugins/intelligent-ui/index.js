// Hub Plugin API v1 entry for Intelligent UI (headless chat-rendering service).
import { hasMarkup } from "./compiler.js";
import { renderMarkdownWithUi } from "./renderer.js";
import { hydrateContainer } from "./runtime.js";

function toBool(value, fallback = true) {
  if (typeof value === "boolean") return value;
  const s = String(value ?? "").trim().toLowerCase();
  if (s === "true" || s === "1" || s === "on" || s === "yes") return true;
  if (s === "false" || s === "0" || s === "off" || s === "no") return false;
  return fallback;
}

export function activate(ctx) {
  const isChatEnabled = () => toBool(ctx.settings.get().enableInChat, true);
  const allowJsonFence = () => toBool(ctx.settings.get().allowJsonFence, true);

  const updateStatus = () => {
    const enabled = isChatEnabled();
    ctx.status("active", enabled ? "对话流声明式 UI 已就绪" : "对话流渲染已关闭");
  };

  // Shared service contract consumed by Herdr chat flow.
  // Automatically unregistered by host when plugin is disabled.
  ctx.services.provide("intelligentUi", {
    isChatEnabled,
    hasMarkup,
    renderMarkdown(raw, options = {}) {
      return renderMarkdownWithUi(raw, {
        streaming: Boolean(options.streaming),
        renderMarkdown: options.renderMarkdown,
        allowJsonFence: options.allowJsonFence ?? allowJsonFence(),
      });
    },
    hydrate(container, options = {}) {
      return hydrateContainer(container, {
        signal: options.signal ?? ctx.signal,
        copyText: options.copyText ?? ((text) => ctx.copy(text)),
        onAction: options.onAction,
        onStateChange: options.onStateChange,
      });
    },
  });

  ctx.commands.register("toggle-chat", "切换 Herdr 对话流渲染", async () => {
    const next = !isChatEnabled();
    await ctx.settings.update({ enableInChat: next ? "true" : "false" });
  });
  ctx.commands.register("settings", "配置 Intelligent UI", () => ctx.settings.open());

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
