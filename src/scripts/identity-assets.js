// Local display artwork only. Installing or enabling an agent is independent.
export const staticAgentPortraits = [
{
    key: "agy",
    code: "02",
    agentType: "antigravity",
    house: "Google Antigravity",
    img: "assets/gijinka/agy.webp",
    title: "Gemini 娘",
    color: "#256ce0",
    glow: "rgba(37, 108, 224, 0.26)",
    soft: "rgba(37, 108, 224, 0.10)",
    test: (p) => /^(agy-cli|agy|antigravity)$/i.test(String(p || "").trim()),
    frame: [0.50,  0.012, 0.74],
},
{
    key: "codex",
    code: "01",
    agentType: "codex",
    house: "OpenAI Codex",
    img: "assets/gijinka/codex.webp",
    title: "GPT 娘",
    color: "#8b7ad6",
    glow: "rgba(139, 122, 214, 0.28)",
    soft: "rgba(139, 122, 214, 0.12)",
    test: (p) => /^(codex|gpt|chatgpt|openai)$/i.test(String(p || "").trim()),
    frame: [0.50, -0.107, 0.94],
},
{
    key: "deepseek",
    code: "05",
    agentType: "deepseek",
    house: "DeepSeek",
    img: "assets/gijinka/deepseek.webp",
    title: "DeepSeek 娘",
    color: "#2388e8",
    glow: "rgba(35, 136, 232, 0.26)",
    soft: "rgba(35, 136, 232, 0.10)",
    test: (p) => /^(deepseek|deepseek-chat|deepseek-coder)$/i.test(String(p || "").trim()),
    frame: [0.50, -0.088, 0.86],
},
{
    key: "kimi",
    code: "06",
    agentType: "kimi",
    house: "Moonshot Kimi",
    img: "assets/gijinka/kimi.webp",
    title: "Kimi 娘",
    color: "#6572b8",
    glow: "rgba(101, 114, 184, 0.26)",
    soft: "rgba(101, 114, 184, 0.10)",
    test: (p) => /^(kimi|moonshot)$/i.test(String(p || "").trim()),
    frame: [0.50, -0.095, 0.86],
}
];
const badgeRows = [
  ["antigravity", ["agy", "agy-cli", "gemini"], "Antigravity", "antigravity.webp"],
  ["codex", ["gpt", "chatgpt", "openai"], "Codex", "codex.png"],
  ["claude", ["claude-code"], "Claude", "claude.webp"],
  ["deepseek", ["dsh", "deepseek-cli"], "DeepSeek", "deepseek.webp"],
  ["kimi", ["kimi-code", "moonshot"], "Kimi", "kimi.webp"],
  ["native", ["aureole", "aster"], "Aureole", "aster.svg"],
  ["omp", [], "OMP", "omp.png"],
  ["pi", [], "Pi", "pi.webp"],
  ["qoder", ["qodercn", "qoder-cn", "qoderclicn"], "Qoder CN", "qoder.svg"],
];
export const staticAgentBadges = badgeRows.map(([key, aliases, label, file]) => ({key, aliases, label, id: "assets/agents/" + file}));
export function fallbackAgentAvatar(raw) {
  const key = String(raw || "").toLowerCase().trim().replace(/^custom:/, "");
  return staticAgentBadges.find(row => row.key === key || row.aliases.includes(key))?.id || "";
}
const staticPaths = new Set([
  "assets/gijinka/stella.webp", "assets/gijinka/zcode.webp", "assets/gijinka/qwen.webp", "assets/gijinka/minimax.webp",
  ...staticAgentPortraits.map(p => p.img), ...staticAgentBadges.map(p => p.id),
]);
// Earlier versions stored an installed generation URL when picking a built-in
// picture. Resolve those specific old URLs back to the same local artwork.
export function resolveIdentityArtwork(value) {
  if (typeof value !== "string") return value;
  if (staticPaths.has(value)) return value;
  if (/^(?:astrism-plugin:\/\/localhost|https?:\/\/astrism-plugin\.localhost)\//.test(value)) {
    const match = /(?:^|\/)(assets\/(?:gijinka|agents)\/[^/?#]+)$/.exec(value)?.[1];
    if (staticPaths.has(match)) return match;
    if (/\/agent-kimi\/[^/]+\/[^/]+\/kimi\.webp$/.test(value)) return "assets/agents/kimi.webp";
  }
  if (value === "plugins/agent-kimi/kimi.webp") return "assets/agents/kimi.webp";
  return value;
}
