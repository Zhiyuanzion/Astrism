// Hub Plugin API v2 headless entry for Spark (Efficient / Boost input prediction).

const AGENT_KEYS = ["native", "codex", "claude", "pi", "omp", "agy", "dsh", "kimi"];

function toBool(value, fallback = false) {
  if (typeof value === "boolean") return value;
  const s = String(value ?? "").trim().toLowerCase();
  if (s === "true" || s === "1" || s === "on" || s === "yes") return true;
  if (s === "false" || s === "0" || s === "off" || s === "no") return false;
  return fallback;
}

function normalizeMode(value) {
  return String(value ?? "").trim().toLowerCase() === "boost" ? "boost" : "efficient";
}

function canonicalAgent(agent) {
  const raw = String(agent || "").trim().toLowerCase();
  if (raw === "codex-cli" || raw === "openai codex") return "codex";
  if (raw === "claude-code" || raw === "claude code") return "claude";
  if (raw === "antigravity") return "agy";
  if (raw === "aureole" || raw === "aster") return "native";
  return raw;
}

export async function activate(ctx) {
  const state = { data: {} };

  const isAgentEnabled = (agent) => {
    const key = canonicalAgent(agent);
    // Codex uses its own built-in prediction; Spark only manages its config.toml setting.
    if (!key || key === "codex") return false;
    const settings = ctx.settings.get();
    return toBool(settings["agent_" + key], false);
  };

  const currentMode = () => {
    const fromState = state.data?.mode;
    if (fromState === "boost" || fromState === "efficient") return fromState;
    return normalizeMode(ctx.settings.get()?.mode);
  };

  const updateStatus = () => {
    const settings = ctx.settings.get();
    const modeLabel = currentMode() === "boost" ? "Boost" : "Efficient";
    const enabledAgents = AGENT_KEYS.filter((k) => toBool(settings["agent_" + k], k === "codex"));
    ctx.status(
      "active",
      `${modeLabel} · 已启用 ${enabledAgents.length}/${AGENT_KEYS.length} 个 Agent（${enabledAgents.join(", ") || "无"}）`,
    );
  };

  const refresh = async () => {
    try {
      const next = await ctx.call("state", {});
      if (next && typeof next === "object") {
        state.data = { ...state.data, ...next };
      }
    } catch (err) {
      ctx.status("error", `读取 Spark 状态失败：${String(err?.message || err)}`);
      ctx.changed();
      return;
    }
    updateStatus();
    ctx.changed();
  };

  const applyMode = async (mode) => {
    const target = normalizeMode(mode);
    const next = await ctx.call("setMode", { mode: target });
    if (next && typeof next === "object") {
      state.data = { ...state.data, ...next };
    }
    updateStatus();
    ctx.changed();
    return currentMode();
  };

  ctx.commands.register("open", "打开 Spark 设置", () => ctx.settings.open());
  ctx.commands.register("settings", "配置 Spark 输入预测设置", () => ctx.settings.open());
  ctx.commands.register("modeEfficient", "切换为 Efficient 档（Lumen + 精简结果）", () =>
    applyMode("efficient"),
  );
  ctx.commands.register("modeBoost", "切换为 Boost 档（完整上下文）", () => applyMode("boost"));
  ctx.commands.register("syncCodex", "立即同步 Codex config.toml 设置", async () => {
    const next = await ctx.call("syncCodex", {});
    if (next && typeof next === "object") state.data = { ...state.data, ...next };
    updateStatus();
    ctx.changed();
  });

  ctx.services.provide("spark", {
    name: ctx.manifest.name,
    open: () => ctx.settings.open(),
    openSettings: () => ctx.settings.open(),
    refresh,
    isAgentEnabled,
    getMode: currentMode,
    setMode: applyMode,
    getSnapshot: () => structuredClone(state.data || {}),
    async predict(params) {
      return ctx.call("predict", params);
    },
    async sample(params) {
      return ctx.call("predict", params);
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
