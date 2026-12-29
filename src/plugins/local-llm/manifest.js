const LOOPBACK = "127.0.0.1";
const DEFAULT_ENDPOINTS = [8080, 11434, 1234, 8000]
  .map((port) => `http://${LOOPBACK}:${port}`)
  .join(", ");

export default {
  id: "local-llm",
  name: "本地推理",
  version: "1.0.0",
  apiVersion: 1,
  defaultDisabled: true,
  author: "Astrism",
  category: "模型服务",
  icon: "local-llm",
  accent: "teal",
  description:
    "自动探测并实时监控本机 PolyStrata、llama.cpp、Ollama、LM Studio 等推理引擎的模型、上下文、显存、槽位与吞吐状态。",
  permissions: [
    "view",
    "settings",
    "metrics",
    "search",
    "commands",
    "native",
    "services",
    "poll",
    "copy",
  ],
  commands: ["overview", "test"],
  services: ["localRuntimes"],
  fields: [
    {
      key: "endpoints",
      label: "探测地址列表（逗号或换行分隔）",
      type: "text",
      reloadOnChange: true,
      default: DEFAULT_ENDPOINTS,
      placeholder: "逗号或换行分隔多个本地服务地址",
    },
    {
      key: "apiKey",
      label: "可选 API 密钥（如服务端开启鉴权）",
      type: "password",
      reloadOnChange: true,
      presence: "hasApiKey",
    },
    {
      key: "pollSec",
      label: "轮询间隔（秒）",
      type: "number",
      min: 2,
      max: 120,
      default: 5,
    },
  ],
};
