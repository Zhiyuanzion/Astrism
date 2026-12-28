// Hub Plugin API v1 entry for Galaxia multi-agent cluster & Dispersion collaboration.

function toBool(value, fallback = true) {
  if (typeof value === "boolean") return value;
  const s = String(value ?? "").trim().toLowerCase();
  if (s === "true" || s === "1" || s === "on" || s === "yes") return true;
  if (s === "false" || s === "0" || s === "off" || s === "no") return false;
  return fallback;
}

function toDispersionMode(value) {
  const s = String(value ?? "").trim().toLowerCase();
  return s === "auto" ? "auto" : "confirm";
}

export function activate(ctx) {
  const showTopbarButton = () => toBool(ctx.settings.get().showTopbarButton, true);
  const enableSlashCommand = () => toBool(ctx.settings.get().enableSlashCommand, true);
  const defaultDispersionMode = () => toDispersionMode(ctx.settings.get().defaultDispersionMode);
  const setDefaultDispersionMode = (mode) =>
    ctx.settings.update({ defaultDispersionMode: toDispersionMode(mode) });

  const updateStatus = () => {
    const parts = [];
    parts.push(defaultDispersionMode() === "auto" ? "全自动色散" : "确认后色散");
    if (showTopbarButton()) parts.push("顶栏入口已开启");
    if (enableSlashCommand()) parts.push("/galaxia 已开启");
    ctx.status("active", parts.length ? parts.join(" · ") : "Galaxia 集群服务运行中");
  };

  ctx.services.provide("galaxia", {
    isEnabled: () => true,
    showTopbarButton,
    enableSlashCommand,
    defaultDispersionMode,
    setDefaultDispersionMode,
    open: () => ctx.workspace.open("galaxia"),
  });

  ctx.commands.register("open", "打开 Galaxia 实时协作面板", () => {
    ctx.workspace.open("galaxia");
  });
  ctx.commands.register("toggle-topbar", "切换对话顶栏 Galaxia 入口", async () => {
    const next = !showTopbarButton();
    await ctx.settings.update({ showTopbarButton: next ? "true" : "false" });
  });
  ctx.commands.register("toggle-dispersion", "切换默认 Dispersion 色散模式", async () => {
    const next = defaultDispersionMode() === "auto" ? "confirm" : "auto";
    await setDefaultDispersionMode(next);
  });
  ctx.commands.register("settings", "配置 Galaxia 集群插件", () => ctx.settings.open());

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
