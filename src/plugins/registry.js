// Profiles created by the user's ACP/CLI configuration share the generic adapter.
import { adapterManifest } from "./agent-adapter/manifest.js";

export function generatedAgentPlugin(agent) {
  return {
    manifest: adapterManifest(agent),
    agent,
    async load() {
      const { activateAdapter } = await import("./agent-adapter/index.js");
      return { activate: ctx => activateAdapter(ctx, agent) };
    },
  };
}
