import { buildAgentManifest } from "../agents/shared.js";

export const AGENT_DEF = {
  key: "claude",
  name: "Claude Code",
  accent: "violet",
  icon: "blocks",
  description: "本地 Claude Code CLI 代理插件，提供独立权限模式、思考等级（low/medium/high/max）、工具白名单与参数配置。",
  cliPlaceholder: "留空自动探测 claude",
  permissions: [
    { value: "inherit", label: "跟随 CLI", hint: "使用 Claude Code 本机权限配置。", danger: false },
    { value: "default", label: "标准", hint: "使用标准权限规则，需要授权时询问。", danger: false },
    { value: "acceptEdits", label: "自动编辑", hint: "自动允许工作区编辑和部分文件操作，其他操作仍可能询问。", danger: false },
    { value: "auto", label: "自动审核", hint: "由 Claude Code 自动审核操作，需本机版本、模型和账号支持。", danger: false },
    { value: "plan", label: "计划", hint: "先分析并制定计划。", danger: false },
    { value: "dontAsk", label: "不询问并拒绝", hint: "自动拒绝需要询问的操作，已允许的操作照常执行。", danger: false },
    {
      value: "bypassPermissions",
      label: "YOLO",
      hint: "跳过常规权限检查，可能修改或删除工作区外的文件。",
      danger: true,
      confirmMessage: "Claude Code 将跳过常规权限检查，可能修改或删除工作区外的文件。此设置重启后保留。确定启用？",
    },
  ],
  thinkingLevels: ["low", "medium", "high", "max"],
  thinkingEmbedded: false,
  supportsApprovals: true,
  supportsStreaming: true,
};

export default buildAgentManifest(AGENT_DEF);
