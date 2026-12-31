import { agentAvatarUrl, resolveAgentDef } from "../../plugins/agents/shared.js";
import { glyph } from "../plugins/packages.js";
import { escapeHtml as esc } from "../store.js";

export function traceAgentName(trace) {
  const def = resolveAgentDef(trace.agent) || resolveAgentDef(trace.canonical_agent);
  return def?.shortName || def?.name || (trace.agent === "stella" ? "Stella" : trace.agent || "Agent");
}

// Stages belong to the whole call, including when it spans several model requests.
function postage(trace) {
  const agent = trace.canonical_agent || trace.agent;
  const avatar = agentAvatarUrl(agent) || agentAvatarUrl(trace.agent)
    || (/qoder/i.test(agent) ? "assets/agents/qoder.svg" : "");
  const stamps = [{
    name: traceAgentName(trace), color: "#2066c6",
    logo: avatar ? `<image href="${esc(avatar)}" width="32" height="32"/>` : glyph(trace.caller === "stella" ? "stella" : "note", 32),
  }];
  const colors = { mirage: "#7951cc", iris: "#ba4e98", lumen: "#008792", stella: "#c57b16" };
  const groups = new Map();
  for (const stage of trace.stages || []) {
    if (stage.status !== "injected" || !(stage.chars > 0)) continue;
    const component = stage.component || "上下文";
    // Aureole's own system message is represented by its avatar.
    if (component === "Aureole" && avatar?.endsWith("/aster.svg")) continue;
    const name = component.split(" · ")[0];
    const key = name.split(" ")[0].toLowerCase();
    if (!groups.has(name)) groups.set(name, {
      name, color: colors[key] || "#4862ae", logo: glyph(key, 32), details: [],
    });
    groups.get(name).details.push(component);
  }
  return stamps.concat([...groups.values()]);
}

function stamp(item) {
  return `<g color="${item.color}">
    <rect x="-22" y="-25" width="44" height="50" rx="2" fill="#fcfdff" stroke="#fcfdff" stroke-width="5" stroke-dasharray="3 3"/>
    <rect x="-20" y="-23" width="40" height="46" fill="currentColor" fill-opacity=".09" stroke="currentColor" stroke-opacity=".35"/>
    <g transform="translate(-16 -19)">${item.logo}</g>
    <path d="M-13 17h26" stroke="currentColor" stroke-width="2.5" stroke-dasharray="1 2"/>
  </g>`;
}

const series = (n, draw) => Array.from({ length: n }, (_, i) => draw(i)).join("");
const star = "M0 -10 Q1 -1 9 0 Q1 1 0 10 Q-1 1 -9 0 Q-1 -1 0 -10";

// Decorative strokes only. Neither the paper nor the scan uses request text.
const marks = "M400 -23h35m9 0h9M366 -2h22m10 0h13m59 0h27M421 19h18m10 0h37";
const sheet = `<g>
  <path d="M348-46H508L531-23V75H341V-39Q341-46 348-46Z" fill="#fbfdff" stroke="#cde3ff" stroke-width="2"/>
  <path d="M508-46V-29Q508-23 514-23H531Z" fill="#b8d6fa"/>
  <g fill="none" stroke-linecap="round">
    <path stroke="#172135" stroke-width="5" d="M359-23h28m79 0h27M424-2h33m52 0h4M359 19h28m9 0h12m91 0h12M359 40h63m12 0h28m12 0h38M359 58h23m10 0h21"/>
    <path stroke="#e22b4d" stroke-width="8" d="${marks}"/>
  </g>
</g>`;

let mailSeq = 0;

