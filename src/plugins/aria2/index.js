import { createState, initAria2View } from "./view.js";

export function activate(ctx) {
  const state = createState();
  const view = initAria2View(ctx, state);
  ctx.metric("aria2 ↓", "--");
  ctx.commands.register("add", "添加下载", () => {
    ctx.open();
    view.focus();
  });
  ctx.commands.register("refresh", "刷新下载列表", ctx.refresh);
  ctx.commands.register("settings", "配置下载服务", ctx.settings.open);
  ctx.search((query) =>
    [...state.active, ...state.waiting, ...state.stopped]
      .filter((t) => [t.name, t.status, t.dir].join(" ").toLowerCase().includes(query))
      .map((t) => ({
        kind: "aria2 下载",
        title: t.name,
        sub: `${t.status} · ${Number(t.progress_pct || 0).toFixed(1)}%`,
      })),
  );
  ctx.services.provide("downloads", {
    name: ctx.manifest.name,
    open: ctx.open,
    refresh: ctx.refresh,
    get online() {
      return state.online;
    },
    summary() {
      return state.online
        ? `在线 (下载中 ${state.stat.num_active}, 等待 ${state.stat.num_waiting}, 默认目录: ${ctx.settings.get().dir || "默认"})`
        : "离线";
    },
    async add(uri, options = {}) {
      const id = await ctx.call("addUri", { uri, dir: options.dir, split: options.split });
      await ctx.refresh();
      return id;
    },
  });
  return { refresh: view.refresh, poll: () => (state.stat.num_active > 0 ? 1200 : 2500) };
}
