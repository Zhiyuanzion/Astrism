import { buildAgentManifest } from "../agents/factory.js";

export const AGENT_DEF = {
  key: "native", aliases: ["aster", "astrism-aster", "astrism aster", "astrism-native", "astrism native"], dispatchKey: "native",
  swarmAgentType: "native", magpieId: "native", name: "Aster", shortName: "Aster",
  theme: { color: "#6989b8", badge: "A" }, accent: "blue", icon: "blocks",
  description: "独立的内置 Agent，通过 Magpie 选择模型，在应用中执行 Astrism 原生工具；不启动 CLI、Herdr 或 MCP 服务。",
  permissions: [
    { value: "confirm", label: "变更审批", hint: "只读自动执行；写入、命令和派发必须逐次确认。", danger: false },
    { value: "readonly", label: "只读", hint: "仅查询或渲染，不执行状态变更。", danger: false },
  ],
  thinkingLevels: ["low", "medium", "high", "xhigh", "max", "ultra"],
  thinkingEmbedded: false, supportsApprovals: true, supportsStreaming: true,
  supportsContinue: true, continueRequiresCwd: true, supportsSteer: false,
  supportsAttachments: false, maxImageBytes: null, supportsNativeSystemPrompt: true,
  supportsCatalog: true, magpieMatchesAny: true,
};
const manifest = buildAgentManifest(AGENT_DEF);
// Native has no CLI executable or startup arguments.
manifest.fields = manifest.fields.filter(f => f.key !== "cli_path" && f.key !== "extra_args");
manifest.fields[0].placeholder = "留空采用逐次变更审批";
manifest.fields[1].placeholder = "留空跟随 Magpie 模型";
export default manifest;
