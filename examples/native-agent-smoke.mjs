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
assert.equal(canonicalAgentKey("Astrism Native"), "native");
const entry = bundled.find(p => p.manifest.id === "agent-native");
assert(entry);
assert(!entry.manifest.fields.some(f => ["cli_path","extra_args"].includes(f.key)));
assert(agentFallbackDescriptor("native").supportsApprovals);
const agent = (await api.listAgents()).find(a => a.agent_type === "native");
assert.equal(agent.transport, "builtin");
assert.equal(agent.executable, null);
const catalog = await api.herdrAgentCatalog("native");
assert(catalog.models.length > 0);
assert(catalog.source.includes("Native"));
const session = await api.herdrAgentCreate("native", "D:\\project", "native fixture", catalog.models[0].id);
assert.equal(session.agent, "native");
assert.equal(session.model, catalog.models[0].id);
console.log("Native agent registry, model picker and managed conversation route: PASS (browser preview)");
