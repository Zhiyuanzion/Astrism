import { createState, initMagpieView } from "./view.js";
import { telemetry } from "./telemetry.js";

export function activate(ctx) {
  const state = createState();
  let pending;
  function loadModels() {
    if (!pending)
      pending = ctx
        .call("models")
        .then((rows) => {
          if (!Array.isArray(rows)) throw Error("模型目录无效");
          state.models = rows;
          state.modelsFetchedAtMs = Date.now();
          return rows;
        })
        .finally(() => {
          pending = null;
        });
    return pending;
  }
  const view = initMagpieView(ctx, state, loadModels);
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
  ctx.services.provide("modelGateway", {
    name: ctx.manifest.name,
    open: ctx.open,
    refresh: ctx.refresh,
    loadModels,
    get online() {
      return state.online;
    },
    get models() {
      return state.models;
    },
    summary() {
      return (
        state.items
          .filter((x) => x.enabled !== false && !x.error && x.min_remaining_pct != null)
          .slice(0, 10)
          .map((x) => `${x.display_name || x.provider} ${x.min_remaining_pct.toFixed(0)}%`)
          .join(" | ") || "暂无数据"
      );
    },
  });
  return { refresh: view.refresh, poll: 30000 };
}
