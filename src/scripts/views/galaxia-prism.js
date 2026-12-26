const colors = ["rose", "amber", "yellow", "mint", "cyan", "blue", "violet"];
export function spectrum(i) {
  return "var(--spectrum-" + colors[i % colors.length] + ")";
}

// A short planning column stays visible while longer execution lists are paged.
export function prismPage(width, height, entries, requested) {
  const compact = width < 550 || height < 400;
  const cx = width/2, cy = height/2 - 10;
  const rx = Math.min(width*.345, 355);
  const label = Math.min(156, Math.floor(width*.29));
  const pitch = compact ? 85 : 100;
  const limit = Math.max(1, Math.floor((height - 42)/pitch));
  const plans = entries.filter(n => n.phase === "plan");
  const actions = entries.filter(n => n.phase !== "plan");
  const pages = Math.max(1, Math.ceil(Math.max(plans.length,actions.length)/limit));
  const page = Math.max(0, Math.min(requested, pages-1));
  const coords = [], visible = [];
  for (const column of [plans,actions]) {
    const side = column === plans ? -1 : 1;
    const start = Math.max(0, Math.min(page, Math.ceil(column.length / limit) - 1)) * limit;
    const rows = column.slice(start,start+limit);
    const spacing = Math.min(pitch*1.45,(height-139)/Math.max(1,rows.length-1));
    rows.forEach((entry,i) => {
      const y = cy + (i-(rows.length-1)/2)*spacing;
      coords.push({x:cx+side*rx, y, index:start+i, hue:rows.length > 1 ? Math.round(6*i/(rows.length-1)) : 4});
      visible.push(entry);
    });
  }
  return {layout:{cx,cy,rx,ry:height*.36,coords,compact,label},visible,page,pages};
}

export function prismRay(layout, point, planning, classes) {
  const {cx,cy,compact} = layout;
  const {x,y,index} = point;
  const scale = compact ? .78 : 1;
  const x0 = cx + (planning ? -24 : 20)*scale;
  const y0 = cy - (planning ? 2 : 4)*scale;
  const d = planning
    ? `M${x} ${y} C${x+(cx-x)*.45} ${y} ${x0-34} ${y0} ${x0} ${y0}`
    : `M${x0} ${y0} Q${cx+(x-cx)*.61} ${y} ${x} ${y}`;
  return `<g class="dispersion-ray ${planning ? "is-incident " : ""}${classes}" style="color:${planning ? "var(--prism-beam, var(--dream-light))" : spectrum(point.hue)}">
    <path d="${d}" stroke-width="${planning ? 13 : 5}" opacity="${planning ? ".22" : ".16"}"/>
    <path d="${d}" stroke-width="${planning ? 5 : 1.45}"/>
    <path class="ray-spark" d="${d}" pathLength="100" style="animation-delay:-${index*.38}s"/>
  </g>`;
}

let serial = 0;
export function prismLight({cx,cy,compact,rx,ry}) {
  const id = "prism-glass-" + ++serial;
  const scale = compact ? .78 : 1;
  const spread = Math.min(rx*.88/scale, 195);
  const fan = colors.map((_,i) => {
    const y = (i-3)*Math.min(10,ry/scale/14);
    return `<path fill="${spectrum(i)}" d="M20 -4 L${spread} ${y-12} L${spread} ${y-2} Z"/>
      <path d="M20 -4 L${spread} ${y-7}" stroke="${spectrum(i)}" stroke-width="1.4"/>`;
  }).join("");
  return `<defs>
    <linearGradient id="${id}" x2=".65" y2="1">
      <stop stop-color="var(--dream-light)" stop-opacity=".95"/>
      <stop offset=".45" stop-color="var(--spectrum-cyan)" stop-opacity=".36"/>
      <stop offset=".8" stop-color="var(--spectrum-blue)" stop-opacity=".52"/>
      <stop offset="1" stop-color="var(--spectrum-violet)" stop-opacity=".84"/>
    </linearGradient>
    <linearGradient id="${id}-fade" gradientUnits="userSpaceOnUse" x1="20" x2="${spread}"><stop stop-color="#ffffff"/><stop offset="1" stop-color="#ffffff" stop-opacity="0"/></linearGradient>
    <mask id="${id}-fan" maskUnits="userSpaceOnUse" x="19" y="-60" width="${spread}" height="120"><rect x="19" y="-60" width="${spread}" height="120" fill="url(#${id}-fade)"/></mask>
    </defs>
    <g transform="translate(${cx} ${cy}) scale(${scale})" class="dispersion-glass">

      <g mask="url(#${id}-fan)">${fan}</g>
      <path d="M-42 31 L0 -45 L14 -41 L49 23 L42 31 Z" stroke="var(--spectrum-cyan)" fill="url(#${id})"/>
      <path d="M0 -45 L42 31 H-42 Z" stroke="var(--prism-edge, var(--dream-light))" stroke-width="1.6" fill="url(#${id})" stroke-linejoin="round"/>
      <path d="M-42 31 L4 18 L42 31 Z M0 -45 L4 18 L-42 31 Z" fill="var(--dream-light)" opacity=".25"/>
      <path d="M-24 -2 L21 -4" stroke="var(--prism-beam, var(--dream-light))" stroke-width="4"/>
      <path d="M20 -17 L22 -6 L33 -4 L22 -2 L20 9 L18 -2 L7 -4 L18 -6Z" fill="var(--prism-beam, var(--dream-light))"/>
    </g>`;
}
