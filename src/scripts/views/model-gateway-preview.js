// Browser-only fixture; never store plaintext API keys or access a provider.
import { invokePreview } from "../../plugins/preview.js";

const PRESETS = [
  { id: "openai", name: "OpenAI", protocol: "openai", default_url: "https://api.openai.com/v1", key_placeholder: "sk-...", sample_models: "gpt-4.1, gpt-4.1-mini, o3, o4-mini", category: "global", description: "OpenAI 官方 Chat Completions 接口" },
  { id: "anthropic", name: "Anthropic (Claude)", protocol: "anthropic", default_url: "https://api.anthropic.com/v1", key_placeholder: "sk-ant-...", sample_models: "claude-opus-4-6, claude-sonnet-4-6, claude-haiku-4-5", category: "global", description: "原生 Anthropic Messages API（支持 Thinking 与 Prompt Cache）" },
  { id: "gemini", name: "Google Gemini", protocol: "gemini", default_url: "https://generativelanguage.googleapis.com/v1beta", key_placeholder: "AIza...", sample_models: "gemini-2.5-pro, gemini-2.5-flash", category: "global", description: "原生 Google Gemini API（支持 Thinking 与工具调用）" },
  { id: "deepseek", name: "DeepSeek", protocol: "openai", default_url: "https://api.deepseek.com/v1", key_placeholder: "sk-...", sample_models: "deepseek-chat, deepseek-reasoner", category: "china", description: "DeepSeek 官方开放平台" },
  { id: "qwen", name: "通义千问 (DashScope)", protocol: "openai", default_url: "https://dashscope.aliyuncs.com/compatible-mode/v1", key_placeholder: "sk-...", sample_models: "qwen-max, qwen-plus, qwen3-coder-plus", category: "china", description: "阿里云百炼 OpenAI 兼容模式" },
  { id: "zhipu", name: "智谱 GLM", protocol: "openai", default_url: "https://open.bigmodel.cn/api/paas/v4", key_placeholder: "智谱 API Key", sample_models: "glm-4.5, glm-4-plus, glm-4-flash", category: "china", description: "智谱开放平台 BigModel API" },
  { id: "moonshot", name: "Moonshot (Kimi)", protocol: "openai", default_url: "https://api.moonshot.cn/v1", key_placeholder: "sk-...", sample_models: "kimi-k2-0711-preview, moonshot-v1-auto", category: "china", description: "月之暗面 Kimi 开放平台" },
  { id: "siliconflow", name: "硅基流动 (SiliconFlow)", protocol: "openai", default_url: "https://api.siliconflow.cn/v1", key_placeholder: "sk-...", sample_models: "deepseek-ai/DeepSeek-V3, Qwen/Qwen3-235B-A22B", category: "china", description: "聚合多款开源大模型的高速推理平台" },
  { id: "openrouter", name: "OpenRouter", protocol: "openai", default_url: "https://openrouter.ai/api/v1", key_placeholder: "sk-or-...", sample_models: "anthropic/claude-sonnet-4.6, openai/gpt-4.1", category: "aggregator", description: "统一路由全球主流闭源与开源模型" },
  { id: "xai", name: "xAI (Grok)", protocol: "openai", default_url: "https://api.x.ai/v1", key_placeholder: "xai-...", sample_models: "grok-3, grok-3-mini", category: "global", description: "xAI Grok 官方接口" },
  { id: "groq", name: "Groq", protocol: "openai", default_url: "https://api.groq.com/openai/v1", key_placeholder: "gsk_...", sample_models: "llama-3.3-70b-versatile, qwen-qwq-32b", category: "global", description: "超低延迟 LPU 推理服务" },
  { id: "ollama", name: "Ollama (本地)", protocol: "openai", default_url: "http://127.0.0.1:11434/v1", key_placeholder: "本地可留空", sample_models: "qwen3:8b, llama3.3", category: "local", description: "本机 Ollama OpenAI 兼容端点" },
  { id: "local", name: "LM Studio / llama.cpp", protocol: "openai", default_url: "http://127.0.0.1:1234/v1", key_placeholder: "本地可留空", sample_models: "", category: "local", description: "本机 llama.cpp / LM Studio / vLLM 服务" },
  { id: "custom", name: "自定义接口", protocol: "openai", default_url: "", key_placeholder: "可选", sample_models: "", category: "custom", description: "任意兼容 OpenAI / Anthropic / Gemini 协议的服务" },
];

const providers = new Map([
  ["deepseek", { id: "deepseek", name: "DeepSeek", preset: "deepseek", protocol: "openai", url: "https://api.deepseek.com/v1", models: "deepseek-chat, deepseek-reasoner", hasToken: true, enabled: true }],
  ["anthropic", { id: "anthropic", name: "Anthropic (Claude)", preset: "anthropic", protocol: "anthropic", url: "https://api.anthropic.com/v1", models: "claude-sonnet-4-6, claude-opus-4-6", hasToken: true, enabled: true }],
  ["ollama", { id: "ollama", name: "Ollama (本地)", preset: "ollama", protocol: "openai", url: "http://127.0.0.1:11434/v1", models: "qwen3:8b", hasToken: false, enabled: true }],
]);

