import { createState, initAria2View } from "./view.js";

export function activate(ctx) {
  const state = createState();
  const view = initAria2View(ctx, state);
  ctx.metric("aria2 ↓", "--");
  ctx.commands.register("add", "新建下载任务", () => {
    ctx.open();
    view.openNewModal();
  });
  ctx.commands.register("history", "查看下载历史", () => {
    ctx.open();
    view.openHistory();
  });
  ctx.commands.register("refresh", "刷新下载列表", ctx.refresh);
  ctx.commands.register("settings", "配置下载服务", ctx.settings.open);
  ctx.search((query) => {
    const live = [...state.active, ...state.waiting, ...state.stopped];
    const seen = new Set(live.map((t) => t.gid));
    const liveHits = live
      .filter((t) => [t.name, t.status, t.dir, t.uri].join(" ").toLowerCase().includes(query))
      .map((t) => ({
        kind: "aria2 下载",
        title: t.name,
        sub: `${t.status} · ${Number(t.progress_pct || 0).toFixed(1)}%`,
      }));
    const historyHits = (state.history || [])
      .filter((h) => !seen.has(h.gid))
      .filter((h) => [h.name, h.status, h.dir, h.uri].join(" ").toLowerCase().includes(query))
      .slice(0, 12)
      .map((h) => ({
        kind: "aria2 历史",
        title: h.name,
        sub: `${h.status} · ${h.dir || "默认目录"}`,
        run: () => {
          ctx.open();
          view.openHistory(h.name);
        },
      }));
    return [...liveHits, ...historyHits];
  });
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
      const id = await ctx.call("addUri", {
        uri,
        dir: options.dir,
        split: options.split,
        out: options.out,
        max_download_limit: options.max_download_limit,
        headers: options.headers,
        pause: options.pause,
      });
      await ctx.refresh();
      return id;
    },
  });
  return { refresh: view.refresh, poll: () => (state.stat.num_active > 0 ? 1200 : 2500) };
}
