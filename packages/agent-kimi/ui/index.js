import { kimiUi as ui } from "./ui.js";
export { discovery } from "./discovery.js";

const gijinka = {
    key: "kimi",
    code: "06",
    agentType: "kimi",
    house: "Moonshot Kimi",
    img: new URL("./assets/gijinka/kimi.webp", import.meta.url).href,
    title: "Kimi 娘",
    color: "#6572b8",
    glow: "rgba(101, 114, 184, 0.26)",
    soft: "rgba(101, 114, 184, 0.10)",
    test: (p) => /^(kimi|moonshot)$/i.test(String(p || "").trim()),
    frame: [0.50, -0.095, 0.86],
};

export const agentUI = {
  gijinka,
  ui, picker: ui.picker,
};
