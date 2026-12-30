import { resolveAgentDef } from "../agents/shared.js";
// Known brand logos for ACP Registry / adapter agents.
const ADAPTER_LOGOS = {
  qoder: "assets/agents/qoder.svg",
};

export function adapterLogo(agent) {
  const regId = String(agent?.adapter?.registry?.id || "").trim().toLowerCase();
  if (regId && Object.hasOwn(ADAPTER_LOGOS, regId)) return ADAPTER_LOGOS[regId];
  const name = String(agent?.name || "").trim().toLowerCase();
  const catalog = resolveAgentDef(regId) || resolveAgentDef(name);
  if (catalog?.avatar) return catalog.avatar;
  for (const [key, url] of Object.entries(ADAPTER_LOGOS)) {
    if (name === key || name.startsWith(key + " ") || name.includes(key)) return url;
  }
  return "";
}

// Only the native registry supplies launch profiles. A package file cannot supply a loader.
export function adapterManifest(agent) {
  if (!/^ext-\d+-\d+$/.test(agent.id) || !["cli", "acp"].includes(agent.adapter?.transport))
    throw Error("无效的 Agent 适配清单");
  const logo = adapterLogo(agent);
  return {
    id: "agent-" + agent.id, apiVersion: 1, version: "1.0.0",
    name: agent.name, description: agent.adapter.description,
    author: agent.adapter.registry ? "ACP Registry" : "本地 Agent 插件", category: "Agent · " + agent.adapter.transport.toUpperCase(),
    icon: "blocks", logo, accent: "blue",
    permissions: ["services", "commands", "workspace"],
    services: ["agent:" + agent.id],
  };
}
