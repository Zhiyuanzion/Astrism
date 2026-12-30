import { prismLight, prismPage, prismRay } from "./galaxia-prism.js";
import { escapeHtml as esc } from "../store.js";
import { icon } from "./library-groups.js";
import { agentSvg } from "./herdr-agents.js";
import { canonicalAgentKey } from "../../plugins/agents/shared.js";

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

const TAU = Math.PI * 2;
const labels = {
  running: "运行中", done: "已完成", failed: "失败", idle: "空闲",
  attention: "待处理", pending: "待确认", paused: "已暂停",
};

// Fit actual label boxes instead of shrinking the entire drawing as counts rise.
export function orbitLayout(width, height, total) {
  const compact = width < 540 || height < 400;
  const label = Math.min(compact ? 104 : 126, Math.floor(width * .29));
  const cx = width / 2, cy = height / 2 - 18;
  const rx = Math.min(cx - label / 2 - 8, width * .37, height * .76);
  const ry = Math.min(cy - 35, height * .37, Math.max(172, width * .52));
  const box = compact ? 82 : 91;
  const core = compact ? 102 : 122;
  function place(n) {
    for (const offset of [0, .5, .25]) {
      const coords = [];
      for (let i = 0; i < n; i++) {
        const angle = (i + offset) * TAU / n - Math.PI / 2;
        const x = Math.round(cx + Math.cos(angle) * rx);
        const y = Math.round(cy + Math.sin(angle) * ry);
        if (Math.abs(x-cx) < (label+core)/2 + 3 && Math.abs(y-cy) < (compact ? 104 : 126)) break;
        if (coords.some(p => Math.abs(p.x-x) < label+3 && Math.abs(p.y-y) < box)) break;
        coords.push({x,y});
      }
      if (coords.length === n) return coords;
    }
    return null;
  }
  let size = Math.min(total, 16);
  let coords;
  while (size && !(coords = place(size))) size--;
  return { cx, cy, rx, ry, compact, label, size: size || 1, coords: coords || [] };
}

// Never paginate: if nodes exceed one orbit ring, add concentric outer rings and expand stage size.
export function orbitPage(width, height, count) {
  const full = orbitLayout(width, height, count);
  if (count <= full.size) {
    const layout = count === full.size ? full : orbitLayout(width, height, count);
    if (layout.coords.length < count) {
      layout.coords = Array.from({length: count}, (_, i) => full.coords[Math.floor(i * full.size / count)]);
    }
    return {layout, stageWidth: width, stageHeight: height, first: 0, page: 0, pages: 1, count};
  }

  const compact = full.compact;
  const label = full.label;
  const box = compact ? 82 : 91;
  const ringStepX = label + 18;
  const ringStepY = box + 16;
  const rings = [];
  let remaining = count;
  let rIdx = 0;
  while (remaining > 0) {
    const rx = full.rx + rIdx * ringStepX;
    const ry = full.ry + rIdx * ringStepY;
    const approxPerim = TAU * Math.sqrt((rx * rx + ry * ry) / 2);
    const cap = rIdx === 0 ? full.size : Math.max(6, Math.floor(approxPerim / Math.max(label + 8, box + 8)));
    const take = Math.min(remaining, cap);
    rings.push({ rx, ry, take, offset: rIdx % 2 === 1 ? 0.5 : 0 });
    remaining -= take;
    rIdx++;
  }

  const maxRing = rings[rings.length - 1];
  const stageWidth = Math.max(width, Math.ceil((maxRing.rx + label / 2 + 18) * 2));
  const stageHeight = Math.max(height, Math.ceil((maxRing.ry + box / 2 + 28) * 2));
  const cx = Math.round(stageWidth / 2);
  const cy = Math.round(stageHeight / 2 - 12);
  const coords = [];
  for (const ring of rings) {
    for (let i = 0; i < ring.take; i++) {
      const angle = (i + ring.offset) * TAU / ring.take - Math.PI / 2;
      coords.push({
        x: Math.round(cx + Math.cos(angle) * ring.rx),
        y: Math.round(cy + Math.sin(angle) * ring.ry),
      });
    }
  }
  const layout = { cx, cy, rx: full.rx, ry: full.ry, compact, label, size: count, coords };
  return { layout, stageWidth, stageHeight, first: 0, page: 0, pages: 1, count };
}

function sky(width, height, {cx,cy,rx,ry,compact}) {
  // Stable points prevent visible flicker during streaming updates.
  let seed = 17;
  const random = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  let stars = "", ticks = "";
  for (let i = 0; i < Math.min(400, width*height/1750); i++) {
    const x = Math.round(random()*width), y = Math.round(random()*height);
    stars += i%19 ? `<circle cx="${x}" cy="${y}" r="${i%6 ? .7 : 1.2}" opacity="${(.14+random()*.45).toFixed(2)}"/>`
      : `<path d="M${x} ${y-4}l.9 3.1 3.1.9-3.1.9-.9 3.1-.9-3.1-3.1-.9 3.1-.9z"/>`;
  }
  const r = compact ? 43 : 55;
  for (let i=0;i<60;i++) ticks += `<path transform="rotate(${i*6})" d="M0 -${r}v-${i%5 ? 2 : 6}"/>`;
  return `<g class="orbit-stars">${stars}</g>
    <g class="orbit-grid" transform="translate(${cx} ${cy})">
      <ellipse rx="${rx}" ry="${ry}"/>
      <ellipse rx="${rx+16}" ry="${ry+14}" stroke-dasharray="1 6"/>
      <ellipse rx="${rx*.67}" ry="${ry*.67}" stroke-dasharray="3 7"/>
      <circle r="${r-4}"/><g class="orbit-ticks">${ticks}</g>
    </g>`;
}

