import { stellaBlinkFrame } from "./stella-avatar.js";
export const GIJINKA_ROSTER = [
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
  },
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
  },
  {
    key: "zcode",
    code: "03",
    agentType: "glm",
    house: "Zhipu GLM",
    img: "assets/gijinka/zcode.webp",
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
    img: "assets/gijinka/qwen.webp",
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
    img: "assets/gijinka/deepseek.webp",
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
    img: "assets/gijinka/kimi.webp",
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
    img: "assets/gijinka/minimax.webp",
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
  ["stella",   [0.50,  0, 1]],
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
function portraitLevels(img, key, frame) {
  if (key === "stella") {
    // Stella is already a square headshot. Keep the source resolution at large sizes.
    const url = frame === "open" ? "normal" : 'url("' + img.toDataURL("image/png") + '")';
    return "--small-" + frame + ":" + url + ";--large-" + frame + ":var(--small-" + frame + ");";
  }
  const [cx, top, width] = headFrames.get(key);
  const levels = [];
  for (const size of [64, 144, 288, 432]) {
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = size;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.imageSmoothingQuality = "high";
    const w = size / width;
    ctx.drawImage(img, size / 2 - cx * w, -top * w, w, w * (img.displayHeight ?? img.naturalHeight) / (img.displayWidth ?? img.naturalWidth));
    levels.push({size, url: canvas.toDataURL("image/png")});
  }
  const set = base => "image-set(" + levels.filter(l => l.size >= base)
    .map(l => 'url("' + l.url + '") ' + (l.size / base) + "x").join(",") + ")";
  return "--small-" + frame + ":" + set(64) + ";--large-" + frame + ":" + set(144) + ";";
}

function showFrame(rule, frame) {
  rule.style.setProperty("--portrait", "var(--small-" + frame + ")");
  rule.style.setProperty("--large-portrait", "var(--large-" + frame + ")");
}

// drawImage on an animated <img> always uses the first frame. Decode the
// blink separately, then share the two cached sets across all avatar slots.
async function installBlink(src, key, rule) {
  if (!window.ImageDecoder) return;
  const response = await fetch(src);
  if (!response.ok) return;
  const mime = src.endsWith(".webp") ? "image/webp" : "image/png";
  const decoder = new ImageDecoder({type: mime, data: await response.arrayBuffer()});
  try {
    await decoder.tracks.ready;
    if (decoder.tracks.selectedTrack?.frameCount !== 2) return;
    const {image: first} = await decoder.decode({frameIndex: 0});
    const delay = first.duration / 1000;
    first.close();
    const {image: second} = await decoder.decode({frameIndex: 1});
    try {
      const duration = second.duration / 1000;
      if (!(delay > 0 && duration > 0)) return;
      const closed = portraitLevels(second, key, "closed");
      if (!closed) return;
      rule.style.cssText += closed;
      const blink = () => {
        showFrame(rule, "closed");
        setTimeout(() => {
          showFrame(rule, "open");
          setTimeout(blink, delay);
        }, duration);
      };
      setTimeout(blink, delay);
    } finally {
      second.close();
    }
  } finally {
    decoder.close();
  }
}

export function installHeadPortraits() {
  document.addEventListener("load", e => {
    const img = e.target;
    if (!(img instanceof HTMLImageElement)) return;
    const src = img.getAttribute("src");
    const key = /^assets\/gijinka\/([a-z]+)\.(?:png|jpg|webp)$/.exec(src)?.[1];
    if (!headFrames.has(key) || portraits.has(key)) return;
    const open = portraitLevels(img, key, "open");
    if (!open) return;
    const style = document.createElement("style");
    style.textContent = 'img[src="' + src + '"]{' + open + '}';
    document.head.append(style);
    portraits.add(key);
    const rule = style.sheet.cssRules[0];
    showFrame(rule, "open");
    rule.style.setProperty("--portrait-ready", "visible");
    if (key === "stella") {
      const closed = stellaBlinkFrame(img);
      if (!closed) return;
      rule.style.cssText += portraitLevels(closed, key, "closed");
      const reduced = matchMedia("(prefers-reduced-motion: reduce)");
      const blink = () => {
        if (!document.hidden && !reduced.matches) {
          showFrame(rule, "closed");
          setTimeout(() => showFrame(rule, "open"), 145);
        }
        setTimeout(blink, 2800 + Math.random() * 2400);
      };
      setTimeout(blink, 1800);
      return;
    }
    if (!src.endsWith(".png")) return;
    installBlink(img.src, key, rule)
      .catch(err => console.warn("Avatar animation unavailable", key, err));
  }, true);
}
