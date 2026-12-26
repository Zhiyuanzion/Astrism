// Browser preview fixture for Composer Predictions plugin.
const STORAGE_KEY = "hub.composer-predictions.preview.v1";

function load() {
  try {
    const saved = JSON.parse(localStorage.getItem(STORAGE_KEY) || "null");
    if (saved && typeof saved === "object") return saved;
  } catch {}
  return {
    takeover_codex: true,
    timeout_secs: 30,
    agent_policies: {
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

function snapshot(cfg) {
  const specs = [
    ["codex", "Codex", "codex-native-setting", "仅接管 Codex 桌面端原生设置"],
    ["claude", "Claude Code", "claude-fork-session", "原生 --resume --fork-session 临时分支（复用原会话、MCP 工具与系统提示词完整前缀）"],
    ["pi", "Pi", "gateway-replay", "Magpie 按会话模型名重放最近 16 条消息，使用网关凭据"],
    ["omp", "OMP", "gateway-replay", "Magpie 按会话模型名重放最近 16 条消息，使用网关凭据"],
    ["agy", "Antigravity", "gateway-replay", "Magpie 按会话模型名重放最近 16 条消息，使用网关凭据"],
    ["dsh", "DSH", "gateway-replay", "Magpie 按会话模型名重放最近 16 条消息，使用网关凭据"],
  ];
  return {
    takeover_codex: cfg.takeover_codex,
    timeout_secs: cfg.timeout_secs,
    agent_policies: cfg.agent_policies,
    agents: specs.map(([key, name, strategy_id, strategy_desc]) => ({
      key,
      name,
      enabled: Boolean(cfg.agent_policies[key]),
      takeover: key === "codex" && cfg.takeover_codex,
      strategy_id,
      strategy_desc,
      model_policy: "跟随主对话模型",
      agent_plugin_disabled: false,
    })),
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
  for (const key of Object.keys(cfg.agent_policies)) {
    if (typeof params["agent_" + key] === "boolean") cfg.agent_policies[key] = params["agent_" + key];
  }
  if (typeof params.takeover_codex === "boolean") cfg.takeover_codex = params.takeover_codex;
  if (Number.isInteger(params.timeout_secs)) cfg.timeout_secs = params.timeout_secs;
  if (command === "state" || command === "syncCodex") {
    return snapshot(cfg);
  }
  if (command === "setAgentPolicies") {
    if (typeof params.takeover_codex === "boolean") cfg.takeover_codex = params.takeover_codex;
    if (params.agent_policies && typeof params.agent_policies === "object") {
      Object.assign(cfg.agent_policies, params.agent_policies);
    }
    save(cfg);
    return snapshot(cfg);
  }
  if (command === "cancel") {
    return { cancelled: true };
  }
  if (command === "sample") {
    if (params.agent === "codex" || !cfg.agent_policies[params.agent]) return { prediction: null, skipped: true };
    return {
      prediction: "帮我跑一下测试确认没有回归",
      agent: params.agent || "codex",
      model: params.model || "main-model",
      strategy: "preview-mock",
      cached: false,
      elapsed_ms: 120,
    };
  }
  return {};
}
