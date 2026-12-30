import { buildAgentListing } from "../agents/factory.js";

// Discovery metadata only; the installed adapter definition is supplied by its package.
export const AGENT_DEF = {
  localAcp: true,
  "key": "claude",
  "aliases": [
    "claude-code",
    "claude code",
    "cc"
  ],
  "dispatchKey": "claude",
  "galaxiaAgentType": "claude",
  "magpieId": "claude",
  "name": "Claude Code",
  "shortName": "Claude",
  "avatar": "assets/agents/claude.webp",
  "theme": {
    "color": "#d97706",
    "badge": "CC"
  },
  "accent": "violet",
  "icon": "blocks",
  "description": "本地 Claude Code CLI 代理插件，提供独立权限模式、思考等级（low/medium/high/max）、工具白名单与参数配置。"
};
export default buildAgentListing(AGENT_DEF);
