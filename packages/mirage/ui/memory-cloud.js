import { escapeHtml } from "astrism/scripts/store.js";

const CLOUD_COLORS = [
  "#256ce0",
  "#c99c47",
  "#138a57",
  "#7c3aed",
  "#0ea5e9",
  "#e11d48",
];

function hashString(str) {
  let h = 2166136261;
  const s = String(str || "");
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return h >>> 0;
}

/**
 * Renders an interactive SVG Knowledge/Memory Cloud Graph grouping memories around Tag Hubs.
 */
export function renderMemoryCloudSvg(
  memories,
  { selectedTag = "", selectedId = "", width = 340, height = 220 } = {}
) {
  const list = Array.isArray(memories) ? memories : [];
  if (!list.length) {
    return `<div class="empty-state" style="padding:18px;">暂无长期记忆节点，新增或派发记忆后将在此生成知识云图。</div>`;
  }

  const tagMap = new Map();
  for (const m of list) {
    const tag = String(m.tag || "未分类").trim() || "未分类";
    let arr = tagMap.get(tag);
    if (!arr) {
      arr = [];
      tagMap.set(tag, arr);
    }
    arr.push(m);
  }

  const tags = Array.from(tagMap.keys()).slice(0, 8);
  const cx = width / 2;
  const cy = height / 2;
  const hubRadiusX = Math.max(66, width * 0.27);
  const hubRadiusY = Math.max(44, height * 0.25);

  const hubNodes = tags.map((tag, i) => {
    const angle = (i / Math.max(1, tags.length)) * Math.PI * 2 - Math.PI / 2;
    const x = tags.length === 1 ? cx : cx + Math.cos(angle) * hubRadiusX;
    const y = tags.length === 1 ? cy : cy + Math.sin(angle) * hubRadiusY;
    const items = tagMap.get(tag) || [];
    const color = CLOUD_COLORS[hashString(tag) % CLOUD_COLORS.length];
    return {
      tag,
      x,
      y,
      angle,
      r: Math.min(20, 10 + items.length * 2.2),
      color,
      items,
      pinnedCount: items.filter((it) => it.pinned).length,
    };
  });

  const edges = [];
  const leafNodes = [];

  for (const hub of hubNodes) {
    const maxLeaves = Math.min(hub.items.length, 6);
    for (let j = 0; j < maxLeaves; j++) {
      const m = hub.items[j];
      const spread = (j - (maxLeaves - 1) / 2) * 0.48;
      const a = hub.angle + spread + ((hashString(m.id) % 20) - 10) * 0.015;
      const dist = 34 + (j % 2) * 14 + (m.pinned ? 4 : 0);
      const lx = Math.max(20, Math.min(width - 20, hub.x + Math.cos(a) * dist));
      const ly = Math.max(18, Math.min(height - 18, hub.y + Math.sin(a) * dist));
      const mx = (hub.x + lx) / 2 + Math.sin(a) * 6;
      const my = (hub.y + ly) / 2 - Math.cos(a) * 6;

      edges.push(
        `<path class="mem-cloud-edge ${selectedTag === hub.tag || selectedId === m.id ? "is-lit" : ""}" d="M${hub.x.toFixed(1)},${hub.y.toFixed(1)} Q${mx.toFixed(1)},${my.toFixed(1)} ${lx.toFixed(1)},${ly.toFixed(1)}" style="--node-color:${hub.color};" />`
      );
      leafNodes.push({
        mem: m,
        x: lx,
        y: ly,
        color: hub.color,
        r: m.pinned ? 6 : 4.2,
      });
    }
  }

  return `
    <svg class="mem-cloud-svg" viewBox="0 0 ${width} ${height}" width="100%" height="${height}" role="img" aria-label="长期记忆关联云图">
      <defs>
        <radialGradient id="stella-cloud-bg" cx="50%" cy="50%" r="60%">
          <stop offset="0%" stop-color="rgba(37, 108, 224, 0.10)" />
          <stop offset="65%" stop-color="rgba(201, 156, 71, 0.05)" />
          <stop offset="100%" stop-color="rgba(255, 255, 255, 0)" />
        </radialGradient>
      </defs>
      <ellipse cx="${cx}" cy="${cy}" rx="${width * 0.44}" ry="${height * 0.44}" fill="url(#stella-cloud-bg)" />
      ${edges.join("")}
      ${leafNodes
        .map((n) => {
          const isSel = selectedId === n.mem.id;
          return `
            <g class="mem-cloud-leaf ${n.mem.pinned ? "is-pinned" : ""} ${isSel ? "is-selected" : ""}" data-cloud-mem="${escapeHtml(n.mem.id)}">
              ${n.mem.pinned ? `<circle cx="${n.x.toFixed(1)}" cy="${n.y.toFixed(1)}" r="${n.r + 3.5}" class="mem-cloud-halo" />` : ""}
              <circle cx="${n.x.toFixed(1)}" cy="${n.y.toFixed(1)}" r="${n.r}" fill="${n.color}" />
              <title>${escapeHtml(`[${n.mem.tag}] ${n.mem.content}`)}</title>
            </g>
          `;
        })
        .join("")}
      ${hubNodes
        .map((hub) => {
          const isTagSel = selectedTag === hub.tag;
          return `
            <g class="mem-cloud-hub ${isTagSel ? "is-selected" : ""}" data-cloud-tag="${escapeHtml(hub.tag)}">
              <circle cx="${hub.x.toFixed(1)}" cy="${hub.y.toFixed(1)}" r="${hub.r + 5}" fill="${hub.color}" opacity="0.16" />
              <circle cx="${hub.x.toFixed(1)}" cy="${hub.y.toFixed(1)}" r="${hub.r}" fill="${hub.color}" opacity="0.90" />
              <text x="${hub.x.toFixed(1)}" y="${(hub.y + hub.r + 12).toFixed(1)}" text-anchor="middle" class="mem-cloud-label">${escapeHtml(hub.tag)} (${hub.items.length})</text>
            </g>
          `;
        })
        .join("")}
    </svg>
  `;
}
