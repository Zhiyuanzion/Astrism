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

export { discovery } from "./discovery.js";

export const agentUI = {
  gijinka,
  ui: {
    newChatIdentity: () => "<strong>DeepSeek Harness</strong>",
  },
};
