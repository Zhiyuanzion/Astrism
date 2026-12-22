export const GIJINKA_ROSTER = [
  {
    key: "codex",
    code: "01",
    agentType: "codex",
    house: "OpenAI Codex",
    img: "assets/gijinka/codex.png",
    title: "GPT 娘",
    color: "#8b7ad6",
    glow: "rgba(139, 122, 214, 0.28)",
    soft: "rgba(139, 122, 214, 0.12)",
    test: (p) => /^(codex|chatgpt|openai)$/i.test(String(p || "").trim()),
  },
  {
    key: "agy",
    code: "02",
    agentType: "antigravity",
    house: "Google Antigravity",
    img: "assets/gijinka/agy.png",
    title: "Gemini 娘",
    color: "#256ce0",
    glow: "rgba(37, 108, 224, 0.26)",
    soft: "rgba(37, 108, 224, 0.10)",
    test: (p) => /^(agy-cli|agy|antigravity)$/i.test(String(p || "").trim()),
  },
  {
    key: "zcode",
    code: "03",
    agentType: "glm",
    house: "Zhipu GLM",
    img: "assets/gijinka/zcode.png",
    title: "GLM 娘",
    color: "#3b4cca",
    glow: "rgba(59, 76, 202, 0.25)",
    soft: "rgba(59, 76, 202, 0.10)",
    test: (p) => /^(zcode|glm|zhipu)$/i.test(String(p || "").trim()),
  },
  {
    key: "qwen",
    code: "04",
    agentType: "qwen",
    house: "Qwen Code",
    img: "assets/gijinka/qwen.png",
    title: "Qwen 娘",
    color: "#7c3aed",
    glow: "rgba(124, 58, 237, 0.25)",
    soft: "rgba(124, 58, 237, 0.10)",
    test: (p) => /^(qwen-cn|qwen|opencode|open_code)$/i.test(String(p || "").trim()),
  },
];

export function matchAgentGijinka(agentOrProvider) {
  const norm = String(agentOrProvider || "").trim();
  if (!norm) return null;
  return GIJINKA_ROSTER.find((item) => item.test(norm)) || null;
}
