export default {
  id: "gateway",
  name: "模型网关",
  version: "1.0.0",
  apiVersion: 1,
  author: "Astrism",
  category: "模型服务",
  icon: "local-llm",
  accent: "blue",
  description: "原生直连 OpenAI 兼容 API，供 Stella、Aureole 等功能共用模型目录，并在本机记录服务端报告的 Token 用量。Magpie 可独立启用。",
  permissions: ["view", "settings", "metrics", "commands", "native", "services", "poll"],
  commands: ["models", "usage", "test"],
  services: ["modelGateway"],
  fields: [
    { key: "url", label: "API Base URL", type: "url", default: "", reloadOnChange: true, placeholder: "https://api.openai.com/v1 或本地兼容 API" },
    { key: "token", label: "API Key", type: "password", presence: "hasToken", reloadOnChange: true },
    { key: "models", label: "补充模型 ID（可选）", type: "text", default: "", placeholder: "逗号分隔，用于不提供模型目录的 API", reloadOnChange: true },
  ],
};
