import { codexPicker as picker } from "./picker.js";

const gijinka = {
    key: "codex",
    code: "01",
    agentType: "codex",
    house: "OpenAI Codex",
    img: new URL("./assets/gijinka/codex.webp", import.meta.url).href,
    title: "GPT 娘",
    color: "#8b7ad6",
    glow: "rgba(139, 122, 214, 0.28)",
    soft: "rgba(139, 122, 214, 0.12)",
    test: (p) => /^(codex|gpt|chatgpt|openai)$/i.test(String(p || "").trim()),
    frame: [0.50, -0.107, 0.94],
};

export const agentUI = {
  gijinka,
  picker, ui: { picker },
  settingSummary: settings => settings?.fast_mode ? "快速模式" : "",
};
