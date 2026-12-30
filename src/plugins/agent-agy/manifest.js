import { buildAgentListing } from "../agents/factory.js";

// Discovery metadata only; the installed adapter definition is supplied by its package.
export const gijinka = {
    key: "agy",
    code: "02",
    agentType: "antigravity",
    house: "Google Antigravity",
    img: "assets/gijinka/agy.webp",
    title: "Gemini 娘",
    color: "#256ce0",
    glow: "rgba(37, 108, 224, 0.26)",
    soft: "rgba(37, 108, 224, 0.10)",
    test: (p) => /^(agy-cli|agy|antigravity)$/i.test(String(p || "").trim()),
    frame: [0.50,  0.012, 0.74],
  style: new URL("./identity.css", import.meta.url).href,
};

export const AGENT_DEF = {
  gijinka,
  "key": "agy",
  "aliases": [
    "antigravity",
    "google antigravity",
    "agy-cli"
  ],
  "fuzzyKeywords": [
    "gemini"
  ],
  "dispatchKey": "antigravity",
  "galaxiaAgentType": "antigravity",
  "magpieId": "antigravity",
  "name": "Antigravity",
  "shortName": "Antigravity",
  "avatar": "assets/agents/antigravity.webp",
  "theme": {
    "color": "#256ce0",
    "badge": "AGY"
  },
  "accent": "violet",
  "icon": "compass",
  "description": "本地 Antigravity (agy) CLI 代理插件，思考等级随模型 ID 内嵌，提供独立权限与参数配置。"
};
export default buildAgentListing(AGENT_DEF);
