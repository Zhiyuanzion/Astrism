// Hub Plugin API v1 entry for Stella personal assistant workspace.
import { api } from "../../scripts/api.js";
import { parseBoolSetting as toBool } from "../../scripts/plugins/packages.js";
import { applyStellaStateSnapshot } from "../../scripts/views/stella-shared.js";

function toMode(value) {
  return String(value ?? "").trim().toLowerCase() === "chat" ? "chat" : "work";
}

export function activate(ctx) {
  const showSidebarCard = () => toBool(ctx.settings.get().showSidebarCard, true);
  const defaultMode = () => toMode(ctx.settings.get().defaultMode);

  const updateStatus = () => {
    const parts = [defaultMode() === "chat" ? "默认 Chat 模式" : "默认 Work 模式"];
    if (showSidebarCard()) parts.push("侧栏入口已开启");
    ctx.status("active", parts.join(" · "));
  };

  ctx.services.provide("stella", {
    isEnabled: () => true,
    showSidebarCard,
    defaultMode,
    open: () => ctx.workspace.open("stella"),
  });

  ctx.commands.register("open", "打开 Stella 对话", () => {
    ctx.workspace.open("stella");
  });
  ctx.commands.register("clear-chat", "清空 Stella 当前对话", async () => {
    applyStellaStateSnapshot(await api.stellaClearChat());
  });
  ctx.commands.register("clear-memories", "清空 Stella 全部长期记忆", async () => {
    applyStellaStateSnapshot(await api.stellaClearMemories());
  });
  ctx.commands.register("settings", "配置 Stella 助手插件", () => ctx.settings.open());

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
