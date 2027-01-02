import { effortSvg as svg, EFFORT_LABELS as LABELS } from "astrism/scripts/views/aureole-effort.js";

const GCLEF_PATH = "m12.049 3.5296c0.305 3.1263-2.019 5.6563-4.0772 7.7014-0.9349 0.897-0.155 0.148-0.6437 0.594-0.1022-0.479-0.2986-1.731-0.2802-2.11 0.1304-2.6939 2.3198-6.5875 4.2381-8.0236 0.309 0.5767 0.563 0.6231 0.763 1.8382zm0.651 16.142c-1.232-0.906-2.85-1.144-4.3336-0.885-0.1913-1.255-0.3827-2.51-0.574-3.764 2.3506-2.329 4.9066-5.0322 5.0406-8.5394 0.059-2.232-0.276-4.6714-1.678-6.4836-1.7004 0.12823-2.8995 2.156-3.8019 3.4165-1.4889 2.6705-1.1414 5.9169-0.57 8.7965-0.8094 0.952-1.9296 1.743-2.7274 2.734-2.3561 2.308-4.4085 5.43-4.0046 8.878 0.18332 3.334 2.5894 6.434 5.8702 7.227 1.2457 0.315 2.5639 0.346 3.8241 0.099 0.2199 2.25 1.0266 4.629 0.0925 6.813-0.7007 1.598-2.7875 3.004-4.3325 2.192-0.5994-0.316-0.1137-0.051-0.478-0.252 1.0698-0.257 1.9996-1.036 2.26-1.565 0.8378-1.464-0.3998-3.639-2.1554-3.358-2.262 0.046-3.1904 3.14-1.7356 4.685 1.3468 1.52 3.833 1.312 5.4301 0.318 1.8125-1.18 2.0395-3.544 1.8325-5.562-0.07-0.678-0.403-2.67-0.444-3.387 0.697-0.249 0.209-0.059 1.193-0.449 2.66-1.053 4.357-4.259 3.594-7.122-0.318-1.469-1.044-2.914-2.302-3.792zm0.561 5.757c0.214 1.991-1.053 4.321-3.079 4.96-0.136-0.795-0.172-1.011-0.2626-1.475-0.4822-2.46-0.744-4.987-1.116-7.481 1.6246-0.168 3.4576 0.543 4.0226 2.184 0.244 0.577 0.343 1.197 0.435 1.812zm-5.1486 5.196c-2.5441 0.141-4.9995-1.595-5.6343-4.081-0.749-2.153-0.5283-4.63 0.8207-6.504 1.1151-1.702 2.6065-3.105 4.0286-4.543 0.183 1.127 0.366 2.254 0.549 3.382-2.9906 0.782-5.0046 4.725-3.215 7.451 0.5324 0.764 1.9765 2.223 2.7655 1.634-1.102-0.683-2.0033-1.859-1.8095-3.227-0.0821-1.282 1.3699-2.911 2.6513-3.198 0.4384 2.869 0.9413 6.073 1.3797 8.943-0.5054 0.1-1.0211 0.143-1.536 0.143z";
const gcClefMarkup = `<svg viewBox="4 -1 18 27" fill="none" aria-hidden="true"><g transform="translate(7.6 1.1) scale(0.535)"><path fill="currentColor" stroke="currentColor" stroke-width="1.35" stroke-linejoin="round" stroke-linecap="round" d="${GCLEF_PATH}"/></g></svg>`;

