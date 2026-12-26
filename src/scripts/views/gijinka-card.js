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
    test: (p) => /^(codex|gpt|chatgpt|openai)$/i.test(String(p || "").trim()),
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
  {
    key: "deepseek",
    code: "05",
    agentType: "deepseek",
    house: "DeepSeek",
    img: "assets/gijinka/deepseek.png",
    title: "DeepSeek 娘",
    color: "#2388e8",
    glow: "rgba(35, 136, 232, 0.26)",
    soft: "rgba(35, 136, 232, 0.10)",
    test: (p) => /^(deepseek|deepseek-chat|deepseek-coder)$/i.test(String(p || "").trim()),
  },
  {
    key: "kimi",
    code: "06",
    agentType: "kimi",
    house: "Moonshot Kimi",
    img: "assets/gijinka/kimi.png",
    title: "Kimi 娘",
    color: "#6572b8",
    glow: "rgba(101, 114, 184, 0.26)",
    soft: "rgba(101, 114, 184, 0.10)",
    test: (p) => /^(kimi|moonshot)$/i.test(String(p || "").trim()),
  },
  {
    key: "minimax",
    code: "07",
    agentType: "minimax",
    house: "MiniMax",
    img: "assets/gijinka/minimax.png",
    title: "MiniMax 娘",
    color: "#dc7184",
    glow: "rgba(220, 113, 132, 0.25)",
    soft: "rgba(220, 113, 132, 0.10)",
    test: (p) => /^(minimax|abab)$/i.test(String(p || "").trim()),
  },
];

export function matchAgentGijinka(agentOrProvider) {
  const norm = String(agentOrProvider || "").trim();
  if (!norm) return null;
  return GIJINKA_ROSTER.find((item) => item.test(norm)) || null;
}

// Square in source-width units, including transparent space above horns and ears.
// Only avatar slots use these frames. Cards and saved paths keep the full PNG.
const headFrames = new Map([
  ["agy",      [0.50,  0.012, 0.74]],
  ["codex",    [0.50, -0.107, 0.94]],
  ["qwen",     [0.50, -0.045, 0.82]],
  ["zcode",    [0.50, -0.072, 0.86]],
  ["deepseek", [0.50, -0.088, 0.86]],
  ["kimi",     [0.50, -0.095, 0.86]],
  ["minimax",  [0.50, -0.083, 0.84]],
]);

// WebView2 can alias a large object-view-box at small sizes. Render lossless
// display levels once per character and let the browser choose for the screen.
const portraits = new Set();
export function installHeadPortraits() {
  document.addEventListener("load", e => {
    const img = e.target;
    if (!(img instanceof HTMLImageElement)) return;
    const key = /^assets\/gijinka\/([a-z]+)\.png$/.exec(img.getAttribute("src"))?.[1];
    if (!headFrames.has(key) || portraits.has(key)) return;
    const [cx, top, width] = headFrames.get(key);
    const levels = [];
    for (const size of [64, 144, 288, 432]) {
      const canvas = document.createElement("canvas");
      canvas.width = canvas.height = size;
      const ctx = canvas.getContext("2d");
      if (!ctx) return;
      ctx.imageSmoothingQuality = "high";
      const w = size / width;
      ctx.drawImage(img, size / 2 - cx * w, -top * w, w, w * img.naturalHeight / img.naturalWidth);
      levels.push({size, url: canvas.toDataURL("image/png")});
    }
    const set = base => "image-set(" + levels.filter(l => l.size >= base)
      .map(l => 'url("' + l.url + '") ' + (l.size / base) + "x").join(",") + ")";
    const style = document.createElement("style");
    const selector = 'img[src="assets/gijinka/' + key + '.png"]';
    style.textContent = selector + "{--portrait:" + set(64) + ";--large-portrait:" + set(144) + "}";
    document.head.append(style);
    portraits.add(key);
  }, true);
}