function polarizerSvg(uid) {
  return `<g class="tr-polarizer" opacity="0">
  <rect x="-31" y="-59" width="62" height="148" rx="7" fill="url(#${uid}-glass)" stroke="#d7fdff" stroke-width="1.8"/>
  <rect x="-29" y="-57" width="58" height="144" rx="6" fill="url(#${uid}-grating)" stroke="#3869a4" stroke-width=".8"/>
  <path d="M0-58V88" stroke="#00ebff" stroke-width="4" opacity=".5"/>
  <path d="M0-58V88" stroke="white" stroke-width="1.4"/>
  <path d="M-7-58H7L0-50ZM-7 88H7L0 80Z" fill="#f2ffff"/>
  <path transform="translate(0 -58) scale(.7)" fill="white" d="${star}"/>
</g>`;
}

function envelope(uid, sealed = false) {
  return `<g class="tr-paper">
    <rect class="tr-back" x="320" y="33" width="232" height="146" rx="13" fill="url(#${uid}-fold)" stroke="var(--mail-edge)" stroke-width="2"/>
    ${sealed ? "" : `<g class="tr-sheet" transform="translate(0 92)">
      ${sheet}
      <path clip-path="url(#${uid}-reveal)" d="${marks}" stroke="#00b8c8" stroke-width="8.4" stroke-linecap="round"/>
    </g>`}
    <g class="tr-pocket">
    <path d="M321 45L436 125L551 45V166Q551 178 539 178H333Q321 178 321 166Z" fill="url(#${uid}-fold)" stroke="var(--mail-edge)"/>
    <path d="M321 167L419 87Q436 75 453 87L551 167Q551 178 539 178H333Q321 178 321 167" fill="url(#${uid}-paper)" stroke="var(--mail-edge-soft)"/>
    <g class="tr-flap">
    <path d="M321 47L422 126Q436 136 450 126L551 47Q551 34 538 34H334Q321 34 321 47" fill="var(--mail-fold-shadow)" opacity=".36"/>
    <path d="M321 45L422 120Q436 130 450 120L551 45Q551 34 538 34H334Q321 34 321 45" fill="url(#${uid}-paper)" stroke="white" stroke-width="2"/>
    </g>
    <path d="M335 168H537" stroke="var(--mail-postmark)" stroke-width="5" stroke-dasharray="10 11" opacity=".5"/>
    <path d="M345 143h35m-35 7h22" stroke="var(--mail-postmark)" stroke-width="2" opacity=".55"/>
    </g>
  </g>`;
}

