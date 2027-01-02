const gijinka = {
  key: "deepseek",
  code: "05",
  agentType: "deepseek",
  house: "DeepSeek",
  img: new URL("./assets/gijinka/deepseek.webp", import.meta.url).href,
  title: "DeepSeek 娘",
  color: "#2388e8",
  glow: "rgba(35, 136, 232, 0.26)",
  soft: "rgba(35, 136, 232, 0.10)",
  test: (p) => /^(deepseek|deepseek-chat|deepseek-coder)$/i.test(String(p || "").trim()),
  frame: [0.50, -0.088, 0.86],
};

const MODE_STORAGE_KEY = "astrism:dsh-mode";
const DSH_MODES = [
  { value: "standard", label: "标准", sub: "完整编程代理（终端、文件、子代理与网页）" },
  { value: "chat", label: "聊天", sub: "纯对话模式（仅保留网页搜索与抓取）" },
  { value: "ptc", label: "PTC", sub: "代码编排工具调用模式" },
  { value: "minimal", label: "极简", sub: "轻量助手（仅持久终端与图片读取）" },
  { value: "cordis", label: "创造", sub: "定制与扩展 DeepSeek Harness 自身" },
];

let currentMode = (() => {
  try {
    const saved = localStorage.getItem(MODE_STORAGE_KEY) || "standard";
    return DSH_MODES.some((m) => m.value === saved) ? saved : "standard";
  } catch {
    return "standard";
  }
})();
let syncedFromBackend = false;
const listeners = new Set();

function broadcastMode(mode) {
  currentMode = mode;
  try { localStorage.setItem(MODE_STORAGE_KEY, mode); } catch {}
  for (const fn of listeners) {
    try { fn(mode); } catch {}
  }
}

function mountComposerControl(hostEl, { mountPopoverSelect, invokePlugin }) {
  if (!syncedFromBackend) {
    syncedFromBackend = true;
    invokePlugin("agent-dsh", "get_mode", {})
      .then((res) => {
        const mode = res?.mode;
        if (mode && DSH_MODES.some((m) => m.value === mode) && mode !== currentMode) {
          broadcastMode(mode);
        }
      })
      .catch(() => {});
  }

  const ctrl = mountPopoverSelect(hostEl, {
    options: DSH_MODES,
    value: currentMode,
    compact: true,
    onChange: async (mode) => {
      if (!DSH_MODES.some((m) => m.value === mode)) return;
      broadcastMode(mode);
      try {
        await invokePlugin("agent-dsh", "set_mode", { mode });
      } catch (err) {
        console.warn("Failed to set DSH mode", err);
      }
    },
  });

  const sync = (mode) => ctrl?.setValue?.(mode);
  listeners.add(sync);
  return () => {
    listeners.delete(sync);
    ctrl?.destroy?.();
  };
}

export { discovery } from "./discovery.js";

export const agentUI = {
  gijinka,
  ui: {
    newChatIdentity: () => "<strong>DeepSeek Harness</strong>",
    mountComposerControl,
  },
};
