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

const paper = `<g class="tr-paper">
          <rect x="320" y="33" width="232" height="146" rx="13" fill="url(#tr-fold)" stroke="#edfaff" stroke-width="2"/>
          <path d="M321 167L419 87Q436 75 453 87L551 167Q551 178 539 178H333Q321 178 321 167" fill="url(#tr-paper)" stroke="#e6efff"/>
          <path d="M321 47L422 126Q436 136 450 126L551 47Q551 34 538 34H334Q321 34 321 47" fill="#587bc7" opacity=".36"/>
          <path d="M321 45L422 120Q436 130 450 120L551 45Q551 34 538 34H334Q321 34 321 45" fill="url(#tr-paper)" stroke="white" stroke-width="2"/>
          <path d="M335 168H537" stroke="#668cce" stroke-width="5" stroke-dasharray="10 11" opacity=".5"/>
          <path d="M345 143h35m-35 7h22" stroke="#6785b8" stroke-width="2" opacity=".55"/>
        </g>`;

export function renderMail(trace, external) {
  const items = postage(trace);
  const names = items.map(item => item.name).join(" + ");
  const scale = Math.min(1, 220 / (items.length * 55));
  const row = items.map((item, i) => `<g transform="translate(${(i - (items.length - 1) / 2) * 55} 0)"><g class="tr-stamp-drop">${stamp(item)}</g></g>`).join("");
  const description = external ? "Agent 自带提示词未公开" : "系统提示词与调用上下文";
  return `<section class="tr-mail" style="--stamp-scale:${scale}" aria-label="${esc(names)} · ${description}">
    <header><strong>请求组装</strong><button type="button" data-action="replay" aria-label="重播请求组装动画">
      <svg viewBox="0 0 20 20" width="14" height="14" fill="none" stroke="currentColor" stroke-width="1.6"><path d="M3 3v5h5M3 8a7 7 0 1 1 1 6"/></svg>重播</button></header>
    <svg class="tr-sky" viewBox="0 0 900 270" aria-hidden="true">
      <defs>
        <linearGradient id="tr-paper" x2=".85" y2="1"><stop stop-color="#fcfffe"/><stop offset=".52" stop-color="#bfdcff"/><stop offset="1" stop-color="#beaafa"/></linearGradient>
        <linearGradient id="tr-fold" x2=".1" y2="1"><stop stop-color="#648ed8"/><stop offset="1" stop-color="#d1eaff"/></linearGradient>
        <linearGradient id="tr-cloud" x2=".35" y2="1"><stop stop-color="#fff"/><stop offset=".55" stop-color="#a1eaff"/><stop offset="1" stop-color="#628deb"/></linearGradient>
        <linearGradient id="tr-beam"><stop stop-color="#be90ff"/><stop offset="1" stop-color="#68f6ff"/></linearGradient>
      </defs>
      ${series(80, i => `<circle fill="currentColor" opacity="${.16+i%6*.1}" cx="${i*347%900}" cy="${i*i*7%266}" r="${.45+i%4*.28}"/>`)}
      <g fill="url(#tr-beam)">${[[45,48,0.65],[249,161,0.6],[558,33,.74],[672,142,.6],[848,40,.92]].map(([x,y,s]) => `<path transform="translate(${x} ${y}) scale(${s})" d="${star}"/>`).join("")}</g>
      <g transform="translate(0 65)">
      <g fill="none" stroke="url(#tr-beam)">
        ${series(9, i => `<path opacity=".21" d="M135 105 Q260 ${25+i*19} 420 106 T770 104"/>`)}
        <path d="M145 105H770" stroke-dasharray="3 6"/>
        <path d="M286 99l7 6-7 6m363-12 7 6-7 6" stroke-width="2"/>
        <ellipse cx="770" cy="104" rx="100" ry="49" transform="rotate(-25 770 104)" opacity=".6"/>
        <circle cx="770" cy="104" r="80" opacity=".26" stroke-dasharray="2 6"/>
      </g>
      <g class="tr-letter">${paper}</g>
      <g class="tr-postage" transform="translate(436 94) scale(${scale})">${row}</g>
      <g transform="translate(-293 0)"><g class="tr-next" opacity="0">${paper}</g></g>
      <g transform="translate(436 -24) scale(${scale})"><g class="tr-ready" opacity="0">${row}</g></g>
      <g class="tr-dust" fill="#fff">${series(72,i => `<circle opacity="0" cx="${332+i*83%209}" cy="${45+i*43%122}" r="${1+i%5*.53}" fill="${["#d9beff","#92eeff","#fff"][i%3]}"/>`)}</g>
      <g class="tr-cloud">
        <path d="M733 138a28 28 0 0 1-1-56 39 39 0 0 1 75 5 26 26 0 0 1 0 51Z" fill="url(#tr-cloud)" stroke="#eeffff" stroke-width="2.5"/>
        <path d="M734 137q-17-1-22-15 20 8 32-6 21 15 40 1 24 10 48-9 3 24-25 29Z" fill="#6875e3" opacity=".23"/>
        <path transform="translate(770 102) scale(1.95)" fill="white" d="${star}"/>
      </g>
      </g>
    </svg>
  </section>`;
}

export function playMail(scene) {
  if (!scene) return;
  for (const animation of scene.getAnimations({ subtree: true })) animation.cancel();
  if (matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  const animate = (selector, frames, duration, delay = 0, fill = "both") =>
    scene.querySelector(selector).animate(frames, { duration, delay, easing: "ease-in-out", fill });

  // The envelope enters from the left. Its postage waits directly above
  // the destination, then lands in order before the request becomes light.
  animate(".tr-letter", [
    { transform: "translateX(-293px)", opacity: 1 },
    { transform: "translateX(0px)", opacity: 1, offset: .21 },
    { transform: "translateX(0px)", opacity: 1, offset: .60 },
    { transform: "translateX(25px) scale(.86)", opacity: 0, offset: .76 },
    { transform: "translateX(25px) scale(.86)", opacity: 0 },
  ], 4200);
  const scale = Number(scene.style.getPropertyValue("--stamp-scale")) || 1;
  const stamps = [...scene.querySelectorAll(".tr-postage .tr-stamp-drop")];
  stamps.forEach((stamp, i) => stamp.animate([
    { transform: `translateY(${-118/scale}px)` },
    { transform: `translateY(${7/scale}px)`, offset: .84 },
    { transform: "translateY(0)" },
  ], { duration: 650, delay: 950 + i*440/Math.max(1,stamps.length-1), easing: "ease-in-out", fill: "both" }));
  animate(".tr-letter .tr-paper", [{ transform: "scale(1)" }, { transform: "scale(.98)" }, { transform: "scale(1)" }], 250, 2010);
  animate(".tr-postage", [{ opacity: 1 }, { opacity: 0 }], 520, 2520);
  scene.querySelectorAll(".tr-dust circle").forEach((dot, i) => {
    const dx = 770 - dot.cx.baseVal.value, dy = 104 - dot.cy.baseVal.value;
    dot.animate([
      { opacity: 0 }, { opacity: 1, offset: .13 },
      { transform: `translate(${dx*.56}px,${dy*.6+Math.sin(i)*38}px)`, opacity: 1, offset: .55 },
      { transform: `translate(${dx}px,${dy}px)`, opacity: 0 },
    ], { duration: 1250+i%7*60, delay: 2630+i%11*32, easing: "ease-in-out" });
  });
  animate(".tr-cloud", [{ transform: "scale(1)" }, { transform: "scale(1.18)", filter: "drop-shadow(0 0 21px #70eeff)" }, { transform: "scale(1)" }], 930, 3810);
  // Finish with a new envelope ready on the left; the replay starts at
  // the same composition instead of teleporting the previous request back.
  animate(".tr-next", [{ opacity: 0, transform: "translateX(-18px)" }, { opacity: 1, transform: "translateX(0)" }], 650, 4150);
  animate(".tr-ready", [{ opacity: 0, transform: "translateY(-7px)" }, { opacity: 1, transform: "translateY(0)" }], 480, 4250);
}
