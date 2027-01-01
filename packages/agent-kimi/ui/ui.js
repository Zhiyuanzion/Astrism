import { mountKimiStaffEffort } from "./effort.js";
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
  paintModels({ list, matches, currentModel, configuredModel, message, countEl }) {
    list.classList.add("kimi-record-list");
    countEl.textContent = String(matches.length);
    list.replaceChildren();
    if (!matches.length) {
      const empty = document.createElement("div");
      empty.className = "account-note";
      empty.textContent = message;
      list.append(empty);
      return true;
    }
    for (const option of matches) {
      const active = option.value === currentModel;
      const button = document.createElement("button");
      button.type = "button";
      button.className = "model-option-btn kimi-record-card" + (active ? " is-active" : "");
      button.dataset.mtpModelVal = option.value;
      button.title = option.value;
      button.setAttribute("aria-pressed", String(active));

      const sleeve = document.createElement("span");
      sleeve.className = "kimi-record-sleeve";
      sleeve.setAttribute("aria-hidden", "true");
      sleeve.innerHTML = '<span class="kimi-record-disc"><span class="kimi-record-label"></span></span>';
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
          host.classList.remove("is-kimi-staff");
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
