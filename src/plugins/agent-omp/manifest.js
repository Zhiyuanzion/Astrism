import { buildAgentManifest } from "../agents/factory.js";

export const AGENT_DEF = {
  key: "omp",
  aliases: ["oh-my-pi", "oh my pi"],
  dispatchKey: "omp",
  galaxiaAgentType: "custom:omp",
  magpieId: "omp",
  name: "OMP",
  shortName: "OMP",
  avatar: "assets/agents/omp.png",
  theme: { color: "#7c3aed", badge: "OMP" },
  accent: "teal",
  icon: "compass",
  description: "本地 OMP CLI 代理插件，提供独立权限模式、思考等级与参数配置。",
  cliPlaceholder: "留空自动探测 omp",
  permissions: [
    { value: "inherit", label: "跟随 CLI", hint: "沿用 OMP 本机权限与工具配置。", danger: false },
    { value: "readonly", label: "只读", hint: "仅允许只读检查操作，避免修改文件。", danger: false },
    { value: "standard", label: "标准", hint: "使用 OMP 默认权限规则执行任务。", danger: false },
    {
      value: "yolo",
      label: "自动执行",
      hint: "放宽交互限制并自动执行工具调用。仅用于可信任务。",
      danger: true,
      confirmMessage: "启用自动执行后，OMP 将放宽工具执行限制。此选择将在重启后保留。确定启用？",
    },
  ],
  thinkingLevels: ["off", "minimal", "low", "medium", "high", "xhigh"],
  thinkingEmbedded: false,
  supportsApprovals: false,
  supportsStreaming: true,
  supportsContinue: true,
  continueRequiresCwd: true,
  supportsSteer: true,
  supportsAttachments: true,
  maxImageBytes: null,
  supportsNativeSystemPrompt: true,
  supportsCatalog: true,
  magpieMatchesAny: true,
};

export default buildAgentManifest(AGENT_DEF);
