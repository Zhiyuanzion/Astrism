// Hub Plugin API v2 entry for Mirage (long-term memory & hybrid search).
import { subscribeStore } from "astrism/scripts/store.js";
import { createState, initMirageView } from "./view.js";

export async function activate(ctx) {
  const state = createState();
  const view = initMirageView(ctx, state);

  ctx.metric("记忆", "--");

  ctx.commands.register("dream", "立即执行一次 Mirage 记忆巩固", async () => {
    ctx.open();
    await view.runDreamNow({ force: true, prefer_llm: true });
  });
  ctx.commands.register("sleep", "预览三层睡眠整理（干跑 + 溯源 + 零丢失校验）", async () => {
    ctx.open();
    await view.openSleepPreview();
  });
  ctx.commands.register("search", "在 Mirage 记忆中进行混合检索", () => {
    ctx.open();
    view.focusSearch();
  });
  ctx.commands.register("agents", "配置跨 Agent 统一记忆与注入开关", () => {
    ctx.open();
    view.openAgentsTab();
  });
  ctx.commands.register("refresh", "刷新 Mirage 记忆状态", ctx.refresh);
  ctx.commands.register("settings", "配置 Mirage 记忆", ctx.settings.open);

  ctx.search((query) => {
    const q = String(query || "").trim().toLowerCase();
    const hits = [];
    for (const item of state.data.items || []) {
      const hay = `${item.category} ${item.scope || "global"} ${item.temporal_state} ${item.content} ${(item.sources || []).join(" ")}`.toLowerCase();
      if (!q || hay.includes(q)) {
        hits.push({
          kind: "Mirage 记忆",
          title: item.content.slice(0, 64),
          sub: `${item.scope === "global" || !item.scope ? "跨 Agent 统一" : `专属:${item.scope}`} · ${item.category}${item.pinned ? " · 置顶" : ""}`,
          run: () => {
            ctx.open();
            view.setSearchQuery(query);
          },
        });
      }
      if (hits.length >= 12) break;
    }
    return hits;
  });

  // Shared service consumed by Stella, Galaxia, Spark, and other plugins.
  ctx.services.provide("mirage", {
    name: ctx.manifest.name,
    open: ctx.open,
    openAgents: () => {
      ctx.open();
      view.openAgentsTab();
    },
    focusSearch: () => {
      ctx.open();
      view.focusSearch();
    },
    refresh: ctx.refresh,
    state: () => structuredClone(state.data),
    getSnapshot: () => structuredClone(state.data),
    dreamNow: (opts) => view.runDreamNow(opts),
    async sleepConsolidate(opts = {}) {
      const res = await ctx.call("sleepConsolidate", {
        dry_run: opts.dry_run !== undefined ? Boolean(opts.dry_run) : true,
      });
      if (res?.applied && res?.state) {
        view.applySnapshot(res.state);
      }
      return res;
    },
    isTakingOverStella: () => Boolean(state.data.takeover_nexus),
    isUnifiedMemory: () => true,
    async search(query, opts = {}) {
      return await ctx.call("search", {
        query: String(query || ""),
        scope: opts.scope || undefined,
        category: opts.category || undefined,
        temporal_state: opts.temporal_state || undefined,
        pinned_only: Boolean(opts.pinned_only),
        limit: opts.limit || 8,
      });
    },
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
      return `${d.takeover_nexus ? "Mirage 接管中" : "Mirage 就绪"}（共享记忆 · 活跃 ${stats.active_items || 0} 条 · 覆盖 ${applied}/${total}）`;
    },
  });

  ctx.settings.onChange(() => {
    void view.refresh();
  });

  // Refresh the reused gateway model picker whenever the gateway loads or updates models.
  const unsubStore = subscribeStore((topic) => {
    if (topic === "plugin:modelGateway" || topic === "plugins" || topic === "stella") {
      view.refreshModelPicker();
    }
  });
  ctx.onDispose(unsubStore);

  await ctx.onNative("mirage-updated", (payload) => {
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
