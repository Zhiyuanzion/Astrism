// Agent identities and capabilities follow the current service generation.
import { fallbackAgentAvatar, resolveIdentityArtwork } from "../../scripts/identity-assets.js";
import { listServices } from "../../scripts/plugins/services.js";
export { agentPluginId, agentServiceName, normalizeAgentPermission } from "./factory.js";

export function agentDefinitions() {
  return listServices("agent:").map(entry => entry.value).filter(def => def?.key);
}
export function agentKeys() {
  return agentDefinitions().map(def => def.key);
}

function normRaw(raw) {
  return String(raw || "").trim().toLowerCase().replace(/^custom:/, "");
}

function exactMatchesDef(def, norm) {
  if (!norm) return false;
  if (def.key === norm || def.dispatchKey === norm || def.magpieId === norm) return true;
  if (normRaw(def.galaxiaAgentType) === norm) return true;
  if (def.name?.toLowerCase() === norm || def.shortName?.toLowerCase() === norm) return true;
  return Array.isArray(def.aliases) && def.aliases.some((a) => a.toLowerCase() === norm);
}

function fuzzyMatchesDef(def, norm) {
  if (!norm) return false;
  if (def.key.length > 2 && norm.includes(def.key)) return true;
  if (def.dispatchKey && def.dispatchKey.length > 2 && norm.includes(def.dispatchKey)) return true;
  if (Array.isArray(def.aliases) && def.aliases.some((a) => a.length > 2 && norm.includes(a.toLowerCase()))) return true;
  if (Array.isArray(def.fuzzyKeywords) && def.fuzzyKeywords.some((kw) => norm.includes(kw.toLowerCase()))) return true;
  return false;
}

/**
 * Resolve an active agent by key, alias, or (optionally) fuzzy substring.
 */
export function resolveAgentDef(raw, { fuzzy = false } = {}) {
  const norm = normRaw(raw);
  if (!norm) return null;
  const defs = agentDefinitions();
  return defs.find(def => exactMatchesDef(def, norm)) ||
    (fuzzy ? defs.find(def => fuzzyMatchesDef(def, norm)) : null) || null;
}

export function canonicalAgentKey(raw, opts) {
  const def = resolveAgentDef(raw, opts);
  return def ? def.key : normRaw(raw);
}

export function agentDispatchKey(raw, opts) {
  const def = resolveAgentDef(raw, opts);
  return def ? def.dispatchKey || def.key : normRaw(raw);
}

export function agentGalaxiaType(raw, fallback = "") {
  const trimmed = String(raw || "").trim();
  if (!trimmed) return fallback;
  const def = resolveAgentDef(trimmed, { fuzzy: true });
  return def ? def.galaxiaAgentType || def.key : trimmed.toLowerCase();
}

export function agentShortName(raw, catalog = []) {
  const def = resolveAgentDef(raw, { fuzzy: true });
  if (def) return def.shortName || def.name;
  const found = Array.isArray(catalog)
    ? catalog.find((a) => (a.agent_type || a.agentType) === raw)
    : null;
  const k = String(raw || "").toLowerCase();
  if (k.includes("opencode") || k.includes("open_code")) return "OpenCode";
  return found?.name || raw || "Agent";
}

export function agentAvatarUrl(raw) {
  const def = resolveAgentDef(raw, { fuzzy: true });
  return resolveIdentityArtwork(def?.avatar) || fallbackAgentAvatar(raw);
}

export function agentThemeFor(raw) {
  const def = resolveAgentDef(raw, { fuzzy: true });
  if (def?.theme) return def.theme;
  return { color: "#0ea5e9", badge: String(raw || "AG").slice(0, 3).toUpperCase() };
}

export function agentToneFor(raw) {
  const def = resolveAgentDef(raw, { fuzzy: true });
  if (def) return def.key;
  const k = normRaw(raw);
  let hash = 0;
  for (let i = 0; i < k.length; i++) hash = (hash * 31 + k.charCodeAt(i)) | 0;
  const keys = agentKeys();
  return keys[Math.abs(hash) % keys.length] || "agent";
}

export function agentSupportsSteer(raw, cap = null) {
  if (cap && typeof cap.supportsSteer === "boolean") return cap.supportsSteer;
  if (cap && typeof cap.supports_steer === "boolean") return cap.supports_steer;
  return Boolean(resolveAgentDef(raw)?.supportsSteer);
}

export function agentSupportsAttachments(raw, cap = null) {
  if (cap && typeof cap.supportsAttachments === "boolean") return cap.supportsAttachments;
  if (cap && typeof cap.supports_attachments === "boolean") return cap.supports_attachments;
  return Boolean(resolveAgentDef(raw)?.supportsAttachments);
}

export function agentMaxImageBytes(raw, cap = null) {
  if (cap && typeof cap.maxImageBytes === "number") return cap.maxImageBytes;
  if (cap && typeof cap.max_image_bytes === "number") return cap.max_image_bytes;
  return resolveAgentDef(raw)?.maxImageBytes ?? null;
}

export function agentCatalogPreloadKeys() {
  return agentDefinitions().filter(d => d?.supportsCatalog)
    .map(d => d.dispatchKey || d.key);
}

export function agentMatchesMagpieProvider(raw, items = []) {
  if (!Array.isArray(items) || !items.length) return false;
  const def = resolveAgentDef(raw);
  if (!def) return false;
  if (def.magpieMatchesAny) return items.length > 0;
  const keywords = def.magpieProviderKeywords || [];
  if (keywords.length) return items.some(it => {
    const value = (String(it.provider || "") + " " + String(it.display_name || "")).toLowerCase();
    return keywords.some(keyword => value.includes(String(keyword).toLowerCase()));
  });
  if (def.magpieProviderPattern) return items.some(it =>
    def.magpieProviderPattern.test(String(it.provider || "") + " " + String(it.display_name || "")));
  return false;
}