let cleared = false;
let maskingEnabled = false, maskingMemory = 0;

function buildMockUsageSummary(period = "30d") {
  if (cleared) {
    return { period, calls: 0, errors: 0, retried: 0, canceled: 0, input_tokens: 0, output_tokens: 0, cache_read_tokens: 0, cost: 0, ttft_ms: null, avg_duration_ms: null, models: [], providers: [], agents: [], sessions: [], series: [], recent: [] };
  }
  const now = Date.now();
  const report = {
    period,
    calls: 186,
    errors: 3,
    retried: 2,
    canceled: 0,
    input_tokens: 1_420_000,
    output_tokens: 198_500,
    cache_read_tokens: 890_000,
    cost: 4.82,
    ttft_ms: 920,
    avg_duration_ms: 4180,
    models: [
      { id: "deepseek/deepseek-chat", name: "deepseek-chat", provider: "DeepSeek", host: "deepseek", calls: 98, errors: 1, retried: 1, canceled: 0, input_tokens: 720000, output_tokens: 112000, cache_read_tokens: 510000, cost: 0.42, ttft_ms: 810 },
      { id: "anthropic/claude-sonnet-4-6", name: "claude-sonnet-4-6", provider: "Anthropic (Claude)", host: "anthropic", calls: 54, errors: 2, retried: 1, canceled: 0, input_tokens: 540000, output_tokens: 68500, cache_read_tokens: 380000, cost: 4.40, ttft_ms: 1140 },
      { id: "ollama/qwen3:8b", name: "qwen3:8b", provider: "Ollama (本地)", host: "ollama", calls: 34, errors: 0, retried: 0, canceled: 0, input_tokens: 160000, output_tokens: 18000, cache_read_tokens: 0, cost: 0, ttft_ms: 420 },
    ],
    providers: [
      { id: "deepseek", name: "DeepSeek", provider: "DeepSeek", host: "deepseek", calls: 98, errors: 1, retried: 1, canceled: 0, input_tokens: 720000, output_tokens: 112000, cache_read_tokens: 510000, cost: 0.42, ttft_ms: 810 },
      { id: "anthropic", name: "Anthropic (Claude)", provider: "Anthropic (Claude)", host: "anthropic", calls: 54, errors: 2, retried: 1, canceled: 0, input_tokens: 540000, output_tokens: 68500, cache_read_tokens: 380000, cost: 4.40, ttft_ms: 1140 },
      { id: "ollama", name: "Ollama (本地)", provider: "Ollama (本地)", host: "ollama", calls: 34, errors: 0, retried: 0, canceled: 0, input_tokens: 160000, output_tokens: 18000, cache_read_tokens: 0, cost: 0, ttft_ms: 420 },
    ],
    agents: [
      { id: "astrism", name: "astrism", calls: 142, errors: 2, retried: 2, canceled: 0, input_tokens: 1120000, output_tokens: 158500, cache_read_tokens: 710000, cost: 3.92, ttft_ms: 890 },
      { id: "stella", name: "stella", calls: 44, errors: 1, retried: 0, canceled: 0, input_tokens: 300000, output_tokens: 40000, cache_read_tokens: 180000, cost: 0.90, ttft_ms: 1020 },
    ],
    sessions: [{ id:"session-demo", name:"session-demo", calls: 42, input_tokens:340000, output_tokens:48000, cache_read_tokens:210000, cost:1.18 }],
    series: [
      { id: "2026-12-30", name: "2026-12-30", host: "2026-12-30", calls: 42, errors: 1, retried: 1, canceled: 0, input_tokens: 340000, output_tokens: 48000, cache_read_tokens: 210000, cost: 1.18, ttft_ms: 880 },
      { id: "2026-12-29", name: "2026-12-29", host: "2026-12-29", calls: 61, errors: 1, retried: 0, canceled: 0, input_tokens: 480000, output_tokens: 65000, cache_read_tokens: 310000, cost: 1.64, ttft_ms: 910 },
      { id: "2026-12-28", name: "2026-12-28", host: "2026-12-28", calls: 38, errors: 0, retried: 1, canceled: 0, input_tokens: 290000, output_tokens: 41000, cache_read_tokens: 180000, cost: 0.98, ttft_ms: 950 },
      { id: "2026-12-27", name: "2026-12-27", host: "2026-12-27", calls: 45, errors: 1, retried: 0, canceled: 0, input_tokens: 310000, output_tokens: 44500, cache_read_tokens: 190000, cost: 1.02, ttft_ms: 940 },
    ],
    recent: [
      { time_ms: now - 120_000, route: "Anthropic (Claude)", provider_id: "anthropic", model: "claude-sonnet-4-6", agent: "astrism", status: "ok", error: null, retried: 0, ttft_ms: 1080, duration_ms: 4620, cost: 0.042, input: 12000, output: 1600, cached: 8000 },
      { time_ms: now - 480_000, route: "DeepSeek", provider_id: "deepseek", model: "deepseek-chat", agent: "stella", status: "ok", error: null, retried: 0, ttft_ms: 760, duration_ms: 3120, cost: 0.004, input: 8500, output: 940, cached: 6000 },
      { time_ms: now - 900_000, route: "Anthropic (Claude)", provider_id: "anthropic", model: "claude-sonnet-4-6", agent: "astrism", status: "error", error: "HTTP 429 rate_limit_error", retried: 1, ttft_ms: null, duration_ms: 1250, cost: 0, input: null, output: null, cached: null },
    ],
  };
  for (const row of [report, ...report.models, ...report.providers, ...report.agents, ...report.sessions, ...report.series]) {
    row.gateway_requests = row.calls;
    row.external_turns = 0;
    row.cost_reports = row.calls;
    row.input_reports = row.calls;
    row.output_reports = row.calls;
    row.cache_reports = row.calls;
    row.cache_paired_input = row.input_tokens;
    row.cache_paired_read = row.cache_read_tokens;
  }
  return report;
}

