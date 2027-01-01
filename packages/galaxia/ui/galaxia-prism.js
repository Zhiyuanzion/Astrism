const colors = ["rose", "amber", "yellow", "mint", "cyan", "blue", "violet"];
export function spectrum(i) {
  return "var(--spectrum-" + colors[i % colors.length] + ")";
}

// Never paginate: when a side exceeds one vertical column, split evenly into multiple columns
// and expand the stage width so fit-to-viewport keeps every node visible without overlap.
export function prismPage(width, height, entries) {
  const compact = width < 550 || height < 400;
  const label = Math.min(148, Math.max(92, Math.floor(width * .28)));
  const pitch = compact ? 84 : 98;
  const perCol = Math.max(1, Math.floor((height - 48) / pitch));
  const plans = entries.filter(n => n.phase === "plan");
  const actions = entries.filter(n => n.phase !== "plan");

  const planCols = plans.length ? Math.max(1, Math.ceil(plans.length / perCol)) : 0;
  const actionCols = actions.length ? Math.max(1, Math.ceil(actions.length / perCol)) : 0;
  const baseRx = Math.min(Math.max(width * .33, compact ? 116 : 168), 320);
  const colStep = Math.max(label + 14, compact ? 104 : 132);
  const padX = Math.ceil(label / 2) + 18;
  const leftSpan = planCols ? baseRx + (planCols - 1) * colStep + padX : baseRx * .55;
  const rightSpan = actionCols ? baseRx + (actionCols - 1) * colStep + padX : baseRx * .55;

  const stageWidth = Math.max(width, Math.ceil(leftSpan + rightSpan));
  const extraX = Math.max(0, stageWidth - (leftSpan + rightSpan));
  const cx = Math.round(leftSpan + extraX / 2);
  const cy = Math.round(height / 2 - 10);

  const coords = [], visible = [];
  for (const [column, side, colCount] of [[plans, -1, planCols], [actions, 1, actionCols]]) {
    if (!column.length) continue;
    const baseSize = Math.floor(column.length / colCount);
    const rem = column.length % colCount;
    let cursor = 0;
    for (let c = 0; c < colCount; c++) {
      const count = baseSize + (c < rem ? 1 : 0);
      const rows = column.slice(cursor, cursor + count);
      const x = Math.round(cx + side * (baseRx + c * colStep));
      const availH = Math.max(0, height - 134);
      const spacing = rows.length > 1 ? Math.min(pitch * 1.4, availH / (rows.length - 1)) : 0;
      const stagger = colCount > 1 && c % 2 === 1 && rows.length < perCol ? spacing * .18 : 0;
      rows.forEach((entry, i) => {
        const y = Math.round(cy + (i - (rows.length - 1) / 2) * spacing + stagger);
        const globalIdx = cursor + i;
        coords.push({
          x,
          y,
          index: globalIdx,
          hue: column.length > 1 ? Math.round(6 * globalIdx / (column.length - 1)) : 4,
        });
        visible.push(entry);
      });
      cursor += count;
    }
  }
  return {
    layout: { cx, cy, rx: baseRx, ry: height * .36, coords, compact, label },
    stageWidth,
    stageHeight: height,
    visible,
    page: 0,
    pages: 1,
  };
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
