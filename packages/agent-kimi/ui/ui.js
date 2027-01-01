import { mountKimiStaffEffort } from "./effort.js";

const MOON_RIM = '<circle cx="12" cy="12" r="7.5" fill="currentColor" opacity=".14"/><circle cx="12" cy="12" r="7.5" fill="none" stroke="currentColor" stroke-opacity=".36" stroke-width="1.1"/>';
const COVER_MOONS = {
  full: '<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><circle cx="12" cy="12" r="7.5"/><circle cx="9.5" cy="9.5" r="1.5" opacity=".16"/><circle cx="14.5" cy="14" r="2" opacity=".14"/></svg>',
  half: `<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">${MOON_RIM}<path d="M12 4.5A7.5 7.5 0 0 1 12 19.5Z"/></svg>`,
  gibbous: `<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">${MOON_RIM}<path d="M12 4.5A7.5 7.5 0 0 1 12 19.5A3.6 7.5 0 0 1 12 4.5Z"/></svg>`,
  crescent: `<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">${MOON_RIM}<path d="M12 4.5A7.5 7.5 0 0 1 12 19.5A1.8 7.5 0 0 0 12 4.5Z"/></svg>`,
};

function kimiCoverTheme(option, usedVariants) {
  const label = String(option.label || option.value || "");
  const key = String(option.value || label);
  let hash = 7;
  for (let i = 0; i < key.length; i++) hash = (Math.imul(hash, 31) + key.charCodeAt(i)) >>> 0;
  let variant = hash % 6;
  while (usedVariants.size < 6 && usedVariants.has(variant)) variant = (variant + 1) % 6;
  usedVariants.add(variant);
  const phases = ["full", "gibbous", "half", "crescent"];
  const phase = phases[(hash >>> 4) % 4];
  const km = label.match(/k\s*(\d+(?:\.\d+)?)/i);
  let code = km ? `K${km[1]}` : "";
  if (!code && /new/i.test(label)) code = "NEW";
  if (!code) {
    const token = label.split(/[-/\s]+/).find(t => /\d/.test(t)) || label.replace(/[^a-z0-9]/gi, "");
    code = token.replace(/[^a-z0-9.]/gi, "").slice(0, 4).toUpperCase() || "KIMI";
  }
  return { variant, moon: COVER_MOONS[phase], code: code.slice(0, 5) };
}
function kimiMoonPhase(thinking) {
  const t = String(thinking || "").trim().toLowerCase();
  if (t === "low" || t === "minimal") return "low";
  if (t === "max" || t === "xhigh" || t === "ultra" || t === "persistent") return "max";
  return "high";
}

let moonUid = 0;

function kimiMoonOrb(thinking, running = false) {
  const phase = kimiMoonPhase(thinking);
  const uid = ++moonUid;
  const label = phase === "low" ? "弦月 · Low" : phase === "max" ? "满月 · Max" : "半月 · High";
  // Sync animation phase to wall clock and use native SVG user-unit animateTransform
  // so 0 -> -40 matches translate(40 0) with exact 0px seam at any zoom/disc size.
  const periodMs = running ? 7000 : 16000;
  const durSec = (periodMs / 1000).toFixed(1);
  const delaySec = -((Date.now() % periodMs) / 1000);
  const reduced = typeof window !== "undefined" && window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
  const spinAnim = reduced
    ? ""
    : `<animateTransform attributeName="transform" type="translate" from="0 0" to="-40 0" dur="${durSec}s" begin="${delaySec.toFixed(3)}s" repeatCount="indefinite"/>`;
  // Harmonized with Galaxia's porcelain-glass blue & obsidian-sapphire palette.
  const shadow = phase === "low"
    ? `<path class="kimi-moon-shadow" filter="url(#km-soft-${uid})" d="M20 0A20 20 0 0 1 20 40A10 20 0 0 1 20 0Z"/>`
    : phase === "high"
      ? `<path class="kimi-moon-shadow" filter="url(#km-soft-${uid})" d="M20 0A20 20 0 0 1 20 40Z"/>`
      : "";
  const maria = `<circle cx="9" cy="12" r="4" opacity=".26"/><circle cx="24" cy="9" r="2.6" opacity=".22"/>
    <circle cx="15" cy="25" r="4.6" opacity=".24"/><circle cx="31" cy="21" r="3.4" opacity=".25"/>
    <circle cx="6" cy="28" r="2.4" opacity=".20"/><circle cx="35" cy="12" r="2.2" opacity=".18"/>
    <circle cx="22" cy="31" r="2.5" opacity=".18"/>`;
  return `<span class="kimi-moon-orb" data-moon-phase="${phase}" title="Kimi · ${label}" aria-label="Kimi ${label}">
    <svg class="kimi-moon-svg" viewBox="0 0 40 40" aria-hidden="true">
      <defs>
        <clipPath id="km-clip-${uid}"><circle cx="20" cy="20" r="18"/></clipPath>
        <filter id="km-soft-${uid}" x="-20%" y="-20%" width="140%" height="140%">
          <feGaussianBlur stdDeviation="1.1"/>
        </filter>
        <radialGradient id="km-lit-${uid}" cx="34%" cy="28%" r="76%">
          <stop offset="0%" stop-color="#ffffff"/>
          <stop offset="48%" stop-color="#e4eeff"/>
          <stop offset="84%" stop-color="#bfd4ff"/>
          <stop offset="100%" stop-color="#96b4f5"/>
        </radialGradient>
        <radialGradient id="km-shade-${uid}" cx="34%" cy="30%" r="76%">
          <stop offset="68%" stop-color="rgba(0,0,0,0)"/>
          <stop offset="100%" stop-color="rgba(26,44,104,0.20)"/>
        </radialGradient>
      </defs>
      <circle cx="20" cy="20" r="18" fill="url(#km-lit-${uid})"/>
      <g clip-path="url(#km-clip-${uid})">
        <g class="kimi-moon-craters">
          ${spinAnim}
          <g>${maria}</g>
          <g transform="translate(40 0)">${maria}</g>
        </g>
        ${shadow}
        <circle cx="20" cy="20" r="18" fill="url(#km-shade-${uid})"/>
      </g>
      <circle class="kimi-moon-rim" cx="20" cy="20" r="17.5" fill="none"/>
    </svg>
  </span>`;
}


