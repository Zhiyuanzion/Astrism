import { buildAgentListing } from "../agents/factory.js";

// Discovery metadata only; the installed adapter definition is supplied by its package.
export const AGENT_DEF = {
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
