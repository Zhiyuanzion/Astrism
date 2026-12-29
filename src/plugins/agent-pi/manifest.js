import { buildAgentManifest } from "../agents/factory.js";

export const AGENT_DEF = {
  key: "pi",
  aliases: ["pi-agent", "pi coding agent"],
  dispatchKey: "pi",
  galaxiaAgentType: "pi",
  magpieId: "pi",
  name: "Pi",
  shortName: "Pi",
  avatar: "assets/agents/pi.webp",
  theme: { color: "#64748b", badge: "Pi" },
  accent: "teal",
  icon: "compass",
  description: "本地 Pi Coding Agent CLI 代理插件，提供独立权限模式、思考等级与工具/参数配置。",
  cliPlaceholder: "留空自动探测 pi",
  permissions: [
    { value: "inherit", label: "跟随 CLI", hint: "沿用 Pi 本机工具与审批配置。", danger: false },
    { value: "readonly", label: "只读", hint: "仅允许只读检查工具（read/grep/find/ls），避免写入工作区。", danger: false },
    { value: "standard", label: "标准", hint: "使用 Pi 默认工具集执行任务。", danger: false },
    {
      value: "yolo",
      label: "自动执行",
      hint: "减少交互限制并自动允许工具调用。仅用于可信任务。",
      danger: true,
      confirmMessage: "启用自动执行后，Pi 将放宽工具执行限制。此选择将在重启后保留。确定启用？",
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
  extraFields: [
    {
      key: "acp_adapter_path",
      label: "本地 ACP 适配器",
      type: "select",
      options: [{ value: "", label: "自动（优先官方 ACP，未安装时回退 CLI）" }],
      default: "",
      hint: "指定本机 ACP 可执行文件后将通过 Herdr 保活 + ACP 传输运行；留空自动使用官方 ACP 连接或回退 CLI。",
    },
  ],
};

export default buildAgentManifest(AGENT_DEF);
