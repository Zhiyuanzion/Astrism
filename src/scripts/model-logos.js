// Model brand logo matcher for generic model picker lists.

const MODEL_LOGO_RULES = [
  // Put more specific compound families before generic ones (e.g. nvidia/nemotron before meta/llama).
  { file: "nvidia-color.webp", re: /nvidia|nemotron/i },
  { file: "doubao-color.webp", re: /豆包|doubao|seed/i },
  { file: "moonshot.webp", mono: true, re: /moonshot|kimi/i },
  { file: "meta-color.webp", re: /\b(meta|llama|muse)\b|meta[-_/]|llama[-_.\d]|muse[-_.\d]/i },
  { file: "claude-color.webp", re: /claude|anthropic/i },
  { file: "deepseek-color.webp", re: /deepseek/i },
  { file: "gemini-color.webp", re: /gemini/i },
  { file: "gemma-color.webp", re: /gemma/i },
  { file: "grok.webp", mono: true, re: /grok|xai/i },
  { file: "hunyuan-color.webp", re: /hunyuan|混元|\bhy\b|hy[-_.\d]/i },
  { file: "ling-color.webp", re: /\b(ling|bailing|ring)\b|ling[-_.\d]|百灵/i },
  { file: "longcat-color.webp", re: /longcat/i },
  { file: "minimax-color.webp", re: /minimax|abab/i },
  { file: "mistral-color.webp", re: /mistral|mixtral|codestral|devstral|pixtral|ministral/i },
  { file: "openai.webp", mono: true, re: /openai|chatgpt|\bgpt\b|gpt[-_.\d]|codex|\bo[134](?:[-_.\s]|$)/i },
  { file: "qwen-color.webp", re: /qwen|qwq|qvq|通义/i },
  { file: "step.webp", mono: true, re: /\bstep\b|step[-_.\d]|stepfun|阶跃/i },
  { file: "xiaomimimo.webp", mono: true, re: /mimo|xiaomi|小米/i },
  { file: "zai.webp", mono: true, re: /\bglm\b|glm[-_.\d]|chatglm|zhipu|智谱|z\.ai|\bzai\b/i },
];

function matchText(text) {
  const s = String(text || "").trim();
  if (!s) return null;
  for (const rule of MODEL_LOGO_RULES) {
    if (rule.re.test(s)) {
      return {
        src: `assets/models/${rule.file}`,
        mono: Boolean(rule.mono),
      };
    }
  }
  return null;
}

/**
 * Match a model's brand logo. Checks the display label first so proxy prefixes
 * like `magpie/doubao-glm-5` resolve to the actual model family (`glm`).
 */
export function matchModelLogo(label, value = "") {
  return matchText(label) || matchText(value);
}

export function modelLogoHtml(label, value = "", fallbackSrc = "") {
  const hit = matchModelLogo(label, value);
  const src = hit ? hit.src : String(fallbackSrc || "").trim();
  if (!src) return "";
  const cls = hit?.mono ? "mtp-model-logo is-mono-dark" : "mtp-model-logo";
  return `<img class="${cls}" src="${src}" alt="" loading="lazy" decoding="async">`;
}
