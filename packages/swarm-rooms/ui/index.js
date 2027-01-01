// Hub Plugin API v2 entry for multi-agent Swarm Rooms (group chat).
import { parseBoolSetting as toBool } from "astrism/scripts/plugins/packages.js";

export function activate(ctx) {
  const showSidebarList = () => toBool(ctx.settings.get().showSidebarList, true);
  const defaultRelay = () => toBool(ctx.settings.get().defaultRelay, true);

  const updateStatus = () => {
    const parts = [];
    if (showSidebarList()) parts.push("侧栏列表已开启");
    parts.push(defaultRelay() ? "默认接力开启" : "默认接力关闭");
    ctx.status("active", parts.join(" · "));
  };

  ctx.services.provide("swarm-rooms", {
    isEnabled: () => true,
    showSidebarList,
    defaultRelay,
    openNewRoom: () => ctx.workspace.open("swarmRooms"),
  });

  ctx.commands.register("new-room", "新建多代理群聊", () => {
    ctx.workspace.open("swarmRooms");
  });
  ctx.commands.register("settings", "配置多代理群聊插件", () => ctx.settings.open());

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
