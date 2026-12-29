// Trusted code is part of the application build. An inactive plugin contributes
// only its manifest. Modules, service requests and CSS are loaded on activation.
import { adapterManifest } from "./agent-adapter/manifest.js";
import gateway from "./gateway/manifest.js";
import magpie from "./magpie/manifest.js";
import localLlm from "./local-llm/manifest.js";
import downloads from "./aria2/manifest.js";
import trail from "./trail/manifest.js";
import iris from "./iris/manifest.js";
import lumen from "./lumen/manifest.js";
import mirage from "./mirage/manifest.js";
import spark from "./spark/manifest.js";
import galaxia from "./galaxia/manifest.js";
import stella from "./stella/manifest.js";
import swarmRooms from "./swarm-rooms/manifest.js";
import agentClaude from "./agent-claude/manifest.js";
import agentCodex from "./agent-codex/manifest.js";
import agentPi from "./agent-pi/manifest.js";
import agentOmp from "./agent-omp/manifest.js";
import agentAgy from "./agent-agy/manifest.js";
import agentDsh from "./agent-dsh/manifest.js";
import agentNative from "./agent-native/manifest.js";

export const bundled = [
  {
    manifest: gateway,
    load: () => import("./gateway/index.js"),
    preview: () => import("./gateway/preview.js"),
  },
  {
    manifest: magpie,
    load: () => import("./magpie/index.js"),
    preview: () => import("./magpie/preview.js"),
    style: new URL("./magpie/style.css", import.meta.url).href,
  },
  {
    manifest: localLlm,
    load: () => import("./local-llm/index.js"),
    preview: () => import("./local-llm/preview.js"),
    style: new URL("./local-llm/style.css", import.meta.url).href,
  },
  {
    manifest: downloads,
    load: () => import("./aria2/index.js"),
    preview: () => import("./aria2/preview.js"),
    style: new URL("./aria2/style.css", import.meta.url).href,
  },
  { manifest: trail, load: () => import("./trail/index.js") },
  {
    manifest: iris,
    load: () => import("./iris/index.js"),
    style: new URL("./iris/style.css", import.meta.url).href,
  },
  {
    manifest: lumen,
    load: () => import("./lumen/index.js"),
    preview: () => import("./lumen/preview.js"),
  },
  {
    manifest: mirage,
    load: () => import("./mirage/index.js"),
    preview: () => import("./mirage/preview.js"),
    style: new URL("./mirage/style.css", import.meta.url).href,
  },
  {
    manifest: spark,
    load: () => import("./spark/index.js"),
    preview: () => import("./spark/preview.js"),
  },
  {
    manifest: galaxia,
    load: () => import("./galaxia/index.js"),
  },
  {
    manifest: stella,
    load: () => import("./stella/index.js"),
  },
  {
    manifest: swarmRooms,
    load: () => import("./swarm-rooms/index.js"),
  },
  {
    manifest: agentClaude,
    load: () => import("./agent-claude/index.js"),
    preview: () => import("./agent-claude/preview.js"),
  },
  {
    manifest: agentCodex,
    load: () => import("./agent-codex/index.js"),
    preview: () => import("./agent-codex/preview.js"),
  },
  {
    manifest: agentPi,
    load: () => import("./agent-pi/index.js"),
    preview: () => import("./agent-pi/preview.js"),
  },
  {
    manifest: agentOmp,
    load: () => import("./agent-omp/index.js"),
    preview: () => import("./agent-omp/preview.js"),
  },
  {
    manifest: agentAgy,
    load: () => import("./agent-agy/index.js"),
    preview: () => import("./agent-agy/preview.js"),
  },
  {
    manifest: agentDsh,
    load: () => import("./agent-dsh/index.js"),
    preview: () => import("./agent-dsh/preview.js"),
  },
  { manifest: agentNative, load: () => import("./agent-native/index.js"), preview: () => import("./agent-native/preview.js") },
];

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
