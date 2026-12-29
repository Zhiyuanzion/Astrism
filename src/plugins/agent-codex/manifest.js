import { buildAgentManifest } from "../agents/factory.js";
import { codexPicker } from "./picker.js";

export const AGENT_DEF = {
  key: "codex",
  aliases: ["codex-cli", "openai codex"],
  fuzzyKeywords: ["openai"],
  dispatchKey: "codex",
  galaxiaAgentType: "codex",
  magpieId: "codex",
  name: "Codex",
  shortName: "Codex",
  avatar: "assets/agents/codex.png",
  theme: { color: "#138a57", badge: "CDX" },
  accent: "blue",
  icon: "blocks",
  description: "本地 Codex CLI 代理插件，提供独立审批与沙箱权限模式、思考等级与参数配置。",
  cliPlaceholder: "留空自动探测 codex",
  permissions: [
    { value: "inherit", label: "跟随 CLI", hint: "沿用本机 CLI 的审批策略与沙箱。需要审批时由你决定。", danger: false },
    { value: "readonly", label: "只读", hint: "只读沙箱，禁止提权。无法写入项目。", danger: false },
    { value: "ask", label: "严格审批", hint: "工作区内可写，执行不受信任的命令前请求审批。", danger: false },
    { value: "auto", label: "按需审批", hint: "工作区内可写，需要额外权限时请求审批。", danger: false },
    {
      value: "yolo",
      label: "YOLO",
      hint: "不等待审批，允许完全访问本机。仅用于可信任务。",
      danger: true,
      confirmMessage: "启用 YOLO 后，普通 Codex 对话将跳过命令审批并获得完整文件和网络访问权限，可能修改或删除工作区以外的文件。此选择将在重启后保留。确定启用？",
    },
  ],
  thinkingLevels: ["low", "medium", "high", "xhigh", "max", "ultra", "persistent"],
  thinkingEmbedded: false,
  supportsApprovals: true,
  supportsStreaming: true,
  supportsContinue: true,
  continueRequiresCwd: true,
  supportsSteer: true,
  supportsAttachments: true,
  maxImageBytes: null,
  supportsNativeSystemPrompt: true,
  supportsCatalog: true,
  magpieProviderPattern: /codex|openai|chatgpt/i,
  picker: codexPicker,
  extraFields: [
    {
      key: "fast_mode",
      label: "快速模式 (Fast Mode)",
      type: "checkbox",
      default: false,
      hint: "启用 Codex service_tier=fast，提升响应速度（会消耗更多额度）。",
    },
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
