import { buildAgentListing } from "../agents/factory.js";

// Discovery metadata only; the installed adapter definition is supplied by its package.
export const AGENT_DEF = {
  localAcp: true,
  magpieMatchesAny: true,
  "key": "pi",
  "aliases": [
    "pi-agent",
    "pi coding agent"
  ],
  "dispatchKey": "pi",
  "galaxiaAgentType": "pi",
  "magpieId": "pi",
  "name": "Pi",
  "shortName": "Pi",
  "avatar": "assets/agents/pi.webp",
  "theme": {
    "color": "#64748b",
    "badge": "Pi"
  },
  "accent": "teal",
  "icon": "compass",
  "description": "本地 Pi Coding Agent CLI 代理插件，提供独立权限模式、思考等级与工具/参数配置。"
};
export default buildAgentListing(AGENT_DEF);
