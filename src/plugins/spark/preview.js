// Browser preview fixture for Spark plugin.
const STORAGE_KEY = "hub.spark.preview.v1";

function normalizeMode(raw) {
  return String(raw ?? "").trim().toLowerCase() === "boost" ? "boost" : "efficient";
}

function load() {
  try {
    const saved = JSON.parse(localStorage.getItem(STORAGE_KEY) || "null");
    if (saved && typeof saved === "object") {
      return {
        mode: normalizeMode(saved.mode),
        efficient_model: String(saved.efficient_model || ""),
        takeover_codex: saved.takeover_codex !== false,
        timeout_secs: Number.isInteger(saved.timeout_secs) ? saved.timeout_secs : 30,
        agent_policies: {
          native: false,
          kimi: false,
          codex: true,
          claude: false,
          pi: false,
          omp: false,
          agy: false,
          dsh: false,
          ...(saved.agent_policies || {}),
        },
      };
    }
  } catch {}
  return {
    mode: "efficient",
    efficient_model: "",
    takeover_codex: true,
    timeout_secs: 30,
    agent_policies: {
      native: false,
      kimi: false,
      codex: true,
      claude: false,
      pi: false,
      omp: false,
      agy: false,
      dsh: false,
    },
  };
}

function save(data) {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(data));
  } catch {}
}

function strategyFor(key, mode) {
  if (key === "codex") {
    return ["codex-native-setting", "仅接管 Codex 桌面端原生设置"];
  }
  if (mode === "boost") {
    if (key === "native") return ["native-context", "Boost · Aureole 原模型请求 + 最终回复"];
    if (key === "claude") return ["claude-fork-session", "Boost · 原生会话分支"];
    if (key === "agy") return ["agy-side-query", "Boost · 原生旁聊（可用时）"];
    return ["efficient-lumen", "当前 Agent 无完整上下文接口 · Efficient"];
  }
  return [
    "efficient-lumen",
    "Efficient · Lumen + 精简结果（指定模型）",
  ];
}

function snapshot(cfg) {
  const mode = normalizeMode(cfg.mode);
  const specs = [
    ["native", "Aureole"],
    ["kimi", "Kimi Code"],
    ["codex", "Codex"],
    ["claude", "Claude Code"],
    ["pi", "Pi"],
    ["omp", "OMP"],
    ["agy", "Antigravity"],
    ["dsh", "DSH"],
  ];
  return {
    mode,
    efficient_model: cfg.efficient_model,
    takeover_codex: cfg.takeover_codex,
    timeout_secs: cfg.timeout_secs,
    agent_policies: cfg.agent_policies,
    agents: specs.map(([key, name]) => {
      const [strategy_id, strategy_desc] = strategyFor(key, mode);
      return {
        key,
        name,
        enabled: Boolean(cfg.agent_policies[key]),
        takeover: key === "codex" && cfg.takeover_codex,
        strategy_id,
        strategy_desc,
        model_policy: strategy_id === "efficient-lumen" ? cfg.efficient_model || "未选择模型" : key === "codex" ? "Codex 原生" : "沿用当前会话模型",
        agent_plugin_disabled: false,
      };
    }),
    codex_takeover: {
      config_path: "~/.codex/config.toml (预览模拟)",
      config_exists: true,
      taking_over: cfg.takeover_codex,
      current_value: Boolean(cfg.agent_policies.codex),
      desired_value: cfg.takeover_codex ? Boolean(cfg.agent_policies.codex) : null,
      original_setting: "false",
      in_sync: true,
    },
    prompt_preview:
      'Based strictly on the conversation above, predict the single most likely complete next message the user will send next.\n...\nReturn only JSON matching this schema: {"type":"object","properties":{"prediction":{"type":["string","null"]}},"required":["prediction"],"additionalProperties":false}.',
    cache_entries: 0,
  };
}

export function preview(command, params = {}) {
  const cfg = load();
  if (typeof params.mode === "string") cfg.mode = normalizeMode(params.mode);
  if (typeof params.efficient_model === "string") cfg.efficient_model = params.efficient_model.trim();
  for (const key of Object.keys(cfg.agent_policies)) {
    if (typeof params["agent_" + key] === "boolean") cfg.agent_policies[key] = params["agent_" + key];
  }
  if (typeof params.takeover_codex === "boolean") cfg.takeover_codex = params.takeover_codex;
  if (Number.isFinite(Number(params.timeout_secs))) {
    cfg.timeout_secs = Math.min(90, Math.max(5, Math.round(Number(params.timeout_secs))));
  }

  if (command === "state" || command === "syncCodex") {
    return snapshot(cfg);
  }
  if (command === "setMode") {
    if (typeof params.mode === "string") cfg.mode = normalizeMode(params.mode);
    save(cfg);
    return snapshot(cfg);
  }
  if (command === "setPolicies" || command === "setTuning") {
    if (params.agent_policies && typeof params.agent_policies === "object") {
      Object.assign(cfg.agent_policies, params.agent_policies);
    }
    save(cfg);
    return snapshot(cfg);
  }
  if (command === "cancel") {
    return { cancelled: true };
  }
  if (command === "predict" || command === "sample") {
    if (params.agent === "codex" || !cfg.agent_policies[params.agent]) {
      return { prediction: null, skipped: true };
    }
    const requested_mode = normalizeMode(params.mode || cfg.mode);
    const strategy = strategyFor(params.agent || "pi", requested_mode)[0];
    const mode = strategy === "efficient-lumen" ? "efficient" : requested_mode;
    if (mode === "efficient" && !cfg.efficient_model) return { prediction: null, skipped: true, reason: "efficient_model_unconfigured", mode, requested_mode, strategy };
    return {
      prediction: "帮我跑一下测试确认没有回归",
      agent: params.agent || "pi",
      mode, requested_mode,
      model: mode === "efficient" ? cfg.efficient_model : params.model || "main-model",
      strategy,
      cached: null,
      elapsed_ms: mode === "efficient" ? 95 : 180,
    };
  }
  return {};
}
