import { discovery } from "./discovery.js";
import { buildAgentListing } from "../agents/factory.js";

// Discovery metadata only; the installed adapter definition is supplied by its package.
export const gijinka = {
    key: "kimi",
    code: "06",
    agentType: "kimi",
    house: "Moonshot Kimi",
    img: "assets/gijinka/kimi.webp",
    title: "Kimi 娘",
    color: "#6572b8",
    glow: "rgba(101, 114, 184, 0.26)",
    soft: "rgba(101, 114, 184, 0.10)",
    test: (p) => /^(kimi|moonshot)$/i.test(String(p || "").trim()),
    frame: [0.50, -0.095, 0.86],
  style: new URL("./identity.css", import.meta.url).href,
};

export const AGENT_DEF = {
  omitSettingsFields: ["allowed_tools", "disallowed_tools", "extra_args"],
  gijinka,
  "key": "kimi",
  discovery,
  "aliases": [
    "kimi-code"
  ],
  "dispatchKey": "kimi",
  "galaxiaAgentType": "kimi",
  "magpieId": "kimi",
  "name": "Kimi Code",
  "shortName": "Kimi",
  "avatar": "plugins/agent-kimi/kimi.webp",
  "theme": {
    "color": "#4f6ef7",
    "badge": "KIMI"
  },
  "accent": "lunar",
  "icon": "terminal",
  "description": "Kimi Code · 原生 ACP · KAP 协作"
};
export default buildAgentListing(AGENT_DEF);