export const kimiPicker = {
  paintModels({ list, options, matches, currentModel, configuredModel, message, countEl, query }) {
    const filtering = Array.isArray(query) ? query.length > 0 : typeof query === "string" && query.trim().length > 0;
    list.classList.add("kimi-record-list");
    countEl.classList.add("kimi-model-count");
    countEl.classList.toggle("is-filtering", filtering);
    countEl.textContent = String(matches.length);
    list.replaceChildren();
    if (!matches.length) {
      const empty = document.createElement("div");
      empty.className = "account-note kimi-empty-state";
      empty.textContent = message;
      list.append(empty);
      return true;
    }
    const usedVariants = new Set();
    const covers = new Map((options || matches).map(option => [option.value, kimiCoverTheme(option, usedVariants)]));
    for (const option of matches) {
      const active = option.value === currentModel;
      const button = document.createElement("button");
      button.type = "button";
      button.className = "model-option-btn kimi-record-card" + (active ? " is-active" : "");
      button.dataset.mtpModelVal = option.value;
      button.title = option.value;
      button.setAttribute("aria-pressed", String(active));

      const cover = covers.get(option.value);
      const sleeve = document.createElement("span");
      sleeve.className = "kimi-record-sleeve";
      sleeve.dataset.cover = String(cover.variant);
      sleeve.setAttribute("aria-hidden", "true");
      const disc = document.createElement("span");
      disc.className = "kimi-record-disc";
      const discLabel = document.createElement("span");
      discLabel.className = "kimi-record-label";
      disc.append(discLabel);
      const jacket = document.createElement("span");
      jacket.className = "kimi-record-jacket";
      jacket.innerHTML = cover.moon;
      const jacketCode = document.createElement("b");
      jacketCode.textContent = cover.code;
      jacket.append(jacketCode);
      sleeve.append(disc, jacket);
      const title = document.createElement("span");
      title.className = "mtp-name kimi-record-title";
      title.textContent = option.label || option.value;
      if (option.sub) {
        const subtitle = document.createElement("small");
        subtitle.textContent = option.sub;
        title.append(subtitle);
      }
      button.append(sleeve, title);
      if (option.value === configuredModel) {
        const badge = document.createElement("span");
        badge.className = "mtp-default";
        badge.textContent = "\u9ed8\u8ba4";
        button.append(badge);
      }
      const mark = document.createElement("span");
      mark.className = "kimi-record-mark";
      mark.setAttribute("aria-hidden", "true");
      mark.innerHTML = '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m4 8 2.5 2.5L12 5"/></svg>';
      button.append(mark);
      list.append(button);
    }
    return true;
  },
  mountEffort(host, options) {
    let slider, specialized;
    return {
      paint(next) {
        const useStaff = next.levels.length && next.levels.every(level => ["low","medium","high","max"].includes(level));
        if (!slider || specialized !== useStaff || !host.firstElementChild) {
          host._kimiStaffRO?.disconnect();
          host.classList.remove("is-kimi-staff", "is-max");
          specialized = useStaff;
          slider = useStaff ? mountKimiStaffEffort(host, options) : options.mountOrbit(host, options);
        }
        slider.paint(next);
      },
    };
  },
};
export const kimiUi = {
  picker: kimiPicker,
  orbitGlyph: kimiMoonOrb,
  orbitClass: "is-kimi-moon",
  newChatIdentity: ({name}) => `
            <strong>${name}</strong>
            <span class="kimi-stage-eq" aria-hidden="true"><i></i><i></i><i></i></span>`,
};
