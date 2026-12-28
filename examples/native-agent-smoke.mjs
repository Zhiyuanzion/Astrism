// Browser-preview registry and picker smoke test. No paid model calls, local
// CLI, Herdr server or MCP is required to select/create the built-in agent.
import assert from "node:assert/strict";
globalThis.window = {};
const kv = new Map();
globalThis.localStorage = { getItem: k => kv.get(k) ?? null, setItem: (k,v) => kv.set(k,v) };
const { bundled } = await import("../src/plugins/registry.js");
const { BUILTIN_AGENT_KEYS, canonicalAgentKey, agentFallbackDescriptor } = await import("../src/plugins/agents/shared.js");
const { api } = await import("../src/scripts/api.js");
assert(BUILTIN_AGENT_KEYS.includes("native"));
for (const alias of ["native","Astrism Native","astrism-native","Aureole","Astrism Aureole","astrism-aureole","Aster","Astrism Aster","astrism-aster"])
  assert.equal(canonicalAgentKey(alias), "native");
const entry = bundled.find(p => p.manifest.id === "agent-native");
assert(entry);
assert.equal(entry.manifest.name, "Aureole");
assert(!entry.manifest.fields.some(f => ["cli_path","extra_args"].includes(f.key)));
assert.equal(entry.manifest.fields.find(f => f.key === "lsp_servers")?.default, "");
assert(agentFallbackDescriptor("native").supportsApprovals);
assert.equal(agentFallbackDescriptor("native").name, "Aureole");
assert.equal(agentFallbackDescriptor("Aureole").theme.badge, "A");
assert.equal(agentFallbackDescriptor("Aster").name, "Aureole");
assert.equal(agentFallbackDescriptor("Aureole").avatar, "assets/agents/aster.svg");
const agent = (await api.listAgents()).find(a => a.agent_type === "native");
assert.equal(agent.name, "Aureole");
assert.equal(agent.transport, "builtin");
assert.equal(agent.executable, null);
const catalog = await api.herdrAgentCatalog("native");
assert(catalog.models.length > 0);
assert(catalog.source.includes("Aureole"));
const session = await api.herdrAgentCreate("native", "D:\\project", "native fixture", catalog.models[0].id);
assert.equal(session.agent, "native");
assert.equal(session.model, catalog.models[0].id);
// Adding a member must not assign a specialty based on the Agent type.
const created = await api.galaxiaCreateRoom("Role fixture", [], null, "D:\\project", [
  { agent_type:"native" }, { agent_type:"codex", role:"  资料整理  " },
]);
const room = created.swarm_rooms[0];
assert.equal(room.members[0].role, "");
assert.equal(room.members[0].display_name, "Aureole");
assert.equal(room.members[1].role, "资料整理");
const added = await api.galaxiaAddMember(room.id, "native", "  ");
assert.equal(added.swarm_rooms[0].members[2].id, "native-2");
assert.equal(added.swarm_rooms[0].members[2].role, "");
const renamed = await api.galaxiaUpdateMember(room.id, "codex", {displayName:"B"});
assert.equal(renamed.swarm_rooms[0].members[1].role, "资料整理");
const cleared = await api.galaxiaUpdateMember(room.id, "codex", {role:""});
assert.equal(cleared.swarm_rooms[0].members[1].role, "");
console.log("Aureole registry, model picker, conversations and optional Galaxia roles: PASS (browser preview)");
