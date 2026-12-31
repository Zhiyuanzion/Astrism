import { buildAgentListing } from "../agents/factory.js";

// Discovery metadata only; the installed adapter definition is supplied by its package.
export const AGENT_DEF = {
  magpieMatchesAny: true,
  "key": "omp",
  "aliases": [
    "oh-my-pi",
    "oh my pi"
  ],
  "dispatchKey": "omp",
  "galaxiaAgentType": "custom:omp",
  "magpieId": "omp",
  "name": "OMP",
  "shortName": "OMP",
  "avatar": "assets/agents/omp.png",
  "theme": {
    "color": "#7c3aed",
    "badge": "OMP"
  },
  "accent": "teal",
  "icon": "compass",
  "description": "OMP · 原生 ACP 代理插件，提供独立权限模式与思考等级配置。"
};
export default buildAgentListing(AGENT_DEF);
