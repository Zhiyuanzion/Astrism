import { buildAgentManifest } from "../agents/factory.js";

export const AGENT_DEF = {
  key: "kimi",
  aliases: ["kimi-code"],
  dispatchKey: "kimi",
  galaxiaAgentType: "kimi",
  magpieId: "kimi",
  name: "Kimi Code",
  shortName: "Kimi",
  avatar: "plugins/agent-kimi/kimi.svg",
  theme: { color: "#4263eb", badge: "K" },
  accent: "blue",
  icon: "terminal",
  description: "Kimi Code CLI · ACP 对话 · KAP 协作",
  cliPlaceholder: "留空自动探测 kimi",
  permissions: [
    { value: "inherit", label: "跟随 CLI", danger: false },
    { value: "default", label: "手动审批", danger: false },
    { value: "plan", label: "计划模式", danger: false },
    { value: "yolo", label: "自动执行", hint: "敏感操作仍可能询问", danger: true },
    { value: "auto", label: "无人值守", hint: "遵循 Kimi 的显式拒绝规则", danger: true },
  ],
  thinkingLevels: [],
  thinkingEmbedded: false,
  supportsApprovals: true,
  supportsStreaming: true,
  supportsContinue: true,
  continueRequiresCwd: true,
  supportsSteer: true,
  supportsAttachments: true,
  supportsNativeSystemPrompt: false,
  supportsCatalog: true,
};

const manifest = buildAgentManifest(AGENT_DEF);
// Permissions, tools, skills and hooks belong to the native Kimi profile.
// Don't present CLI flags that cannot be applied in ACP mode.
manifest.fields = manifest.fields.filter(f => !["allowed_tools","disallowed_tools","extra_args"].includes(f.key));
export default manifest;