function nodeAttrs(n) {
  if (n.kind === "project") return `data-project-path="${esc(n.path)}"`;
  if (n.kind === "room") return `data-room-id="${esc(n.roomId)}"`;
  if (n.kind === "session") return `data-sid="${esc(n.sid)}" data-session-title="${esc(n.title)}" data-agent-type="${esc(n.agent)}"`;
  return "";
}

export function renderOrbit(viewport, model, state, avatar) {
  const { entries, core, empty } = model;
  const query = state.query.trim().toLowerCase();
  const matches = query ? entries.filter(n => [n.title,n.agent,n.path,n.detail,n.role].join(" ").toLowerCase().includes(query)) : entries;
  const baseWidth = Math.max(304, viewport.clientWidth);
  const baseHeight = Math.max(340, viewport.clientHeight);
  const slice = model.prism ? prismPage(baseWidth,baseHeight,matches,state.page)
    : orbitPage(baseWidth,baseHeight,matches.length,state.page);
  const width = slice.stageWidth || baseWidth;
  const height = slice.stageHeight || baseHeight;
  const {layout,page,pages} = slice;
  state.page = page;
  const visible = slice.visible ?? matches.slice(slice.first,slice.first+slice.count);
  const {cx,cy,coords,label,compact} = layout;
  const image = (agent, thinking = "", running = false) => {
    if (canonicalAgentKey(agent) === "kimi") return kimiMoonOrb(thinking, running);
    return (typeof avatar === "function" && avatar(agent)) || agentSvg(agent);
  };
  const links = [], nodes = [];
  visible.forEach((n,i) => {
    const {x,y} = coords[i];
    const dx = x-cx, dy = y-cy;
    const tone = n.tone || "idle";
    const selected = state.selectedId === n.id;
    const classes = `orbit-${tone}${selected ? " is-picked" : ""}`;
    const path = `M${cx} ${cy} Q${cx+dx*.5+dy*.13} ${cy+dy*.5-dx*.13} ${x} ${y}`;
    if (model.prism) {
      links.push(prismRay(layout, coords[i], n.phase === "plan", classes));
    } else links.push(`<path class="orbit-link ${classes}" d="${path}"/>`);
    const detail = n.detail || labels[tone] || labels.idle;
    const glyph = n.html || (n.kind === "project" ? icon("folder",22) : n.kind === "room" ? icon("members",21) : image(n.agent, n.thinking, tone === "running"));
    const isKimiOrb = !n.html && n.kind !== "project" && n.kind !== "room" && canonicalAgentKey(n.agent) === "kimi";
    nodes.push(`<button type="button" class="orbit-node ${classes}${isKimiOrb ? " is-kimi-moon" : ""}" data-node-id="${esc(n.id)}" data-node-kind="${n.kind}" data-phase="${n.phase || ""}" ${nodeAttrs(n)}
      style="left:${x}px;top:${y}px" aria-pressed="${selected}" title="${esc([n.title,n.role,detail,n.path].filter(Boolean).join(" · "))}">
      <span class="orbit-disc">${glyph}<i></i></span>
      <span class="orbit-caption"><strong>${esc(n.title)}</strong><small>${esc(detail)}</small></span>
    </button>`);
  });
  const stage = viewport.querySelector(".galaxia-stage");
  Object.assign(viewport.dataset, {
    mw: width, mh: height, vw: viewport.clientWidth, vh: viewport.clientHeight,
  });
  stage.style.cssText = `width:${width}px;height:${height}px;--orbit-label:${label}px;`;
  stage.classList.toggle("orbit-small", compact);
  viewport.classList.toggle("is-dispersing", Boolean(model.prism));
  stage.innerHTML = `<svg class="galaxia-svg" width="${width}" height="${height}" aria-hidden="true">
    ${sky(width,height,layout)}${links.join("")}${model.prism ? prismLight(layout) : ""}</svg>
    <div class="galaxia-nodes-layer">
      <div class="orbit-core" style="left:${cx}px;top:${cy}px" title="${esc(core.hint || core.title)}">
        <div class="orbit-sun">${model.prism ? "" : core.html || image(core.agent, core.thinking)}</div>
        <strong>${esc(core.title)}</strong><small>${esc(core.detail)}</small>
      </div>${nodes.join("")}
      ${visible.length ? "" : `<div class="orbit-empty" style="top:${cy+96}px">${esc(query ? "没有匹配的节点" : empty)}</div>`}
    </div>`;
  const pager = viewport.parentElement.querySelector(".orbit-pages");
  pager.innerHTML = pages === 1 ? "" : `
    <button data-orbit-step="-1" aria-label="上一页" ${state.page ? "" : "disabled"}>${icon("back",14)}</button>
    <span>${state.page+1} / ${pages}</span>
    <button data-orbit-step="1" aria-label="下一页" ${state.page+1<pages ? "" : "disabled"}>${icon("forward",14)}</button>`;
  return {width,height};
}
