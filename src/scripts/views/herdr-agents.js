import { agentAvatarUrl, agentShortName } from "../../plugins/agents/shared.js";
import { adapterLogo } from "../../plugins/agent-adapter/manifest.js";
import { escapeHtml, store } from "../store.js";

export function agentDisplayName(agentType, catalog = []) {
  return agentShortName(agentType, catalog);
}

export function agentSvg(agentType, customIconMap = null) {
  const customUrl = customIconMap?.get(agentType);
  const avatar = agentAvatarUrl(agentType);
  if (avatar) {
    const label = agentShortName(agentType);
    return `<img class="agent-avatar-img" src="${avatar}" alt="${escapeHtml(label)}" />`;
  }
  if (customUrl) {
    return `<img class="agent-custom-icon" src="${escapeHtml(customUrl)}" alt="" />`;
  }
  const custom = (store.config?.custom_agents || []).find((a) => a.id === agentType);
  const adapterUrl = custom ? adapterLogo(custom) : adapterLogo({ name: agentType });
  if (adapterUrl) {
    return `<img class="agent-custom-icon" src="${escapeHtml(adapterUrl)}" alt="${escapeHtml(custom?.name || agentType || "")}" />`;
  }
  const key = String(agentType || "").toLowerCase();
  return `<svg width="16" height="16" viewBox="0 0 24 24"><rect x="2" y="2" width="20" height="20" rx="5" fill="#475569"/><text x="12" y="16" text-anchor="middle" fill="#fff" font-size="10" font-family="monospace">${escapeHtml((key[0] || "A").toUpperCase())}</text></svg>`;
}

const SHELL_AGENT_KEYS = new Set([
  "pwsh",
  "powershell",
  "cmd",
  "cmd.exe",
  "bash",
  "bash.exe",
  "zsh",
  "sh",
  "fish",
  "nu",
  "nushell",
  "shell",
]);

/// True for plain shell panes (no agent); the sidebar hides them.
export function isShellSession(session) {
  return SHELL_AGENT_KEYS.has(String(session?.agent || "").trim().toLowerCase());
}
