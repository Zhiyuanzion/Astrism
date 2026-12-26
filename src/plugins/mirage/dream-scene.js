import { DEFAULT_CHIEF_AVATAR, escapeHtml as esc } from "../../scripts/store.js";
import { agentShortName, canonicalAgentKey } from "../agents/shared.js";
import { agentSvg } from "../../scripts/views/herdr-agents.js";
import { spectrum } from "../../scripts/views/galaxia-prism.js";

function sources(data) {
  const counts = new Map();
  for (const item of data.items || []) {
    for (const raw of new Set(item.sources || [])) {
      const key = canonicalAgentKey(String(raw).split(":")[0]);
      counts.set(key, (counts.get(key) || 0) + 1);
    }
  }
  const signals = new Map((data.agent_signals || []).map(s => [canonicalAgentKey(s.agent), s.session_count]));
  return (data.agents_catalog || []).filter(a =>
    !["nexus","swarm"].includes(a.key) && a.available !== false &&
    a.source_enabled !== false && data.source_agents?.[a.key] !== false
  ).map(a => {
    const key = canonicalAgentKey(a.key);
    const memories = counts.get(key) || 0;
    const sessions = signals.get(key) || 0;
    return {key, name: a.kind === "custom" ? a.label : agentShortName(key) || a.label, memories, sessions};
  });
}

function nightSky(w,h) {
  let stars = "";
  for (let i=0; i<w/9; i++) {
    const x = (i * 137.51) % w, y = (i*i*19.317) % (h-20);
    stars += i%8 ? `<circle cx="${x}" cy="${y}" r="${.6+i%3*.3}" opacity="${.24+i%5*.13}"/>`
      : `<path transform="translate(${x} ${y})" d="M0 -5L1 -1 4 0 1 1 0 5 -1 1 -4 0 -1 -1Z"/>`;
  }
  return `<g fill="var(--dream-light)">${stars}</g>
    <path fill="var(--dream-mist)" opacity=".12" d="M0 ${h-40} Q${w*.13} ${h-85} ${w*.32} ${h-29} T${w*.7} ${h-34} T${w} ${h-56} V${h} H0Z"/>`;
}

const sleeper = `<div class="dream-stella" aria-hidden="true">
  <img src="${DEFAULT_CHIEF_AVATAR}" alt="">
  <svg viewBox="0 0 140 155" fill="none">
    <path fill="var(--spectrum-violet)" d="M11 70Q16 18 66 11Q118 5 130 63Q112 38 103 48Q45 25 11 70Z"/>
    <path fill="var(--dream-mist)" opacity=".55" d="M17 61Q27 12 86 13Q48 14 32 52Z"/>
    <path fill="var(--dream-light)" d="M10 67 Q43 22 103 48Q120 55 114 69Q56 38 14 83Q4 80 10 67Z"/>
    <path stroke="var(--dream-mist)" stroke-width="3" stroke-linecap="round" d="M14 78 Q51 37 112 65"/>
    <circle cx="129" cy="69" r="10" fill="var(--dream-light)"/>
    <path fill="var(--spectrum-yellow)" d="M55 21Q45 39 68 36Q56 48 47 36Q42 26 55 21ZM82 19L84 25 90 27 84 29 82 35 80 29 74 27 80 25Z"/>
    <path fill="var(--dream-mist)" d="M0 144Q15 129 52 138Q82 129 129 143L140 155H0Z"/>
    <path fill="var(--dream-light)" d="M0 151Q23 138 55 144Q88 137 140 151V155H0Z"/>
  </svg>
</div>`;

