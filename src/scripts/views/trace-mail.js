import { agentAvatarUrl } from "../../plugins/agents/shared.js";
import { glyph } from "../plugins/packages.js";
import { escapeHtml as esc } from "../store.js";

// Stages belong to the whole call, including when it spans several model requests.
function postage(trace) {
  const agent = trace.canonical_agent || trace.agent;
  const avatar = agentAvatarUrl(agent) || agentAvatarUrl(trace.agent)
    || (/qoder/i.test(agent) ? "assets/agents/qoder.svg" : "");
  const stamps = [{
    name: trace.agent || "Agent", color: "#2066c6",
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

const polarizer = `<g class="tr-polarizer" opacity="0">
  <rect x="-31" y="-59" width="62" height="148" rx="7" fill="url(#tr-glass)" stroke="#d7fdff" stroke-width="1.8"/>
  <rect x="-29" y="-57" width="58" height="144" rx="6" fill="url(#tr-grating)" stroke="#3869a4" stroke-width=".8"/>
  <path d="M0-58V88" stroke="#00ebff" stroke-width="4" opacity=".5"/>
  <path d="M0-58V88" stroke="white" stroke-width="1.4"/>
  <path d="M-7-58H7L0-50ZM-7 88H7L0 80Z" fill="#f2ffff"/>
  <path transform="translate(0 -58) scale(.7)" fill="white" d="${star}"/>
</g>`;

function envelope(sealed = false) {
  return `<g class="tr-paper">
    <rect class="tr-back" x="320" y="33" width="232" height="146" rx="13" fill="url(#tr-fold)" stroke="var(--mail-edge)" stroke-width="2"/>
    ${sealed ? "" : `<g class="tr-sheet" transform="translate(0 92)">
      ${sheet}
      <path clip-path="url(#tr-reveal)" d="${marks}" stroke="#00b8c8" stroke-width="8.4" stroke-linecap="round"/>
    </g>`}
    <g class="tr-pocket">
    <path d="M321 45L436 125L551 45V166Q551 178 539 178H333Q321 178 321 166Z" fill="url(#tr-fold)" stroke="var(--mail-edge)"/>
    <path d="M321 167L419 87Q436 75 453 87L551 167Q551 178 539 178H333Q321 178 321 167" fill="url(#tr-paper)" stroke="var(--mail-edge-soft)"/>
    <g class="tr-flap">
    <path d="M321 47L422 126Q436 136 450 126L551 47Q551 34 538 34H334Q321 34 321 47" fill="var(--mail-fold-shadow)" opacity=".36"/>
    <path d="M321 45L422 120Q436 130 450 120L551 45Q551 34 538 34H334Q321 34 321 45" fill="url(#tr-paper)" stroke="white" stroke-width="2"/>
    </g>
    <path d="M335 168H537" stroke="var(--mail-postmark)" stroke-width="5" stroke-dasharray="10 11" opacity=".5"/>
    <path d="M345 143h35m-35 7h22" stroke="var(--mail-postmark)" stroke-width="2" opacity=".55"/>
    </g>
  </g>`;
}

export function renderMail(trace, external) {
  const items = postage(trace);
  const names = items.map(item => item.name).join(" + ");
  const scale = Math.min(1, 220 / (items.length * 55));
  const row = items.map((item, i) => `<g transform="translate(${(i - (items.length - 1) / 2) * 55} 0)"><g class="tr-stamp-drop">${stamp(item)}</g></g>`).join("");
  const description = external ? "Agent 自带提示词未公开" : "系统提示词与调用上下文";
  return `<section class="tr-mail" style="--stamp-scale:${scale}" aria-label="${esc(names)} · ${description} · 红青扫描仅为示意，不代表已对请求脱敏">
    <header><strong>请求组装</strong>
    <div class="tr-playback">
      <label title="仅演示红青标记变化，不处理实际请求"><input type="checkbox" data-polarize>偏振演示</label>
      <button type="button" data-action="pause-mail" aria-label="暂停请求动画">暂停</button>
      <button type="button" data-action="replay" aria-label="重播请求组装动画">
      <svg viewBox="0 0 20 20" width="14" height="14" fill="none" stroke="currentColor" stroke-width="1.6"><path d="M3 3v5h5M3 8a7 7 0 1 1 1 6"/></svg>重播</button>
    </div></header>
    <svg class="tr-sky" viewBox="0 0 900 228" aria-hidden="true">
      <defs>
        <clipPath id="tr-reveal"><rect x="-220" y="-46" width="220" height="90"/></clipPath>
        <pattern id="tr-grating" width="5" height="5" patternUnits="userSpaceOnUse" patternTransform="rotate(27)">
          <path d="M0 0V5" stroke="#175b94" stroke-width="1.7" opacity=".58"/>
          <path d="M2 0V5" stroke="white" opacity=".45"/>
        </pattern>
        <linearGradient id="tr-glass" x2=".85" y2=".45"><stop stop-color="#8a75f9" stop-opacity=".7"/><stop offset=".46" stop-color="#69e6ff" stop-opacity=".27"/><stop offset=".54" stop-color="#fff" stop-opacity=".56"/><stop offset="1" stop-color="#00bcd4" stop-opacity=".52"/></linearGradient>
        <linearGradient id="tr-paper" x2=".85" y2="1"><stop stop-color="#fcfffe"/><stop offset=".52" stop-color="#bfdcff"/><stop offset="1" stop-color="#beaafa"/></linearGradient>
        <linearGradient id="tr-fold" x2=".1" y2="1"><stop stop-color="#648ed8"/><stop offset="1" stop-color="#d1eaff"/></linearGradient>
        <linearGradient id="tr-cloud" x2=".35" y2="1"><stop stop-color="#fff"/><stop offset=".55" stop-color="#a1eaff"/><stop offset="1" stop-color="#628deb"/></linearGradient>
        <linearGradient id="tr-beam"><stop stop-color="#be90ff"/><stop offset="1" stop-color="#68f6ff"/></linearGradient>
      </defs>
      ${series(80, i => `<circle fill="white" opacity="${.16+i%6*.1}" cx="${i*347%900}" cy="${i*i*7%226}" r="${.45+i%4*.28}"/>`)}
      <g fill="url(#tr-beam)">${[[45,48,0.65],[249,161,0.6],[558,33,.74],[672,142,.6],[848,40,.92]].map(([x,y,s]) => `<path transform="translate(${x} ${y}) scale(${s})" d="${star}"/>`).join("")}</g>
      <g transform="translate(0 40)">
      <g fill="none" stroke="url(#tr-beam)">
        ${series(9, i => `<path opacity=".21" d="M135 105 Q260 ${25+i*19} 420 106 T770 104"/>`)}
        <path d="M145 105H770" stroke-dasharray="3 6"/>
        <path d="M286 99l7 6-7 6m363-12 7 6-7 6" stroke-width="2"/>
        <ellipse cx="770" cy="104" rx="100" ry="49" transform="rotate(-25 770 104)" opacity=".6"/>
        <circle cx="770" cy="104" r="80" opacity=".26" stroke-dasharray="2 6"/>
      </g>
      <g class="tr-letter" opacity="0">
        <g transform="translate(436 105) scale(.56) translate(-436 -105)">
          ${envelope()}
          <g transform="translate(0 75)">${polarizer}</g>
        </g>
      </g>
      <g class="tr-assembly" opacity="0" transform="translate(436 105) scale(.56) translate(-436 -105)">
        ${envelope(true)}
        <g class="tr-postage" transform="translate(436 94) scale(${scale})">${row}</g>
      </g>
      <g class="tr-dust" fill="#fff">${series(72,i => `<circle opacity="0" cx="${378+i*83%116}" cy="${71+i*43%68}" r="${1+i%5*.53}" fill="${["#d9beff","#92eeff","#fff"][i%3]}"/>`)}</g>
      <g class="tr-cloud">
        <path d="M733 138a28 28 0 0 1-1-56 39 39 0 0 1 75 5 26 26 0 0 1 0 51Z" fill="url(#tr-cloud)" stroke="#eeffff" stroke-width="2.5"/>
        <path d="M734 137q-17-1-22-15 20 8 32-6 21 15 40 1 24 10 48-9 3 24-25 29Z" fill="var(--mail-cloud-shadow)" opacity=".23"/>
        <path class="tr-mail-cloud-star" transform="translate(770 102) scale(1.95)" fill="white" d="${star}"/>
      </g>
      </g>
    </svg>
  </section>`;
}

export function pauseMail(scene, paused) {
  const animations = scene.querySelector(".tr-sky").getAnimations({ subtree: true });
  paused ??= animations.some(a => a.playState === "running");
  for (const animation of animations) {
    if (paused) animation.pause();
    else animation.play();
  }
  const button = scene.querySelector("[data-action=pause-mail]");
  button.textContent = paused ? "继续" : "暂停";
  button.setAttribute("aria-label", button.textContent + "请求动画");
}

export function playMail(scene) {
  if (!scene) return;
  for (const animation of scene.querySelector(".tr-sky").getAnimations({ subtree: true })) animation.cancel();
  if (matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  pauseMail(scene, false);

  // Hand off the sealed letter at the cycle boundary. While the central copy
  // is stamped and sent, the next sheet starts the same preparation on the left.
  const scan = scene.querySelector("[data-polarize]").checked;
  const pack = scan ? 2400 : 700;
  const rise = scan ? 610 : 960;
  const tuck = scan ? 1180 : 2000;
  const flap = scan ? 1420 : 2410;
  const cycle = scan ? 6000 : 5000;
  const loop = (target, keys, delay = 0) => {
    const node = typeof target === "string" ? scene.querySelector(target) : target;
    const frames = keys.map(([ms, props]) => ({ offset: ms / cycle, easing: "ease-in-out", ...props }));
    // Hold each endpoint instead of interpolating back to the SVG defaults.
    node.animate([{ ...frames[0], offset: 0 }, ...frames, { ...frames.at(-1), offset: 1 }],
      { duration: cycle, iterations: Infinity, delay, fill: delay ? "none" : "backwards" });
  };
  const x = n => ({ transform: `translateX(${n}px)` });
  const y = n => ({ transform: `translateY(${n}px)` });
  // At the hand-off boundary the next sheet is visible immediately.
  loop(".tr-letter", [[0, { opacity: 1 }]]);
  loop(".tr-letter", [[pack + flap + 80, x(-293)], [cycle, x(0)]]);
  if (scan) {
    const sweep = [[300, x(332)], [2210, x(540)]];
    loop("#tr-reveal rect", sweep);
    loop(".tr-polarizer", sweep);
    loop(".tr-polarizer", [[170, { opacity: 0 }], [320, { opacity: 1 }],
      [2140, { opacity: 1 }], [2350, { opacity: 0 }]]);
  }
  for (const part of [".tr-back", ".tr-pocket"]) {
    loop(".tr-letter " + part, [[pack, y(310)], [pack + rise, y(0)]]);
  }
  loop(".tr-sheet", [[pack, y(75)], [pack + rise*.85, y(0)], [pack + tuck, y(92)]]);
  loop(".tr-letter .tr-flap", [[pack + tuck-50, { transform: "scaleY(0)" }], [pack + flap, { transform: "scaleY(1)" }]]);

  // Keep the centre hidden on the initial pass, then cut directly to the
  // identical closed envelope as the moving copy resets off to the left.
  const assembly = scene.querySelector(".tr-assembly");
  const dissolve = 820;
  loop(assembly, [[dissolve, { opacity: 1 }], [dissolve + 470, { opacity: 0 }]], cycle);
  loop(".tr-postage", [[55, { opacity: 0 }], [140, { opacity: 1 }]], cycle);
  const scale = Number(scene.style.getPropertyValue("--stamp-scale")) || 1;
  const stamps = scene.querySelectorAll(".tr-stamp-drop");
  stamps.forEach((stamp, i) => {
    const drop = 175 + 105 * i / Math.max(1, stamps.length - 1);
    loop(stamp, [[drop, y(-134 / scale)], [drop + 210, y(0)]], cycle);
  });

  scene.querySelectorAll(".tr-dust circle").forEach((dot, i) => {
    const dx = 770 - dot.cx.baseVal.value, dy = 104 - dot.cy.baseVal.value;
    const start = dissolve + 40 + i % 11 * 14;
    const flight = 1250 + i % 7 * 65;
    loop(dot, [
      [start, { opacity: 0, transform: "translate(0,0)" }],
      [start + flight * .13, { opacity: 1, transform: `translate(${dx*.05}px,${dy*.05}px)` }],
      [start + flight * .55, { opacity: 1, transform: `translate(${dx*.56}px,${dy*.6+Math.sin(i)*38}px)` }],
      [start + flight, { opacity: 0, transform: `translate(${dx}px,${dy}px)` }],
    ], cycle);
  });
  loop(".tr-cloud", [[2050, { transform: "scale(1)" }], [2400, { transform: "scale(1.14)" }],
    [2920, { transform: "scale(1)" }]], cycle);
}
