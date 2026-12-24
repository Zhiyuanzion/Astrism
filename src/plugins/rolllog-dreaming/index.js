// Hub Plugin API v1 entry for RollLog-Dreaming.
import { subscribeStore } from "../../scripts/store.js";
import { createState, initDreamingView } from "./view.js";

export async function activate(ctx) {
  const state = createState();
  const view = initDreamingView(ctx, state);

  ctx.metric("记忆", "--");

  ctx.commands.register("dream", "立即执行一次 RollLog 做梦巩固", async () => {
    ctx.open();
    await view.runDreamNow({ force: true, prefer_llm: true });
  });
  ctx.commands.register("agents", "配置跨 Agent 统一记忆与注入开关", () => {
    ctx.open();
    view.openAgentsTab();
  });
  ctx.commands.register("refresh", "刷新 RollLog-Dreaming 记忆状态", ctx.refresh);
  ctx.commands.register("settings", "配置 RollLog-Dreaming", ctx.settings.open);

  ctx.search((query) => {
    const hits = [];
    for (const item of state.data.items || []) {
      const hay = `${item.category} ${item.scope || "global"} ${item.temporal_state} ${item.content} ${(item.sources || []).join(" ")}`.toLowerCase();
      if (hay.includes(query)) {
        hits.push({
          kind: "RollLog 记忆",
          title: item.content.slice(0, 64),
          sub: `${item.scope === "global" || !item.scope ? "跨 Agent 统一" : `专属:${item.scope}`} · ${item.category}${item.pinned ? " · 置顶" : ""}`,
          run: () => ctx.open(),
        });
      }
      if (hits.length >= 12) break;
    }
    return hits;
  });

  // Shared service consumed by Orchestrator (Nexus) to delegate memory cloud,
  // list, and CRUD operations directly to RollLog-Dreaming when takeover is on.
  ctx.services.provide("memoryDreaming", {
    name: ctx.manifest.name,
    open: ctx.open,
    openAgents: () => {
      ctx.open();
      view.openAgentsTab();
    },
    refresh: ctx.refresh,
    dreamNow: (opts) => view.runDreamNow(opts),
    isTakingOverNexus: () => Boolean(state.data.takeover_nexus),
    isUnifiedMemory: () => Boolean(state.data.unified_memory),
    getSnapshot: () => structuredClone(state.data),
    async upsertItem(params) {
      const next = await ctx.call("upsertItem", params);
      view.applySnapshot(next);
      return next;
    },
    async togglePin(id) {
      const next = await ctx.call("togglePin", { id });
      view.applySnapshot(next);
      return next;
    },
    async deleteItem(id) {
      const next = await ctx.call("deleteItem", { id });
      view.applySnapshot(next);
      return next;
    },
    async saveSummary(summary_md) {
      const next = await ctx.call("saveSummary", { summary_md });
      view.applySnapshot(next);
      return next;
    },
    summary() {
      const d = state.data;
      const stats = d.stats || {};
      const applied = stats.applied_agent_count ?? (d.agents_catalog || []).filter((a) => a.enabled).length;
      const total = stats.total_agent_count ?? (d.agents_catalog || []).length;
      return `${d.takeover_nexus ? "RollLog-Dreaming 接管中" : "RollLog-Dreaming 就绪"}（${d.unified_memory ? "跨 Agent 统一" : "按 Agent 隔离"} · 活跃 ${stats.active_items || 0} 条 · 覆盖 ${applied}/${total}）`;
    },
  });

  ctx.settings.onChange(() => {
    void view.refresh();
  });

  // Refresh the reused gateway model picker whenever Magpie loads or updates models.
  const unsubStore = subscribeStore((topic) => {
    if (topic === "plugin:modelGateway" || topic === "plugins" || topic === "nexus") {
      view.refreshModelPicker();
    }
  });
  ctx.onDispose(unsubStore);

  await ctx.onNative("rolllog-dreaming-updated", (payload) => {
    if (payload && typeof payload === "object" && Array.isArray(payload.items)) {
      view.applySnapshot(payload);
    } else {
      void view.refresh();
    }
  });

  return {
    refresh: view.refresh,
    poll: 30_000,
  };
}