const cloud = `<svg class="dream-cloud" viewBox="0 0 180 94" aria-hidden="true">
  <g fill="var(--dream-light)">
    <path d="M40 68C8 68 10 28 41 29C46 7 71 4 86 16C101 -4 138 10 135 29C167 22 175 65 144 68Z"/>
    <ellipse cx="58" cy="77" rx="7" ry="4"/><circle cx="46" cy="87" r="3"/>
  </g>
  <path fill="var(--spectrum-amber)" d="M85 23C69 37 86 56 103 44C88 65 60 47 70 30Q75 23 85 23Z"/>
  <path fill="var(--spectrum-violet)" d="M107 17L110 27 119 30 110 33 107 42 104 33 95 30 104 27ZM54 36L56 42 62 44 56 46 54 52 52 46 46 44 52 42Z"/>
  <circle cx="126" cy="46" r="3" fill="var(--spectrum-blue)"/>
</svg>`;

export function mountDreamScene(ctx, host) {
  let list = [], lastKey, lastWidth;
  function draw() {
    const w = host.clientWidth;
    if (!w) return;
    lastWidth = w;
    const cx = w/2;
    const topCount = Math.min(list.length, Math.max(1,Math.min(4, Math.floor((w-170)/94))),
      Math.max(1, list.length-4));
    const sides = Math.ceil((list.length-topCount)/2);
    const columns = Math.max(1, Math.floor((cx-80)/86));
    const bands = Math.ceil(sides/columns);
    const clearance = topCount % 2 || (topCount && (w-150)/topCount < 178) ? 32 : 0;
    const h = 278 + clearance + Math.max(0,bands-2)*87;
    const cloudY = h-180;
    host.style.height = h+"px";
    host.style.setProperty("--dream-y", (cloudY-38)+"px");
    let lines = "", badges = "";
    list.forEach(({key,name,memories,sessions}, i) => {
      const top = i < topCount;
      const j = Math.floor((i-topCount)/2);
      const side = (i-topCount)%2 ? 1 : -1;
      const tier = Math.floor(j/columns);
      const n = Math.min(columns,sides-tier*columns);
      const fraction = (j%columns+.5)/Math.max(1,n);
      const space = Math.min(192,(w-150)/Math.max(topCount,1));
      const x = top ? cx+(i-(topCount-1)/2)*space : cx+side*(76+fraction*(cx-82));
      const y = top ? 30 : clearance + (bands > 1 ? 103+tier*87 : 181-89*Math.sin(fraction*1.6));
      const hue = spectrum((i*3+4)%7);
      const active = memories || sessions;
      const bend = top ? (y+cloudY)*.5+15 : cloudY+26;
      const path = `M${x},${top && x===cx ? y+55 : y} Q${x*.45+cx*.55},${bend} ${cx},${cloudY}`;
      lines += `<g style="color:${hue}" fill="none" stroke="currentColor">
        <path d="${path}" opacity="${active ? .54 : .2}" stroke-dasharray="3 4"/>
        ${active ? `<path class="dream-packet" d="${path}" pathLength="100" style="animation-delay:-${i*.67}s"/>` : ""}
      </g>`;
      const info = memories ? memories+" 条记忆" : sessions ? sessions+" 个会话" : "暂无记录";
      badges += `<div class="dream-agent${active ? "" : " is-quiet"}" style="left:${x}px;top:${y}px;--signal:${hue}" title="${esc(name)} · ${info}">
        <span>${agentSvg(key)}</span><strong>${esc(name)}</strong><small>${info}</small>
      </div>`;
    });
    host.innerHTML = `<svg class="dream-sky" width="${w}" height="${h}" aria-hidden="true">${nightSky(w,h)}${lines}</svg>
      ${cloud}${sleeper}${badges}`;
  }
  const observer = new ResizeObserver(() => {
    if (host.clientWidth !== lastWidth) draw();
  });
  observer.observe(host);
  ctx.onDispose(()=>observer.disconnect());
  return (data, busy) => {
    host.classList.toggle("is-dreaming",busy);
    const next = sources(data).sort((a,b) => b.memories-a.memories || b.sessions-a.sessions);
    const signature = JSON.stringify(next);
    if (signature === lastKey) return;
    lastKey = signature;
    list = next;
    draw();
  };
}
