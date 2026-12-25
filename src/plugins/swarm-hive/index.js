// Hub Plugin API v1 entry for Swarm / Hive multi-agent collaboration.

function toBool(value, fallback = true) {
  if (typeof value === "boolean") return value;
  const s = String(value ?? "").trim().toLowerCase();
  if (s === "true" || s === "1" || s === "on" || s === "yes") return true;
  if (s === "false" || s === "0" || s === "off" || s === "no") return false;
  return fallback;
}

export function activate(ctx) {
  const showTopbarButton = () => toBool(ctx.settings.get().showTopbarButton, true);
  const enableSlashCommand = () => toBool(ctx.settings.get().enableSlashCommand, true);

  const updateStatus = () => {
    const parts = [];
    if (showTopbarButton()) parts.push("顶栏入口已开启");
    if (enableSlashCommand()) parts.push("/swarm 命令已开启");
    ctx.status("active", parts.length ? parts.join(" · ") : "Swarm 协作服务运行中");
  };

  ctx.services.provide("swarm", {
    isEnabled: () => true,
    showTopbarButton,
    enableSlashCommand,
    open: () => ctx.workspace.open("swarm"),
  });

  ctx.commands.register("open", "打开 Swarm 协作面板", () => {
    ctx.workspace.open("swarm");
  });
  ctx.commands.register("toggle-topbar", "切换对话顶栏 Swarm 入口", async () => {
    const next = !showTopbarButton();
    await ctx.settings.update({ showTopbarButton: next ? "true" : "false" });
  });
  ctx.commands.register("settings", "配置 Swarm 插件", () => ctx.settings.open());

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
