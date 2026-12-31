import { buildAgentListing } from "../agents/factory.js";

// Discovery metadata only; the installed adapter definition is supplied by its package.
export const gijinka = {
    key: "codex",
    code: "01",
    agentType: "codex",
    house: "OpenAI Codex",
    img: "assets/gijinka/codex.webp",
    title: "GPT 娘",
    color: "#8b7ad6",
    glow: "rgba(139, 122, 214, 0.28)",
    soft: "rgba(139, 122, 214, 0.12)",
    test: (p) => /^(codex|gpt|chatgpt|openai)$/i.test(String(p || "").trim()),
    frame: [0.50, -0.107, 0.94],
  style: new URL("./identity.css", import.meta.url).href,
};

export const AGENT_DEF = {
  localAcp: true,
  extraFields: [{ key: "fast_mode", label: "快速模式 (Fast Mode)", type: "checkbox", default: false, inlineHint: true }],
  settingSummary: settings => settings?.fast_mode ? "快速模式" : "",
  gijinka,
  "key": "codex",
  "aliases": [
    "codex-cli",
    "openai codex"
  ],
  "fuzzyKeywords": [
    "openai"
  ],
  "dispatchKey": "codex",
  "galaxiaAgentType": "codex",
  "magpieId": "codex",
  "name": "Codex",
  "shortName": "Codex",
  "avatar": "assets/agents/codex.png",
  "theme": {
    "color": "#138a57",
    "badge": "CDX"
  },
  "accent": "blue",
  "icon": "blocks",
  "description": "本地 Codex CLI 代理插件，提供独立审批与沙箱权限模式、思考等级与参数配置。"
};
export default buildAgentListing(AGENT_DEF);