const KIMI_SHAPES = {
  low: {
    name: "四分音符",
    tier: "low",
    zh: "低",
    moon: "弦月",
    phase: "crescent",
    desc: "轻快响应 · 适合简单问答与代码补全",
    shape:
      '<g transform="translate(3.8 0)">' +
      '<ellipse cx="8.2" cy="17.2" rx="3.5" ry="2.4" transform="rotate(-22 8.2 17.2)" fill="currentColor" stroke="none"/>' +
      '<path d="M11.3 16.6V4.2" fill="none" stroke="currentColor" stroke-width="1.8"/>' +
      '</g>',
  },
  medium: {
    name: "八分音符",
    tier: "medium",
    zh: "中",
    moon: "半月",
    phase: "half",
    desc: "适度推理 · 兼顾速度与逻辑分析",
    shape:
      '<g transform="translate(1.8 0)">' +
      '<ellipse cx="7.8" cy="17.4" rx="3.5" ry="2.4" transform="rotate(-22 7.8 17.4)" fill="currentColor" stroke="none"/>' +
      '<path d="M10.9 16.8V3.6" fill="none" stroke="currentColor" stroke-width="1.8"/>' +
      '<path d="M10.9 3.6C14.4 4.9 16.5 7.4 15.9 11.8C15.2 9.4 13.4 7.9 10.9 7.1Z" fill="currentColor" stroke="none"/>' +
      '</g>',
  },
  high: {
    name: "十六分音符",
    tier: "high",
    zh: "高",
    moon: "盈月",
    phase: "gibbous",
    desc: "深度思考 · 适合复杂重构与问题排查",
    shape:
      '<g transform="translate(2 0)">' +
      '<ellipse cx="7.6" cy="18" rx="3.4" ry="2.3" transform="rotate(-22 7.6 18)" fill="currentColor" stroke="none"/>' +
      '<path d="M10.7 17.4V2.8" fill="none" stroke="currentColor" stroke-width="1.75"/>' +
      '<path d="M10.7 2.8C13.9 4 15.8 6.1 15.3 9.8C14.7 7.9 13.2 6.6 10.7 5.9Z" fill="currentColor" stroke="none"/>' +
      '<path d="M10.7 7.2C13.6 8.3 15.3 10.2 14.8 13.6C14.2 11.9 12.8 10.7 10.7 10.2Z" fill="currentColor" stroke="none"/>' +
      '</g>',
  },
  max: {
    name: "和弦",
    tier: "max",
    zh: "Max",
    moon: "满月",
    phase: "full",
    desc: "极限推理 · 适合高难度架构与算法设计",
    shape:
      '<g transform="translate(2.2 -0.1)">' +
      '<ellipse cx="7.4" cy="19.8" rx="3" ry="1.7" transform="rotate(-20 7.4 19.8)" fill="currentColor" stroke="none"/>' +
      '<ellipse cx="7.4" cy="14.4" rx="3" ry="1.7" transform="rotate(-20 7.4 14.4)" fill="currentColor" stroke="none"/>' +
      '<ellipse cx="7.4" cy="9" rx="3" ry="1.7" transform="rotate(-20 7.4 9)" fill="currentColor" stroke="none"/>' +
      '<path d="M10.1 19.4V1.8" fill="none" stroke="currentColor" stroke-width="1.7"/>' +
      '<path d="M10.1 1.8C13.5 3 15.4 5.4 14.9 9.2C14.2 7 12.6 5.6 10.1 4.8Z" fill="currentColor" stroke="none"/>' +
      '</g>',
  },
};

