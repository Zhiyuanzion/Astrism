import { buildAgentManifest } from "../agents/shared.js";

export const AGENT_DEF = {
  key: "codex",
  name: "Codex",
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
  thinkingLevels: ["low", "medium", "high", "xhigh"],
  thinkingEmbedded: false,
  supportsApprovals: true,
  supportsStreaming: true,
};

export default buildAgentManifest(AGENT_DEF);
