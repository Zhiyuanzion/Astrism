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
    ["codex", "Codex", "codex-thread-sample", "原生 thread/sample 临时分支（复用原线程、MCP 工具与 developer_instructions 完整前缀）"],
    ["claude", "Claude Code", "claude-fork-session", "原生 --resume --fork-session 临时分支（复用原会话、MCP 工具与系统提示词完整前缀）"],
    ["pi", "Pi", "strict-prefix-replay", "严格复用主对话系统提示词与会话历史前缀，跟随主对话模型进行无痕预测"],
    ["omp", "OMP", "strict-prefix-replay", "严格复用主对话系统提示词与会话历史前缀，跟随主对话模型进行无痕预测"],
    ["agy", "Antigravity", "strict-prefix-replay", "严格复用主对话系统提示词与会话历史前缀，跟随主对话模型进行无痕预测"],
    ["dsh", "DSH", "strict-prefix-replay", "严格复用主对话系统提示词与会话历史前缀，跟随主对话模型进行无痕预测"],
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

export async function preview(command, params = {}) {
  const cfg = load();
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
