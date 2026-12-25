// Hub Plugin API v1 entry for Composer Predictions (configured directly in Plugins panel).

const AGENT_KEYS = ["codex", "claude", "pi", "omp", "agy", "dsh"];

function toBool(value, fallback = false) {
  if (typeof value === "boolean") return value;
  const s = String(value ?? "").trim().toLowerCase();
  if (s === "true" || s === "1" || s === "on" || s === "yes") return true;
  if (s === "false" || s === "0" || s === "off" || s === "no") return false;
  return fallback;
}

function canonicalAgent(agent) {
  const raw = String(agent || "").trim().toLowerCase();
  if (raw === "codex-cli" || raw === "openai codex") return "codex";
  if (raw === "claude-code" || raw === "claude code") return "claude";
  if (raw === "antigravity") return "agy";
  return raw;
}

export async function activate(ctx) {
  let latestState = null;

  const isAgentEnabled = (agent) => {
    const key = canonicalAgent(agent);
    // Codex uses its own built-in prediction; this plugin only manages its config.toml setting.
    if (!key || key === "codex") return false;
    const settings = ctx.settings.get();
    return toBool(settings["agent_" + key], false);
  };

  const updateStatus = () => {
    const settings = ctx.settings.get();
    const enabledAgents = AGENT_KEYS.filter((k) => toBool(settings["agent_" + k], k === "codex"));
    const takeover = toBool(settings.takeover_codex, true);
    const synced = latestState?.codex_takeover?.in_sync;
    const takeoverText = takeover
      ? synced === false
        ? "Codex 待同步"
        : "已接管 Codex 设置"
      : "未接管 Codex";
    ctx.status(
      "active",
      `实验性 · 已启用 ${enabledAgents.length}/${AGENT_KEYS.length} 个 Agent（${enabledAgents.join(", ") || "无"}）· ${takeoverText} · 跟随主对话模型`,
    );
  };

  const refresh = async () => {
    try {
      latestState = await ctx.call("state", {});
    } catch {
      latestState = null;
    }
    updateStatus();
    ctx.changed();
  };

  ctx.commands.register("settings", "配置输入预测 Agent 开关", () => ctx.settings.open());
  ctx.commands.register("syncCodex", "立即同步 Codex config.toml 设置", async () => {
    latestState = await ctx.call("syncCodex", {});
    updateStatus();
    ctx.changed();
  });

  ctx.services.provide("composerPredictions", {
    name: ctx.manifest.name,
    open: () => ctx.settings.open(),
    refresh,
    isAgentEnabled,
    getSnapshot: () => structuredClone(latestState || {}),
    async sample(params) {
      return ctx.call("sample", params);
    },
    async cancel(sessionId = "") {
      try {
        await ctx.call("cancel", { session_id: String(sessionId || "") });
      } catch {
        // Ignore abort errors when plugin is disposing.
      }
    },
  });

  ctx.settings.onChange(() => {
    void refresh();
  });

  ctx.onDispose(() => {
    void ctx.call("cancel", { session_id: "" }).catch(() => {});
  });

  await refresh();

  return { refresh };
}
