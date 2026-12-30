import { buildAgentListing } from "../agents/factory.js";

// Discovery metadata only; the installed adapter definition is supplied by its package.
export const AGENT_DEF = {
  "key": "kimi",
  "aliases": [
    "kimi-code"
  ],
  "dispatchKey": "kimi",
  "galaxiaAgentType": "kimi",
  "magpieId": "kimi",
  "name": "Kimi Code",
  "shortName": "Kimi",
  "avatar": "plugins/agent-kimi/kimi.svg",
  "theme": {
    "color": "#4263eb",
    "badge": "K"
  },
  "accent": "blue",
  "icon": "terminal",
  "description": "Kimi Code CLI · ACP 对话 · KAP 协作"
};
export default buildAgentListing(AGENT_DEF);
