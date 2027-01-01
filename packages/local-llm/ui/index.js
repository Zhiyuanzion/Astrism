import { createLocalLlmState, initLocalLlmView } from "./view.js";

export function activate(ctx) {
  const state = createLocalLlmState();
  const view = initLocalLlmView(ctx, state);

  ctx.commands.register("refresh", "立即扫描本地推理引擎", ctx.refresh);
  ctx.commands.register("settings", "配置本地推理探测地址", ctx.settings.open);

  ctx.metric("本地推理", "--");

  ctx.search((query) => {
    const hits = [];
    for (const rt of state.runtimes) {
      if (!rt.online) continue;
      const runtimeText = [rt.engine_label, rt.url, rt.active_model].join(" ").toLowerCase();
      if (runtimeText.includes(query)) {
        hits.push({
          kind: "本地推理引擎",
          title: `${rt.engine_label} · ${rt.active_model || rt.url}`,
          sub: `${rt.url}${rt.tok_s ? ` · ${Number(rt.tok_s).toFixed(1)} tok/s` : ""}`,
          run: () => ctx.open(),
        });
      }
      for (const m of rt.models || []) {
        if (String(m.id || "").toLowerCase().includes(query)) {
          hits.push({
            kind: `本地模型 · ${rt.engine_label}`,
            title: m.id,
            sub: `${rt.api_base_url}${m.context_length ? ` · ${Math.round(m.context_length / 1024)}K ctx` : ""}`,
            run: () => ctx.copy(m.id),
          });
        }
      }
    }
    return hits.slice(0, 12);
  });

  ctx.services.provide("localRuntimes", {
    name: ctx.manifest.name,
    open: ctx.open,
    refresh: ctx.refresh,
    get onlineCount() {
      return state.onlineCount;
    },
    get runtimes() {
      return state.runtimes;
    },
    summary() {
      const online = state.runtimes.filter((r) => r.online);
      if (!online.length) return "无在线本地推理引擎";
      return online
        .map((r) => `${r.engine_label}(${r.active_model || "未加载"})`)
        .join(" | ");
    },
  });

  return {
    refresh: view.refresh,
    poll: () => Math.max(2000, Math.min(120000, Number(ctx.settings.get().pollSec || 5) * 1000)),
  };
}
