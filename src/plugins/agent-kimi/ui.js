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
  newChatIdentity: ({name, subtitle, live}) => `
            <span class="kimi-stage-moon" aria-hidden="true"><svg viewBox="0 0 24 24" fill="none"><path fill="currentColor" d="M15.8 3.2a8.8 8.8 0 1 0 5.1 14.7 7.2 7.2 0 0 1-8-11.4c.8-1.2 1.8-2.3 2.9-3.3Z"/></svg></span>
            <strong>${name}</strong>
            <span class="kimi-stage-eq" aria-hidden="true"><i></i><i></i><i></i></span>
            <span class="${live ? "is-live" : ""}">${subtitle}</span>`,
};
