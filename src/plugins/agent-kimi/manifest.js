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
  "avatar": "assets/agents/kimi.webp",
  "theme": {
    "color": "#4f6ef7",
    "badge": "KIMI"
  },
  "accent": "lunar",
  "icon": "terminal",
  "description": "Kimi Code · 原生 ACP · KAP 协作"
};
export default buildAgentListing(AGENT_DEF);
