import { staticAgentPortraits, resolveIdentityArtwork } from "../identity-assets.js";
import { stellaBlinkFrame } from "./stella-avatar.js";
import { agentDefinitions } from "../../plugins/agents/shared.js";

export const gijinkaRoster = () => [
  ...staticAgentPortraits,
  ...agentDefinitions().map(def => def.gijinka).filter(p => p && !staticAgentPortraits.some(a=>a.key===p.key)),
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
].sort((a,b) => a.code.localeCompare(b.code));

export function matchAgentGijinka(agentOrProvider) {
  const norm = String(agentOrProvider || "").trim();
  if (!norm) return null;
  return gijinkaRoster().find((item) => item.test(norm)) || null;
}

// Square in source-width units, including transparent space above horns and ears.
// Only avatar slots use these frames. Cards and saved paths keep the full PNG.
const headFrames = () => new Map([
  ...gijinkaRoster().filter(p=>p.frame).map(p=>[p.key,p.frame]),
  ["stella",   [0.50,  0, 1]],
  ["qwen",     [0.50, -0.045, 0.82]],
  ["zcode",    [0.50, -0.072, 0.86]],
  ["minimax",  [0.50, -0.083, 0.84]],
]);

// WebView2 can alias a large object-view-box at small sizes. Render lossless
// display levels once per character and let the browser choose for the screen.
const portraits = new Set();
const imageUrl = canvas => new Promise(resolve => canvas.toBlob(blob => resolve(blob ? URL.createObjectURL(blob) : ""), "image/png"));
async function portraitLevels(img, key, frame) {
  if (key === "stella") {
    // Stella is already a square headshot. Keep the source resolution at large sizes.
    const url = frame === "open" ? "normal" : 'url("' + await imageUrl(img) + '")';
    return "--small-" + frame + ":" + url + ";--large-" + frame + ":var(--small-" + frame + ");";
  }
  const [cx, top, width] = headFrames().get(key);
  const levels = [];
  for (const size of [64, 144, 288, 432]) {
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = size;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.imageSmoothingQuality = "high";
    const w = size / width;
    ctx.drawImage(img, size / 2 - cx * w, -top * w, w, w * (img.displayHeight ?? img.naturalHeight) / (img.displayWidth ?? img.naturalWidth));
    const url = await imageUrl(canvas);
    if (!url) return;
    levels.push({size, url});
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
  const mime = /\.webp(?:$|[?#])/i.test(src) ? "image/webp" : "image/png";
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
      const closed = await portraitLevels(second, key, "closed");
      if (!closed) return;
      rule.style.cssText += closed;
      const blink = () => {
        if (!document.hidden && !matchMedia("(prefers-reduced-motion: reduce)").matches) showFrame(rule, "closed");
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
  // Static identity artwork is also used by model-provider cards and historical chats.
  for (const {style} of gijinkaRoster()) {
    if (!style) continue;
    const link = document.createElement("link");
    link.rel = "stylesheet";
    link.href = style;
    document.head.append(link);
  }
  async function preparePortrait(img) {
    if (!(img instanceof HTMLImageElement) || !img.complete || !img.naturalWidth) return;
    const src = img.getAttribute("src");
    const local = resolveIdentityArtwork(src);
    const key = /(?:^|\/)assets\/gijinka\/([a-z]+)\.(?:png|jpg|webp)$/.exec(local)?.[1];
    if (!key || !headFrames().has(key) || portraits.has(src)) return;
    portraits.add(src);
    try {
      // Use the local copy for known artwork, even when a previous plugin
      // generation URL was saved. This keeps the canvas same-origin.
      let source = img;
      if (local !== src) { source = new Image(); source.src = local; await source.decode(); }
      const open = await portraitLevels(source, key, "open");
      if (!open) { portraits.delete(src); return; }
      const style = document.createElement("style");
      style.textContent = 'img[src="' + CSS.escape(src) + '"]{' + open + '}';
      document.head.append(style);
      const rule = style.sheet.cssRules[0];
      showFrame(rule, "open");
      rule.style.setProperty("--portrait-ready", "visible");
      if (key === "stella") {
        const closed = stellaBlinkFrame(source);
        if (!closed) return;
        rule.style.cssText += await portraitLevels(closed, key, "closed");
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
      if (/\.(png|webp)$/i.test(local)) await installBlink(source.src, key, rule);
    } catch (err) {
      portraits.delete(src);
      console.warn("Avatar animation unavailable", key, err);
    }
  }
  const enqueue = img => {
    if (typeof requestIdleCallback === "function") requestIdleCallback(() => void preparePortrait(img));
    else void preparePortrait(img);
  };
  document.addEventListener("load", e => {
    if (e.target instanceof HTMLImageElement && e.target.src.includes("/assets/gijinka/")) enqueue(e.target);
  }, true);
  for (const img of document.images) if (img.complete && img.src.includes("/assets/gijinka/")) enqueue(img);
}
