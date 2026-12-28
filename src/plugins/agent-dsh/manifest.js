import { buildAgentManifest } from "../agents/factory.js";

export const AGENT_DEF = {
  key: "dsh",
  aliases: ["deepseek"],
  dispatchKey: "dsh",
  galaxiaAgentType: "dsh",
  magpieId: "dsh",
  name: "DSH",
  shortName: "DSH",
  avatar: "assets/agents/deepseek.webp",
  theme: { color: "#0284c7", badge: "DSH" },
  accent: "blue",
  icon: "note",
  description: "本地 DeepSeek Harness (dsh) CLI 代理插件，提供独立权限模式、工具限制与参数配置。",
  cliPlaceholder: "留空自动探测 dsh",
  permissions: [
    { value: "inherit", label: "跟随 CLI", hint: "沿用 DeepSeek Harness 本机权限配置。", danger: false },
    { value: "readonly", label: "只读", hint: "仅允许只读检查操作，避免修改工作区。", danger: false },
    { value: "standard", label: "标准", hint: "使用 DSH 默认 headless 工具规则。", danger: false },
    {
      value: "yolo",
      label: "自动执行",
      hint: "放宽交互限制并自动执行工具调用。仅用于可信任务。",
      danger: true,
      confirmMessage: "启用自动执行后，DSH 将放宽工具执行限制。此选择将在重启后保留。确定启用？",
    },
  ],
  thinkingLevels: [],
  thinkingEmbedded: false,
  supportsApprovals: false,
  supportsStreaming: false,
  supportsContinue: false,
  continueRequiresCwd: true,
  supportsSteer: false,
  supportsAttachments: false,
  maxImageBytes: null,
  supportsNativeSystemPrompt: false,
  supportsCatalog: false,
  magpieProviderPattern: /deepseek/i,
};

export default buildAgentManifest(AGENT_DEF);
