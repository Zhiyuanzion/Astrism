import { buildAgentManifest } from "../agents/shared.js";

export const AGENT_DEF = {
  key: "agy",
  aliases: ["antigravity"],
  name: "Antigravity",
  accent: "violet",
  icon: "compass",
  description: "本地 Antigravity (agy) CLI 代理插件，思考等级随模型 ID 内嵌，提供独立权限与参数配置。",
  cliPlaceholder: "留空自动探测 agy",
  permissions: [
    { value: "inherit", label: "跟随 CLI", hint: "沿用 Antigravity CLI 本机权限配置。", danger: false },
    { value: "readonly", label: "只读", hint: "仅允许只读检查操作，避免修改工作区。", danger: false },
    { value: "standard", label: "标准", hint: "使用 Antigravity 默认执行模式。", danger: false },
    {
      value: "yolo",
      label: "自动执行",
      hint: "放宽交互限制并自动执行工具调用。仅用于可信任务。",
      danger: true,
      confirmMessage: "启用自动执行后，Antigravity 将放宽工具执行限制。此选择将在重启后保留。确定启用？",
    },
  ],
  thinkingLevels: [],
  thinkingEmbedded: true,
  supportsApprovals: false,
  supportsStreaming: false,
};

export default buildAgentManifest(AGENT_DEF);
