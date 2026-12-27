// Only the native registry supplies launch profiles. A package file cannot supply a loader.
export function adapterManifest(agent) {
  if (!/^ext-\d+-\d+$/.test(agent.id) || !["cli", "acp"].includes(agent.adapter?.transport))
    throw Error("无效的 Agent 适配清单");
  return {
    id: "agent-" + agent.id, apiVersion: 1, version: "1.0.0",
    name: agent.name, description: agent.adapter.description,
    author: agent.adapter.registry ? "ACP Registry" : "本地 Agent 插件", category: "Agent · " + agent.adapter.transport.toUpperCase(),
    icon: "blocks", accent: "blue",
    permissions: ["services", "commands", "workspace"],
    services: ["agent:" + agent.id],
  };
}
