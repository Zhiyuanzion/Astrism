// Trusted code is part of the application build. An inactive plugin contributes
// only its manifest. Modules, service requests and CSS are loaded on activation.
import { adapterManifest } from "./agent-adapter/manifest.js";
import { buildAgentListing, buildAgentManifest, createAgentPlugin, createAgentPreview, legacyAgentDefinition } from "./agents/factory.js";
import magpie from "./magpie/manifest.js";
import polarizer from "./polarizer/manifest.js";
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
import agentClaude, { AGENT_DEF as claudeCatalog } from "./agent-claude/manifest.js";
import agentCodex, { AGENT_DEF as codexCatalog } from "./agent-codex/manifest.js";
import agentPi, { AGENT_DEF as piCatalog } from "./agent-pi/manifest.js";
import agentOmp, { AGENT_DEF as ompCatalog } from "./agent-omp/manifest.js";
import agentAgy, { AGENT_DEF as agyCatalog } from "./agent-agy/manifest.js";
import agentDsh, { AGENT_DEF as dshCatalog } from "./agent-dsh/manifest.js";
import agentKimi, { AGENT_DEF as kimiCatalog } from "./agent-kimi/manifest.js";
import agentNative from "./agent-native/manifest.js";

// Only discovery metadata is registered before a managed adapter is installed.
function managedListing(manifest, catalog, uiLoader = null, style = null) {
  return { manifest, catalog, uiLoader, style, managed: true };
}

export function managedAgentDefinition(listing, info) {
  const pkg = info.agentPackage;
  const def = pkg?.definition
    ? { ...pkg.definition, ...listing.catalog }
    : legacyAgentDefinition(listing.catalog, info.agentCapabilities);
  // Native connection keys and identity come from the existing catalog.
  return def;
}

export function hydrateManagedAgent(listing, info) {
  if (!listing.managed) return listing;
  if (!info?.installed) return managedListing(buildAgentListing(listing.catalog), listing.catalog, listing.uiLoader, listing.style);
  const def = managedAgentDefinition(listing, info);
  const manifest = buildAgentManifest(def);
  manifest.version = info.agentPackage?.version || listing.manifest.version;
  return {
    ...listing,
    manifest,
    async load() {
      const ui = listing.uiLoader ? await listing.uiLoader() : null;
      return createAgentPlugin({ ...def, ui, picker: ui?.picker || null });
    },
    preview: async () => ({ preview: createAgentPreview(def) }),
  };
}

export const bundled = [
  {
    manifest: magpie,
    load: () => import("./magpie/index.js"),
    preview: () => import("./magpie/preview.js"),
    style: new URL("./magpie/style.css", import.meta.url).href,
  },
  {
    manifest: polarizer,
    load: () => import("./polarizer/index.js"),
    preview: () => import("./polarizer/preview.js"),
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
  managedListing(agentClaude, claudeCatalog),
  managedListing(agentCodex, codexCatalog, () => import("./agent-codex/picker.js").then(m => ({picker:m.codexPicker})), new URL("./agent-codex/style.css", import.meta.url).href),
  managedListing(agentPi, piCatalog),
  managedListing(agentOmp, ompCatalog),
  managedListing(agentAgy, agyCatalog, () => import("./agent-agy/picker.js").then(m => ({picker:m.agyPicker})), new URL("./agent-agy/style.css", import.meta.url).href),
  managedListing(agentDsh, dshCatalog),
  managedListing(agentKimi, kimiCatalog, () => import("./agent-kimi/ui.js").then(m => m.kimiUi), new URL("./agent-kimi/style.css", import.meta.url).href),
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
