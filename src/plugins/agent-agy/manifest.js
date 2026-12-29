import { buildAgentManifest } from "../agents/factory.js";
import { agyPicker } from "./picker.js";

export const AGENT_DEF = {
  key: "agy",
  aliases: ["antigravity", "google antigravity", "agy-cli"],
  fuzzyKeywords: ["gemini"],
  dispatchKey: "antigravity",
  galaxiaAgentType: "antigravity",
  magpieId: "antigravity",
  name: "Antigravity",
  shortName: "Antigravity",
  avatar: "assets/agents/antigravity.webp",
  theme: { color: "#256ce0", badge: "AGY" },
  accent: "violet",
  icon: "compass",
  description: "本地 Antigravity (agy) CLI 代理插件，思考等级随模型 ID 内嵌，提供独立权限与参数配置。",
  cliPlaceholder: "留空自动探测 agy",
  permissions: [
    { value: "auto", label: "自动 (Auto)", hint: "传入 --mode auto，由 Antigravity 自动判定执行与权限边界。", danger: false },
    { value: "accept-edits", label: "自动允许编辑", hint: "传入 --mode accept-edits，自动放行文件编辑操作。", danger: false },
    { value: "plan", label: "仅规划 (Plan)", hint: "传入 --mode plan，只读分析与规划方案，不直接修改文件。", danger: false },
    { value: "sandbox", label: "沙箱受限", hint: "传入 --sandbox，在受限终端沙箱中运行。", danger: false },
    {
      value: "turbo",
      label: "Turbo（全部放行）",
      hint: "传入 --dangerously-skip-permissions，自动放行全部工具权限请求（高风险）。",
      danger: true,
      confirmMessage: "启用 Turbo 模式后，Antigravity 将传入 --dangerously-skip-permissions 自动放行所有工具与命令权限请求。此选择将在重启后保留。确定启用？",
    },
  ],
  thinkingLevels: [],
  thinkingEmbedded: true,
  supportsApprovals: false,
  supportsStreaming: true,
  supportsContinue: true,
  continueRequiresCwd: false,
  supportsSteer: true,
  supportsAttachments: true,
  maxImageBytes: null,
  supportsNativeSystemPrompt: false,
  supportsCatalog: true,
  magpieProviderPattern: /agy|antigravity/i,
  picker: agyPicker,
};

export default buildAgentManifest(AGENT_DEF);