export function mountKimiStaffEffort(host, { onEffort }) {
  const steps = Object.entries(KIMI_SHAPES).map(([value, step]) => ({ value, ...step }));
  host.classList.remove("is-hypernova", "is-persistent", "is-peak", "is-ultra", "is-hypernova-entering", "is-hypernova-exiting", "is-persistent-entering", "is-persistent-exiting");
  host.classList.add("aureole-effort", "is-kimi-staff");
  host.innerHTML = `
    <div class="aureole-effort-head"><span>思考强度</span><span data-orbit-label></span></div>
    <div class="kimi-staff" role="radiogroup" aria-label="Kimi 五线谱思考强度">
      <svg class="kimi-staff-lines" viewBox="0 0 260 44" preserveAspectRatio="none" aria-hidden="true">
        <line x1="0" y1="6" x2="260" y2="6"/>
        <line x1="0" y1="14" x2="260" y2="14"/>
        <line x1="0" y1="22" x2="260" y2="22"/>
        <line x1="0" y1="30" x2="260" y2="30"/>
        <line x1="0" y1="38" x2="260" y2="38"/>
        <line class="kimi-staff-bar" x1="256" y1="6" x2="256" y2="38"/>
        <line class="kimi-staff-bar is-end" x1="259" y1="6" x2="259" y2="38"/>
      </svg>
      <div class="kimi-staff-progress" aria-hidden="true">
        <i><svg class="kimi-staff-melody" viewBox="0 0 400 44" preserveAspectRatio="xMinYMid slice"><g class="kimi-melody-notes"></g></svg></i>
      </div>
      <span class="kimi-staff-clef" aria-hidden="true">${gcClefMarkup}</span>
      <div class="kimi-staff-stops">
        ${steps.map((step, idx) => `<button type="button" role="radio" aria-checked="false" data-orbit-index="${idx}" data-staff-tier="${step.tier}" class="kimi-staff-note"><i class="kimi-staff-dot"></i><span class="kimi-note-passed" aria-hidden="true">${svg(step.shape)}</span><span class="kimi-note-glyph">${svg(step.shape)}</span></button>`).join("")}
      </div>
      <div class="kimi-staff-labels" aria-hidden="true">
        ${steps.map(step => `<span data-staff-label>${step.zh}</span>`).join("")}
      </div>
    </div>
    <div class="aureole-effort-detail">
      <span data-orbit-hint></span>
    </div>`;

  const staff = host.querySelector(".kimi-staff");
  const buttons = [...host.querySelectorAll("[data-orbit-index]")];
  const labelEls = [...host.querySelectorAll("[data-staff-label]")];
  const label = host.querySelector("[data-orbit-label]");
  const hint = host.querySelector("[data-orbit-hint]");
  let state = { levels: [], effort: null };

  const visibleIndices = (levels) => steps.map((s, i) => (levels.includes(s.value) ? i : -1)).filter(i => i >= 0);

  const melodySvg = host.querySelector(".kimi-staff-melody");
  const melodyGroup = host.querySelector(".kimi-melody-notes");
  const MELODY_QUARTERS = [30, 26, 22, 34, 26, 30, 18, 26, 22, 30];
  const MELODY_PAIRS = [[30, 26], [26, 22], [34, 30], [22, 26], [30, 34], [26, 30]];
  let melodyKey = "";
  let melodyBeat = 0;
  let melodyQuarter = 0;
  let melodyPair = 0;

  const melodyNoteMarkup = (x, y) => {
    const sx = (x + 2.55).toFixed(2);
    const tipY = Math.max(7, y - 13).toFixed(2);
    return `<ellipse cx="${x.toFixed(2)}" cy="${y}" rx="2.8" ry="1.95" transform="rotate(-20 ${x.toFixed(2)} ${y})" stroke="none"/>` +
      `<path d="M${sx} ${y - 0.4}V${tipY}" fill="none" stroke-width="1.3"/>`;
  };

  const renderMelody = (m) => {
    if (!m || !m.centers) return;
    const vis = visibleIndices(state.levels).filter(i => m.centers.has(i));
    const key = m.width.toFixed(1) + "|" + vis.map(i => m.centers.get(i).toFixed(1)).join(",");
    if (key === melodyKey) return;
    melodyKey = key;
    melodySvg.setAttribute("viewBox", `0 0 ${Math.max(1, m.width.toFixed(2))} 44`);
    melodyBeat = 0;
    melodyQuarter = 0;
    melodyPair = 0;
    const html = [];
    let prev = 30;
    for (const idx of vis) {
      const cx = m.centers.get(idx);
      const a = prev, b = cx - 18;
      const L = b - a;
      if (L >= 18) {
        const beats = Math.max(1, Math.min(12, Math.floor(L / 21)));
        const step = L / beats;
        for (let k = 0; k < beats; k++) {
          const bx = a + (k + 0.5) * step;
          const beatIdx = melodyBeat++;
          const gClass = ["a", "b", "c", "d"][beatIdx % 4];
          if (beatIdx % 2 === 1 || step < 21) {
            html.push(`<g class="kimi-melody-g ${gClass}">${melodyNoteMarkup(bx, MELODY_QUARTERS[melodyQuarter++ % MELODY_QUARTERS.length])}</g>`);
          } else {
            const [y1, y2] = MELODY_PAIRS[melodyPair++ % MELODY_PAIRS.length];
            const x1 = bx - 5.8, x2 = bx + 5.8;
            const sx1 = (x1 + 2.55).toFixed(2), sx2 = (x2 + 2.55).toFixed(2);
            const beamY = Math.max(7, Math.min(y1, y2) - 13).toFixed(2);
            const stems = `<path d="M${sx1} ${y1 - 0.4}V${beamY}M${sx2} ${y2 - 0.4}V${beamY}" fill="none" stroke-width="1.3"/>` +
              `<path d="M${sx1} ${beamY}L${sx2} ${beamY}" fill="none" stroke-width="2.4"/>`;
            html.push(
              `<g class="kimi-melody-g ${gClass}">` +
              `<ellipse cx="${x1.toFixed(2)}" cy="${y1}" rx="2.8" ry="1.95" transform="rotate(-20 ${x1.toFixed(2)} ${y1})" stroke="none"/>` +
              `<ellipse cx="${x2.toFixed(2)}" cy="${y2}" rx="2.8" ry="1.95" transform="rotate(-20 ${x2.toFixed(2)} ${y2})" stroke="none"/>` +
              stems + `</g>`
            );
          }
        }
      }
      prev = cx + 18;
    }
    melodyGroup.innerHTML = html.join("");
  };

  let lastMetrics = null;
  const measureLayout = () => {
    const sr = staff.getBoundingClientRect();
    if (!sr.width) return null;
    const centers = new Map();
    buttons.forEach((btn, idx) => {
      if (btn.hidden) return;
      const r = btn.getBoundingClientRect();
      centers.set(idx, r.left + r.width / 2 - sr.left);
    });
    lastMetrics = { left: sr.left, width: sr.width, centers };
    return lastMetrics;
  };

  const updateProgress = (layout = null) => {
    const { levels, effort } = state;
    const m = layout || measureLayout() || (lastMetrics && visibleIndices(levels).every(i => lastMetrics.centers.has(i)) ? lastMetrics : null);
    renderMelody(m);
    const saved = steps.findIndex(s => s.value === effort && levels.includes(effort));
    if (saved < 0) {
      staff.style.setProperty("--staff-progress", "0%");
      return;
    }
    if (!m || !m.centers.has(saved)) return;
    const pct = (m.centers.get(saved) / m.width) * 100;
    staff.style.setProperty("--staff-progress", `${pct.toFixed(2)}%`);
  };

  if (typeof ResizeObserver !== "undefined") {
    host._kimiStaffRO?.disconnect();
    const ro = new ResizeObserver(() => updateProgress());
    ro.observe(staff);
    host._kimiStaffRO = ro;
  }

  const renderState = (previewIdx = null, layout = null, dragX = null) => {
    const { levels, effort } = state;
    const visible = visibleIndices(levels);
    const saved = steps.findIndex(s => s.value === effort && levels.includes(effort));
    const selected = previewIdx !== null ? previewIdx : saved;
    const displayEffort = previewIdx !== null ? steps[previewIdx].value : effort;
    const meta = steps.find(s => s.value === displayEffort) || null;
    host.classList.toggle("is-max", displayEffort === "max");
    staff.hidden = !visible.length;
    staff.classList.toggle("is-follow-default", !effort);

    buttons.forEach((btn, idx) => {
      const supported = levels.includes(steps[idx].value);
      const active = selected === idx;
      const checked = saved === idx;
      const selPos = visible.indexOf(selected);
      const pos = visible.indexOf(idx);
      let passed = false;
      if (supported && !active) {
        if (layout && dragX !== null && layout.centers.has(idx) && layout.centers.has(selected)) {
          passed = layout.centers.get(idx) < dragX - 8;
        } else {
          passed = selPos >= 0 && pos >= 0 && pos < selPos;
        }
      }
      btn.hidden = !supported;
      btn.disabled = !supported;
      btn.setAttribute("aria-checked", String(checked));
      btn.classList.toggle("is-selected", active);
      btn.classList.toggle("is-passed", passed);
      if (active && layout && dragX !== null && layout.centers.has(idx)) {
        btn.style.setProperty("--thumb-shift", `${(dragX - layout.centers.get(idx)).toFixed(2)}px`);
      } else {
        btn.style.removeProperty("--thumb-shift");
      }
      const step = steps[idx];
      const desc = `${step.name} · ${step.moon} · ${LABELS[step.value] || step.value}`;
      btn.setAttribute("aria-label", desc);
      btn.title = desc;
      btn.tabIndex = !btn.disabled && (checked || (saved < 0 && visible[0] === idx)) ? 0 : -1;
      if (labelEls[idx]) {
        labelEls[idx].hidden = !supported;
        labelEls[idx].classList.toggle("is-active", active);
      }
    });

    if (meta) {
      label.textContent = meta.zh;
      label.dataset.phase = meta.phase;
      label.title = `${meta.moon} · ${LABELS[meta.value] || meta.value}`;
    } else {
      label.textContent = LABELS[displayEffort] || displayEffort || "默认";
      label.dataset.phase = "default";
      label.title = "模型默认档位";
    }
    hint.textContent = !levels.length
      ? "模型未声明可选档位"
      : meta
        ? meta.desc
        : "当前跟随模型默认档位 · 点击音符指定强度";
    updateProgress(layout);
  };

  const choose = (idx) => {
    if (buttons[idx]?.disabled) return;
    const value = steps[idx].value;
    if (state.levels.includes(value) && value !== state.effort) onEffort(value);
  };

  const resolveFromCenters = (clientX, layout, centers) => {
    const first = centers[0];
    const last = centers[centers.length - 1];
    const x = Math.max(first.cx, Math.min(last.cx, clientX - layout.left));
    let best = first.idx, dist = Infinity;
    centers.forEach((c) => {
      const d = Math.abs(x - c.cx);
      if (d < dist) { best = c.idx; dist = d; }
    });
    const pct = Math.max(0, Math.min(100, (x / layout.width) * 100));
    return { idx: best, x, w: layout.width, pct };
  };

  const measureDragLayout = () => {
    const m = measureLayout();
    if (!m) return null;
    const centers = visibleIndices(state.levels)
      .filter(i => m.centers.has(i))
      .map(i => ({ idx: i, cx: m.centers.get(i) }));
    return centers.length ? { ...m, list: centers } : null;
  };

  let drag = null;
  staff.addEventListener("pointerdown", e => {
    if (!e.isPrimary || e.button !== 0 || !visibleIndices(state.levels).length) return;
    const start = e.target.closest("[data-orbit-index]");
    const layout = measureDragLayout();
    if (!layout) return;
    const hit = resolveFromCenters(e.clientX, layout, layout.list);
    drag = {
      id: e.pointerId,
      startX: e.clientX,
      initial: start && !buttons[Number(start.dataset.orbitIndex)]?.disabled
        ? Number(start.dataset.orbitIndex)
        : hit.idx,
      moved: false,
      layout,
      lastIdx: -1,
    };
    staff.setPointerCapture(e.pointerId);
  });
  staff.addEventListener("pointermove", e => {
    if (drag?.id !== e.pointerId) return;
    if (!drag.moved && Math.abs(e.clientX - drag.startX) < 3) return;
    drag.moved = true;
    staff.classList.add("is-scrubbing");
    const hit = resolveFromCenters(e.clientX, drag.layout, drag.layout.list);
    staff.style.setProperty("--staff-preview", `${hit.pct.toFixed(2)}%`);
    if (drag.lastIdx !== hit.idx) {
      drag.lastIdx = hit.idx;
      renderState(hit.idx, drag.layout, hit.x);
    } else {
      const selCx = drag.layout.centers.get(hit.idx);
      buttons[hit.idx]?.style.setProperty("--thumb-shift", `${(hit.x - selCx).toFixed(2)}px`);
      drag.layout.list.forEach(c => {
        buttons[c.idx]?.classList.toggle("is-passed", c.idx !== hit.idx && c.cx < hit.x - 8);
      });
    }
  });
  const finish = () => {
    const cur = drag;
    drag = null;
    staff.classList.remove("is-scrubbing");
    staff.style.removeProperty("--staff-preview");
    buttons.forEach(b => b.style.removeProperty("--thumb-shift"));
    if (cur && staff.hasPointerCapture(cur.id)) staff.releasePointerCapture(cur.id);
  };
  staff.addEventListener("pointerup", e => {
    if (drag?.id !== e.pointerId) return;
    const next = drag.moved ? resolveFromCenters(e.clientX, drag.layout, drag.layout.list).idx : drag.initial;
    finish();
    if (next >= 0 && !buttons[next]?.disabled) {
      const value = steps[next].value;
      if (state.levels.includes(value) && value !== state.effort) {
        state = { ...state, effort: value };
        renderState();
        onEffort(value);
        return;
      }
    }
    renderState();
  });
  staff.addEventListener("pointercancel", e => { if (drag?.id === e.pointerId) { finish(); renderState(); } });
  staff.addEventListener("lostpointercapture", e => { if (drag?.id === e.pointerId) { finish(); renderState(); } });
  staff.addEventListener("click", e => {
    if (e.detail !== 0) return;
    const btn = e.target.closest("[data-orbit-index]");
    if (btn) choose(Number(btn.dataset.orbitIndex));
  });
  staff.addEventListener("keydown", e => {
    if (!["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End"].includes(e.key)) return;
    e.preventDefault(); e.stopPropagation();
    const available = buttons.map((b, i) => (b.disabled || b.hidden ? -1 : i)).filter(i => i >= 0);
    if (!available.length) return;
    const at = available.indexOf(Number(e.target.closest("[data-orbit-index]")?.dataset.orbitIndex));
    const next = e.key === "Home" ? available[0] : e.key === "End" ? available.at(-1) :
      available[(at + (["ArrowRight", "ArrowDown"].includes(e.key) ? 1 : available.length - 1)) % available.length];
    choose(next);
    buttons[next]?.focus({ preventScroll: true });
  });
  return {
    paint(next) {
      state = { ...state, ...next };
      renderState();
    },
  };
}
