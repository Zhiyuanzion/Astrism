import { buildAgentManifest } from "../agents/factory.js";

export const AGENT_DEF = {
  key: "native", aliases: ["aureole", "astrism-aureole", "astrism aureole", "aster", "astrism-aster", "astrism aster", "astrism-native", "astrism native"], dispatchKey: "native",
  galaxiaAgentType: "native", magpieId: "native", name: "Aureole", shortName: "Aureole",
  theme: { color: "#6989b8", badge: "A" }, accent: "blue", icon: "aster",
  avatar: "assets/agents/aster.svg",
  description: "独立的内置 Agent，通过 Magpie 选择模型，在应用中执行内置工具；不启动 CLI、Herdr 或 MCP 服务。",
  permissions: [
    { value: "confirm", label: "变更审批", hint: "只读自动执行；写入、命令和派发必须逐次确认。", danger: false },
    { value: "acceptEdits", label: "自动编辑", hint: "文件写入自动执行，命令、插件变更和派发仍需确认。", danger: false },
    { value: "auto", label: "自动执行", hint: "文件写入、本机命令、插件变更和派发均不逐次询问。命令不在沙箱内运行。", danger: true },
    { value: "readonly", label: "只读", hint: "仅查询或渲染，不执行状态变更。", danger: false },
  ],
  thinkingLevels: ["low", "medium", "high", "xhigh", "max", "ultra"],
  thinkingEmbedded: false, supportsApprovals: true, supportsStreaming: true,
  supportsContinue: true, continueRequiresCwd: true, supportsSteer: false,
  supportsAttachments: false, maxImageBytes: null, supportsNativeSystemPrompt: true,
  supportsCatalog: true, magpieMatchesAny: true,
};
const manifest = buildAgentManifest(AGENT_DEF);
// Aureole has no CLI executable or startup arguments.
manifest.fields = manifest.fields.filter(f => f.key !== "cli_path" && f.key !== "extra_args");
manifest.fields[0].placeholder = "留空采用逐次变更审批";
manifest.fields[1].placeholder = "留空跟随 Magpie 模型";
manifest.fields.push({
  key: "lsp_servers",
  label: "LSP 语言服务器（可信工作树 · JSON）",
  type: "text",
  default: "",
  placeholder: '[{"language":"rust","extensions":["rs"],"workspace":"D:/repo","program":"C:/Tools/rust-analyzer.exe","args":[]}]',
  hint: "可配置多种语言；仅在明确匹配的工作树启动已安装的可信程序。服务器自身可索引/执行构建，请只对可信项目配置。留空禁用；不自动安装，不执行 LSP 写入/命令请求。",
});
export default manifest;
