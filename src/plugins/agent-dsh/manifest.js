import { buildAgentListing } from "../agents/factory.js";

// Discovery metadata only; the installed adapter definition is supplied by its package.
export const AGENT_DEF = {
  "key": "dsh",
  "aliases": [
    "deepseek"
  ],
  "dispatchKey": "dsh",
  "galaxiaAgentType": "dsh",
  "magpieId": "dsh",
  "name": "DSH",
  "shortName": "DSH",
  "avatar": "assets/agents/deepseek.webp",
  "theme": {
    "color": "#0284c7",
    "badge": "DSH"
  },
  "accent": "blue",
  "icon": "note",
  "description": "本地 DeepSeek Harness (dsh) CLI 代理插件，提供独立权限模式、工具限制与参数配置。"
};
export default buildAgentListing(AGENT_DEF);
