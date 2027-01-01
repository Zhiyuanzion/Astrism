import { createState, initMagpieView } from "./view.js";
import { telemetry } from "./telemetry.js";

export function activate(ctx) {
  const state = createState();
  const view = initMagpieView(ctx, state);
  ctx.commands.register("refresh", "刷新额度和模型", ctx.refresh);
  ctx.commands.register("librarySync", "同步 Magpie 资源库到接入 Agent", view.syncLibrary);
  ctx.commands.register("settings", "配置模型网关", ctx.settings.open);
  ctx.metric("最低额度", "--");
  ctx.search((query) =>
    state.items
      .filter((item) =>
        [item.display_name, item.provider, item.account, item.plan].join(" ").toLowerCase().includes(query),
      )
      .map((item) => ({
        kind: "Magpie 额度",
        title: `${item.display_name || item.provider} · ${item.account}`,
        sub: item.min_remaining_pct == null ? item.status : `最低剩余 ${item.min_remaining_pct.toFixed(0)}%`,
      })),
  );
  ctx.services.provide("agentTelemetry", telemetry(ctx, state));
  return { refresh: view.refresh, poll: 30000 };
}