const settings = async () => ({
  providers: [...providers.values()], maskingEnabled, maskingMemory,
  presets: PRESETS,
  magpieEnabled: (await invokePreview("plugin_list", {})).some((p) => p.id === "magpie" && p.enabled),
});

const catalog = (p) =>
  (p.models || "demo-model")
    .split(/[,\n]/)
    .map((s) => s.trim())
    .filter(Boolean)
    .map((id) => ({
      id: `provider/${p.id}/${id}`,
      display_name: id,
      owned_by: p.name,
      context_length: id.includes("claude") ? 200000 : id.includes("deepseek") ? 128000 : 32768,
      reasoning: id.includes("reasoner") || id.includes("claude") || id.includes("o3"),
      reasoning_levels: id.includes("claude") ? ["low", "medium", "high"] : [],
    }));

export async function gatewayPreview(action, p = {}) {
  if (action === "settings") return settings();
  if (action === "masking_toggle") { maskingEnabled = Boolean(p.enabled); return settings(); }
  if (action === "masking_remember") { if (p.value) maskingMemory++; return settings(); }
  if (action === "masking_clear") { maskingMemory = 0; return settings(); }
  if (action === "usage") {
    return cleared
      ? []
      : [
          { route: "DeepSeek", model: "deepseek-chat", usage: { requests: 98, input_reports: 98, output_reports: 98, cache_reports: 98, input: 720000, output: 112000, cached: 510000 } },
          { route: "Anthropic (Claude)", model: "claude-sonnet-4-6", usage: { requests: 54, input_reports: 54, output_reports: 54, cache_reports: 54, input: 540000, output: 68500, cached: 380000 } },
        ];
  }
  if (action === "usage_summary") return buildMockUsageSummary(p.period || "30d");
  if (action === "clear_usage") {
    cleared = true;
    return buildMockUsageSummary("30d");
  }
  if (action === "catalog") {
    const s = await settings();
    return {
      models: s.magpieEnabled
        ? [{ id: "magpie/demo-model", display_name: "Demo model", owned_by: "Magpie", context_length: 200000, reasoning: true, reasoning_levels: ["low", "medium", "high"] }]
        : [...providers.values()].filter((x) => x.enabled !== false).flatMap(catalog),
      errors: [],
    };
  }
  if (action === "test") {
    if ((await settings()).magpieEnabled) throw Error("Magpie 已接管模型网关");
    if (!p.url) throw Error("请填写 API 地址");
    return { models: catalog(p), latency_ms: 142 };
  }
  if (action === "toggle") {
    const cur = providers.get(p.id);
    if (!cur) throw Error(`提供方 ${p.id} 不存在`);
    cur.enabled = Boolean(p.enabled);
    return settings();
  }
  if (action === "save") {
    if (!p.name || !p.url) throw Error("请填写提供方名称和 API 地址");
    const old = providers.get(p.id);
    providers.set(p.id, {
      id: p.id,
      name: p.name,
      preset: p.preset || old?.preset || "custom",
      protocol: p.protocol || old?.protocol || "openai",
      url: p.url,
      models: p.models || "",
      enabled: p.enabled !== false,
      hasToken: p.token != null ? !!p.token : old?.url === p.url && !!old?.hasToken,
    });
    return settings();
  }
  if (action === "remove") {
    providers.delete(p.id);
    return settings();
  }
  throw Error("未知模型网关命令");
}