export function renderMail(trace, external, request) {
  const uid = "trm-" + String(trace.id || ++mailSeq).replace(/[^a-zA-Z0-9_-]/g, "");
  const scanned = Number(request?.masked_values) > 0;
  const items = postage(trace);
  const names = items.map(item => item.name).join(" + ");
  const scale = Math.min(1, 220 / (items.length * 55));
  const row = items.map((item, i) => `<g transform="translate(${(i - (items.length - 1) / 2) * 55} 0)"><g class="tr-stamp-drop">${stamp(item)}</g></g>`).join("");
  const description = external ? "Agent 自带提示词未公开" : "系统提示词与调用上下文";
  return `<section class="tr-mail" data-masked="${scanned}" data-mail-uid="${uid}" style="--stamp-scale:${scale}" aria-label="${esc(names)} · ${description}${scanned ? ` · 已脱敏 ${request.masked_values} 处` : ""}">
    <svg class="tr-sky" viewBox="0 0 900 228" aria-hidden="true">
      <defs>
        <clipPath id="${uid}-reveal"><rect class="tr-reveal-rect" x="332" y="-46" width="0" height="90"/></clipPath>
        <pattern id="${uid}-grating" width="5" height="5" patternUnits="userSpaceOnUse" patternTransform="rotate(27)">
          <path d="M0 0V5" stroke="#175b94" stroke-width="1.7" opacity=".58"/>
          <path d="M2 0V5" stroke="white" opacity=".45"/>
        </pattern>
        <linearGradient id="${uid}-glass" class="tr-grad-glass" x2=".85" y2=".45"><stop stop-color="#8a75f9" stop-opacity=".7"/><stop offset=".46" stop-color="#69e6ff" stop-opacity=".27"/><stop offset=".54" stop-color="#fff" stop-opacity=".56"/><stop offset="1" stop-color="#00bcd4" stop-opacity=".52"/></linearGradient>
        <linearGradient id="${uid}-paper" class="tr-grad-paper" x2=".85" y2="1"><stop stop-color="#fcfffe"/><stop offset=".52" stop-color="#bfdcff"/><stop offset="1" stop-color="#beaafa"/></linearGradient>
        <linearGradient id="${uid}-fold" class="tr-grad-fold" x2=".1" y2="1"><stop stop-color="#648ed8"/><stop offset="1" stop-color="#d1eaff"/></linearGradient>
        <linearGradient id="${uid}-cloud" class="tr-grad-cloud" x2=".35" y2="1"><stop stop-color="#fff"/><stop offset=".55" stop-color="#a1eaff"/><stop offset="1" stop-color="#628deb"/></linearGradient>
        <linearGradient id="${uid}-beam" class="tr-grad-beam"><stop stop-color="#be90ff"/><stop offset="1" stop-color="#68f6ff"/></linearGradient>
      </defs>
      ${series(80, i => `<circle fill="white" opacity="${.16+i%6*.1}" cx="${i*347%900}" cy="${i*i*7%226}" r="${.45+i%4*.28}"/>`)}
      <g fill="url(#${uid}-beam)">${[[45,48,0.65],[249,161,0.6],[558,33,.74],[672,142,.6],[848,40,.92]].map(([x,y,s]) => `<path transform="translate(${x} ${y}) scale(${s})" d="${star}"/>`).join("")}</g>
      <g transform="translate(0 40)">
      <g fill="none" stroke="url(#${uid}-beam)">
        ${series(9, i => `<path opacity=".21" d="M135 105 Q260 ${25+i*19} 420 106 T770 104"/>`)}
        <path d="M145 105H770" stroke-dasharray="3 6"/>
        <path d="M286 99l7 6-7 6m363-12 7 6-7 6" stroke-width="2"/>
        <ellipse cx="770" cy="104" rx="100" ry="49" transform="rotate(-25 770 104)" opacity=".6"/>
        <circle cx="770" cy="104" r="80" opacity=".26" stroke-dasharray="2 6"/>
      </g>
      <g class="tr-letter" opacity="0">
        <g transform="translate(436 105) scale(.56) translate(-436 -105)">
          ${envelope(uid)}
          <g transform="translate(0 75)">${polarizerSvg(uid)}</g>
        </g>
      </g>
      <g class="tr-assembly" opacity="0" transform="translate(436 105) scale(.56) translate(-436 -105)">
        ${envelope(uid, true)}
        <g class="tr-postage" transform="translate(436 94) scale(${scale})">${row}</g>
      </g>
      <g class="tr-dust" fill="#fff">${series(72,i => `<circle opacity="0" cx="${378+i*83%116}" cy="${71+i*43%68}" r="${1+i%5*.53}" fill="${["#d9beff","#92eeff","#fff"][i%3]}"/>`)}</g>
      <g class="tr-cloud">
        <path d="M733 138a28 28 0 0 1-1-56 39 39 0 0 1 75 5 26 26 0 0 1 0 51Z" fill="url(#${uid}-cloud)" stroke="#eeffff" stroke-width="2.5"/>
        <path d="M734 137q-17-1-22-15 20 8 32-6 21 15 40 1 24 10 48-9 3 24-25 29Z" fill="var(--mail-cloud-shadow)" opacity=".23"/>
        <path class="tr-mail-cloud-star" transform="translate(770 102) scale(1.95)" fill="white" d="${star}"/>
      </g>
      </g>
    </svg>
  </section>`;
}

export function playMail(scene) {
  if (!scene) return;
  for (const animation of scene.querySelector(".tr-sky").getAnimations({ subtree: true })) animation.cancel();
  if (matchMedia("(prefers-reduced-motion: reduce)").matches) return;

  // Hand off the sealed letter at the cycle boundary. While the central copy
  // is stamped and sent, the next sheet starts the same preparation on the left.
  const scan = scene.dataset.masked === "true";
  const pack = scan ? 1850 : 420;
  const rise = pack + 740;
  const tuck = rise + 620;
  const seal = tuck + 330;
  const cycle = seal + 1280;
  const loop = (target, keys, delay = 0) => {
    const node = typeof target === "string" ? scene.querySelector(target) : target;
    const frames = keys.map(([ms, props]) => ({ offset: ms / cycle, easing: "ease-in-out", ...props }));
    // Hold each endpoint instead of interpolating back to the SVG defaults.
    node.animate([{ ...frames[0], offset: 0 }, ...frames, { ...frames.at(-1), offset: 1 }],
      { duration: cycle, iterations: Infinity, delay, fill: delay ? "none" : "backwards" });
  };
  const x = n => ({ transform: `translateX(${n}px)` });
  const y = n => ({ transform: `translateY(${n}px)` });
  // The incoming sheet fades in while the previous envelope is stamped.
  loop(".tr-letter", [[0, { ...x(-293), opacity: 0 }], [320, { opacity: 1 }],
    [seal - 120, x(-293)], [cycle, { ...x(0), opacity: 1 }]]);
  if (scan) {
    loop(".tr-reveal-rect", [[260, { width: "0px" }], [pack, { width: "208px" }]]);
    loop(".tr-polarizer", [
      [170, { ...x(332), opacity: 0 }],
      [260, { ...x(332), opacity: 1 }],
      [pack - 120, { ...x(516), opacity: 1 }],
      [pack, { ...x(540), opacity: 0 }],
    ]);
  }
  for (const part of [".tr-back", ".tr-pocket"]) {
    loop(".tr-letter " + part, [[pack, y(310)], [rise, y(0)]]);
  }
  loop(".tr-sheet", [[0, y(103)], [340, y(75)], [pack, y(75)], [rise - 100, y(0)], [tuck, y(92)]]);
  loop(".tr-letter .tr-flap", [[tuck - 80, { transform: "scaleY(0)" }], [seal, { transform: "scaleY(1)" }]]);

  // Keep the centre hidden on the initial pass, then cut directly to the
  // identical closed envelope as the moving copy resets off to the left.
  const assembly = scene.querySelector(".tr-assembly");
  const dissolve = 690;
  loop(assembly, [[dissolve, { opacity: 1 }], [dissolve + 510, { opacity: 0 }]], cycle);
  const scale = Number(scene.style.getPropertyValue("--stamp-scale")) || 1;
  const stamps = scene.querySelectorAll(".tr-stamp-drop");
  stamps.forEach((stamp, i) => {
    const drop = 40 + 160 * i / Math.max(1, stamps.length - 1);
    loop(stamp, [[drop, { ...y(-96 / scale), opacity: 0, easing: "cubic-bezier(.2,0,0,1)" }],
      [drop + 260, { ...y(0), opacity: 1 }]], cycle);
  });

  const flight = 1220;
  scene.querySelectorAll(".tr-dust circle").forEach((dot, i) => {
    const dx = 770 - dot.cx.baseVal.value, dy = 104 - dot.cy.baseVal.value;
    const start = dissolve + i % 11 * 16;
    const duration = flight + i % 7 * 55;
    // Only the vertical drift reverses mid-flight. X runs uninterrupted.
    loop(dot, [
      [start, { ...x(0), translate: "0 0", opacity: 0 }],
      [start + duration * .16, { opacity: 1 }],
      [start + duration * .5, { translate: `0 ${dy * .5 + Math.sin(i) * 38}px` }],
      [start + duration * .8, { opacity: 1 }],
      [start + duration, { ...x(dx), translate: `0 ${dy}px`, opacity: 0 }],
    ], cycle);
  });
  const arrival = dissolve + flight;
  loop(".tr-cloud", [[arrival - 240, { transform: "scale(1)" }], [arrival + 170, { transform: "scale(1.1)" }],
    [arrival + 660, { transform: "scale(1)" }]], cycle);
}
