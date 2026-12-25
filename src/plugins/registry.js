// Trusted code is part of the application build. An inactive plugin contributes
// only its manifest. Modules, service requests and CSS are loaded on activation.
import gateway from "./magpie/manifest.js";
import downloads from "./aria2/manifest.js";
import intelligentUi from "./intelligent-ui/manifest.js";
import rolllogDreaming from "./rolllog-dreaming/manifest.js";
import composerPredictions from "./composer-predictions/manifest.js";
import swarmHive from "./swarm-hive/manifest.js";
import agentClaude from "./agent-claude/manifest.js";
import agentCodex from "./agent-codex/manifest.js";
import agentPi from "./agent-pi/manifest.js";
import agentOmp from "./agent-omp/manifest.js";
import agentAgy from "./agent-agy/manifest.js";
import agentDsh from "./agent-dsh/manifest.js";

export const bundled = [
  {
    manifest: gateway,
    load: () => import("./magpie/index.js"),
    preview: () => import("./magpie/preview.js"),
    style: new URL("./magpie/style.css", import.meta.url).href,
  },
  {
    manifest: downloads,
    load: () => import("./aria2/index.js"),
    preview: () => import("./aria2/preview.js"),
    style: new URL("./aria2/style.css", import.meta.url).href,
  },
  {
    manifest: intelligentUi,
    load: () => import("./intelligent-ui/index.js"),
    style: new URL("./intelligent-ui/style.css", import.meta.url).href,
  },
  {
    manifest: rolllogDreaming,
    load: () => import("./rolllog-dreaming/index.js"),
    preview: () => import("./rolllog-dreaming/preview.js"),
    style: new URL("./rolllog-dreaming/style.css", import.meta.url).href,
  },
  {
    manifest: composerPredictions,
    load: () => import("./composer-predictions/index.js"),
    preview: () => import("./composer-predictions/preview.js"),
  },
  {
    manifest: swarmHive,
    load: () => import("./swarm-hive/index.js"),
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
];
