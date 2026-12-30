import { buildAgentListing } from "../agents/factory.js";

// Discovery metadata only; the installed adapter definition is supplied by its package.
export const AGENT_DEF = {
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
