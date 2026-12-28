export const DEFAULT_CHIEF_AVATAR = "assets/gijinka/stella.png";
const LS_CONFIG_KEY = "astrism_config_v1";

export const DEFAULT_CONFIG = {
  herdr_hc_path: "",
  agent_disabled: [],
  custom_agents: [],
  agent_connections: {},
  agent_registry_ids: {},
  theme: "auto",
};

const listeners = new Set();

export const store = {
  config: { ...DEFAULT_CONFIG },
  activeView: "herdr",
  windowVisible: true,
  ui: {
    maximized: false,
    focused: true,
  },
  herdr: {
    online: false,
    error: "",
    failedChecks: 0,
    terminalError: "",
    heartbeatError: "",
    eventsError: "",
    sessions: [],
    agents: [],
    agentSessions: [],
    historySessions: [],
    selectedSessionId: null,
    logsBySession: new Map(),
    wsStatus: "idle",
  },
  stella: {
    chief_name: "Stella",
    chief_avatar: DEFAULT_CHIEF_AVATAR,
    brain_model: "",
    brain_reasoning_effort: null,
    brain_agent: "antigravity",
    brain_terminal_id: null,
    messages: [],
    missions: [],
    memories: [],
    schedules: [],
    swarm_rooms: [],
    docs: {
      soul_md: "",
      agents_md: "",
      user_md: "",
      memory_md: "",
      docs_dir: "",
    },
    streamingText: "",
    streamingTools: [],
    thinking: false,
    galaxiaStreaming: {},
    delegateFeed: [],
  },
};

export function subscribeStore(fn) {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

export function notifyStore(topic = "all") {
  for (const fn of listeners) {
    try {
      fn(topic, store);
    } catch (err) {
      console.error("store listener error", err);
    }
  }
}

// Old builds also cached connection secrets. Retain only shell settings.
function shellConfig(cfg) {
  return Object.fromEntries(Object.keys(DEFAULT_CONFIG).map(key=>[key,cfg?.[key] ?? DEFAULT_CONFIG[key]]));
}

export function readLocalConfig() {
  try {
    const raw = localStorage.getItem(LS_CONFIG_KEY);
    if (!raw) return { ...DEFAULT_CONFIG };
    return shellConfig(JSON.parse(raw));
  } catch {
    return { ...DEFAULT_CONFIG };
  }
}

export function writeLocalConfig(cfg) {
  try {
    localStorage.setItem(LS_CONFIG_KEY, JSON.stringify(shellConfig(cfg)));
  } catch {
    // Ignore storage quota errors in restricted WebView contexts
  }
}

export async function savePartialConfig(api, patch) {
  const saved = await api.saveConfig(patch);
  store.config = saved;
  writeLocalConfig(saved);
  notifyStore("config");
  return saved;
}

export function formatBytes(bytes) {
  const n = Number(bytes) || 0;
  if (n >= 1024 ** 3) return `${(n / 1024 ** 3).toFixed(2)} GB`;
  if (n >= 1024 ** 2) return `${(n / 1024 ** 2).toFixed(1)} MB`;
  if (n >= 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${n} B`;
}

export function formatSpeed(bytesPerSec) {
  return `${formatBytes(bytesPerSec)}/s`;
}

export function formatTime(ms) {
  const d = new Date(ms || Date.now());
  return d.toTimeString().slice(0, 8);
}

export function formatCompactNumber(num) {
  const n = Number(num) || 0;
  if (n >= 1e9) return `${(n / 1e9).toFixed(2)}B`;
  if (n >= 1e6) return `${(n / 1e6).toFixed(1)}M`;
  if (n >= 1e3) return `${(n / 1e3).toFixed(1)}K`;
  return String(Math.round(n));
}

export function escapeHtml(value) {
  return String(value ?? "")
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;");
}
