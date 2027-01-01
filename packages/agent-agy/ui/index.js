import { agyPicker as picker } from "./picker.js";
export { discovery } from "./discovery.js";

const gijinka = {
    key: "agy",
    code: "02",
    agentType: "antigravity",
    house: "Google Antigravity",
    img: new URL("./assets/gijinka/agy.webp", import.meta.url).href,
    title: "Gemini 娘",
    color: "#256ce0",
    glow: "rgba(37, 108, 224, 0.26)",
    soft: "rgba(37, 108, 224, 0.10)",
    test: (p) => /^(agy-cli|agy|antigravity)$/i.test(String(p || "").trim()),
    frame: [0.50,  0.012, 0.74],
};

export const agentUI = {
  gijinka,
  picker, ui: { picker },
};
