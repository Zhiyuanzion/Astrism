import { effortSvg as svg, EFFORT_LABELS as LABELS } from "astrism/scripts/views/aureole-effort.js";

const KIMI_SHAPES = {
  low: {
    name: "单音",
    tier: "low",
    shape:
      '<path d="M14.2 16.5V4.8l3.6 1.4" stroke-width="1.85"/>' +
      '<ellipse cx="10.6" cy="17.1" rx="3.6" ry="2.6" transform="rotate(-18 10.6 17.1)" fill="currentColor" stroke-width="1.1"/>',
  },
  medium: {
    name: "连音",
    tier: "high",
    shape:
      '<path d="M9.4 16.8V7.2l9.2-2.2v9.4" stroke-width="1.8"/>' +
      '<ellipse cx="6.8" cy="17.2" rx="2.8" ry="2" transform="rotate(-18 6.8 17.2)" fill="currentColor" stroke-width="1.1"/>' +
      '<ellipse cx="16" cy="14.9" rx="2.8" ry="2" transform="rotate(-18 16 14.9)" fill="currentColor" stroke-width="1.1"/>',
  },
  high: {
    name: "连音",
    tier: "high",
    shape:
      '<path d="M9.2 17V6.6l9.6-2.2v9.8" stroke-width="1.85"/>' +
      '<path d="M9.2 9.9l9.6-2.2" stroke-width="1.45"/>' +
      '<ellipse cx="6.6" cy="17.4" rx="2.8" ry="2.05" transform="rotate(-18 6.6 17.4)" fill="currentColor" stroke-width="1.1"/>' +
      '<ellipse cx="16.2" cy="14.9" rx="2.8" ry="2.05" transform="rotate(-18 16.2 14.9)" fill="currentColor" stroke-width="1.1"/>',
  },
  max: {
    name: "G 谱号",
    tier: "max",
    // Official Wikimedia GClef.svg path (15.186 x 40.768), boldened to match UI note weight
    shape:
      '<g transform="translate(7.6 1.1) scale(0.535)"><path fill="currentColor" stroke="currentColor" stroke-width="1.35" stroke-linejoin="round" stroke-linecap="round" d="m12.049 3.5296c0.305 3.1263-2.019 5.6563-4.0772 7.7014-0.9349 0.897-0.155 0.148-0.6437 0.594-0.1022-0.479-0.2986-1.731-0.2802-2.11 0.1304-2.6939 2.3198-6.5875 4.2381-8.0236 0.309 0.5767 0.563 0.6231 0.763 1.8382zm0.651 16.142c-1.232-0.906-2.85-1.144-4.3336-0.885-0.1913-1.255-0.3827-2.51-0.574-3.764 2.3506-2.329 4.9066-5.0322 5.0406-8.5394 0.059-2.232-0.276-4.6714-1.678-6.4836-1.7004 0.12823-2.8995 2.156-3.8019 3.4165-1.4889 2.6705-1.1414 5.9169-0.57 8.7965-0.8094 0.952-1.9296 1.743-2.7274 2.734-2.3561 2.308-4.4085 5.43-4.0046 8.878 0.18332 3.334 2.5894 6.434 5.8702 7.227 1.2457 0.315 2.5639 0.346 3.8241 0.099 0.2199 2.25 1.0266 4.629 0.0925 6.813-0.7007 1.598-2.7875 3.004-4.3325 2.192-0.5994-0.316-0.1137-0.051-0.478-0.252 1.0698-0.257 1.9996-1.036 2.26-1.565 0.8378-1.464-0.3998-3.639-2.1554-3.358-2.262 0.046-3.1904 3.14-1.7356 4.685 1.3468 1.52 3.833 1.312 5.4301 0.318 1.8125-1.18 2.0395-3.544 1.8325-5.562-0.07-0.678-0.403-2.67-0.444-3.387 0.697-0.249 0.209-0.059 1.193-0.449 2.66-1.053 4.357-4.259 3.594-7.122-0.318-1.469-1.044-2.914-2.302-3.792zm0.561 5.757c0.214 1.991-1.053 4.321-3.079 4.96-0.136-0.795-0.172-1.011-0.2626-1.475-0.4822-2.46-0.744-4.987-1.116-7.481 1.6246-0.168 3.4576 0.543 4.0226 2.184 0.244 0.577 0.343 1.197 0.435 1.812zm-5.1486 5.196c-2.5441 0.141-4.9995-1.595-5.6343-4.081-0.749-2.153-0.5283-4.63 0.8207-6.504 1.1151-1.702 2.6065-3.105 4.0286-4.543 0.183 1.127 0.366 2.254 0.549 3.382-2.9906 0.782-5.0046 4.725-3.215 7.451 0.5324 0.764 1.9765 2.223 2.7655 1.634-1.102-0.683-2.0033-1.859-1.8095-3.227-0.0821-1.282 1.3699-2.911 2.6513-3.198 0.4384 2.869 0.9413 6.073 1.3797 8.943-0.5054 0.1-1.0211 0.143-1.536 0.143z"/></g>',
  },
};

export function mountKimiStaffEffort(host, { onEffort }) {
  const steps = Object.entries(KIMI_SHAPES).map(([value, step]) => ({value, ...step}));
  host.classList.add("aureole-effort", "is-kimi-staff");
  host.innerHTML = `
    <div class="aureole-effort-head"><span>思考强度</span><span data-orbit-label></span></div>
    <div class="kimi-staff" role="radiogroup" aria-label="Kimi 五线谱思考强度">
      <svg class="kimi-staff-lines" viewBox="0 0 260 44" preserveAspectRatio="none" aria-hidden="true">
        <line x1="2" y1="6" x2="258" y2="6"/>
        <line x1="2" y1="14" x2="258" y2="14"/>
        <line x1="2" y1="22" x2="258" y2="22"/>
        <line x1="2" y1="30" x2="258" y2="30"/>
        <line x1="2" y1="38" x2="258" y2="38"/>
        <line class="kimi-staff-bar" x1="2" y1="6" x2="2" y2="38"/>
        <line class="kimi-staff-bar" x1="254" y1="6" x2="254" y2="38"/>
        <line class="kimi-staff-bar is-end" x1="258" y1="6" x2="258" y2="38"/>
      </svg>
      <div class="kimi-staff-progress" aria-hidden="true">
        <i>
          <svg class="kimi-staff-melody" viewBox="0 0 420 44" preserveAspectRatio="xMinYMid slice">
            <g fill="currentColor" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round">
              <g class="kimi-melody-g a">
                <ellipse cx="18" cy="30" rx="2.9" ry="2" transform="rotate(-18 18 30)" stroke="none"/>
                <path d="M20.5 29.5V15" fill="none" stroke-width="1.35"/>
                <ellipse cx="164" cy="25" rx="2.9" ry="2" transform="rotate(-18 164 25)" stroke="none"/>
                <path d="M166.5 24.5V11" fill="none" stroke-width="1.35"/>
                <ellipse cx="312" cy="28" rx="2.9" ry="2" transform="rotate(-18 312 28)" stroke="none"/>
                <path d="M314.5 27.5V13.5l4.2 1.5" fill="none" stroke-width="1.35"/>
              </g>
              <g class="kimi-melody-g b">
                <ellipse cx="44" cy="26" rx="2.8" ry="1.95" transform="rotate(-18 44 26)" stroke="none"/>
                <ellipse cx="60" cy="22" rx="2.8" ry="1.95" transform="rotate(-18 60 22)" stroke="none"/>
                <path d="M46.4 25.5V12.5l16-3.2v12.2" fill="none" stroke-width="1.35"/>
                <ellipse cx="192" cy="21" rx="2.8" ry="1.95" transform="rotate(-18 192 21)" stroke="none"/>
                <ellipse cx="208" cy="17" rx="2.8" ry="1.95" transform="rotate(-18 208 17)" stroke="none"/>
                <path d="M194.4 20.5V8l16-3.2v11.8" fill="none" stroke-width="1.35"/>
                <ellipse cx="340" cy="23" rx="2.8" ry="1.95" transform="rotate(-18 340 23)" stroke="none"/>
                <ellipse cx="356" cy="19" rx="2.8" ry="1.95" transform="rotate(-18 356 19)" stroke="none"/>
                <path d="M342.4 22.5V10l16-3.2v11.8" fill="none" stroke-width="1.35"/>
              </g>
              <g class="kimi-melody-g c">
                <ellipse cx="88" cy="28" rx="2.9" ry="2" transform="rotate(-18 88 28)" stroke="none"/>
                <path d="M90.5 27.5V13.5l4.2 1.6" fill="none" stroke-width="1.35"/>
                <ellipse cx="236" cy="24" rx="2.9" ry="2" transform="rotate(-18 236 24)" stroke="none"/>
                <path d="M238.5 23.5V10l4.3 1.5" fill="none" stroke-width="1.35"/>
                <ellipse cx="384" cy="20" rx="2.9" ry="2" transform="rotate(-18 384 20)" stroke="none"/>
                <path d="M386.5 19.5V7" fill="none" stroke-width="1.35"/>
              </g>
              <g class="kimi-melody-g d">
                <ellipse cx="118" cy="23" rx="2.8" ry="1.95" transform="rotate(-18 118 23)" stroke="none"/>
                <ellipse cx="134" cy="19" rx="2.8" ry="1.95" transform="rotate(-18 134 19)" stroke="none"/>
                <path d="M120.4 22.5V10l16-3.2v11.8" fill="none" stroke-width="1.35"/>
                <path d="M120.4 13l16-3.2" fill="none" stroke-width="1.1" opacity=".7"/>
                <ellipse cx="266" cy="26" rx="2.8" ry="1.95" transform="rotate(-18 266 26)" stroke="none"/>
                <ellipse cx="282" cy="22" rx="2.8" ry="1.95" transform="rotate(-18 282 22)" stroke="none"/>
                <path d="M268.4 25.5V12.5l16-3.2v12.2" fill="none" stroke-width="1.35"/>
                <path d="M268.4 15.5l16-3.2" fill="none" stroke-width="1.1" opacity=".7"/>
              </g>
            </g>
          </svg>
        </i>
      </div>
      <div class="kimi-staff-stops">
        ${steps.map((step, idx) => `<button type="button" role="radio" aria-checked="false" data-orbit-index="${idx}" data-staff-tier="${step.tier}" class="kimi-staff-note"><i class="kimi-staff-dot"></i><span class="kimi-note-glyph">${svg(step.shape)}</span></button>`).join("")}
      </div>
    </div>
    <div class="aureole-effort-detail">
      <span data-orbit-hint></span>
      <button type="button" data-orbit-default class="btn btn-sm" hidden>跟随模型</button>
    </div>`;

  const staff = host.querySelector(".kimi-staff");
  const buttons = [...host.querySelectorAll("[data-orbit-index]")];
  const label = host.querySelector("[data-orbit-label]");
  const hint = host.querySelector("[data-orbit-hint]");
  const defaultBtn = host.querySelector("[data-orbit-default]");
  let state = { levels: [], effort: null, showDefault: false };

  const visibleIndices = (levels) => steps.map((s, i) => (levels.includes(s.value) ? i : -1)).filter(i => i >= 0);
  const progressFor = (idx, visible) => {
    const pos = visible.indexOf(idx);
    if (pos < 0 || !visible.length) return "0%";
    if (visible.length === 1) return "100%";
    const pct = (pos / (visible.length - 1)) * 100;
    return `${pct.toFixed(1)}%`;
  };
  const centerForPos = (pos, count, width) => {
    if (count <= 1) return width / 2;
    return 15 + (pos / (count - 1)) * (width - 30);
  };

  const renderState = (previewIdx = null, dragX = null, trackW = 0) => {
    const { levels, effort } = state;
    const visible = visibleIndices(levels);
    const saved = steps.findIndex(s => s.value === effort && levels.includes(effort));
    const selected = previewIdx !== null ? previewIdx : saved;
    const selectedPos = visible.indexOf(selected);
    const displayEffort = previewIdx !== null ? steps[previewIdx].value : effort;
    host.classList.toggle("is-max", displayEffort === "max");
    staff.hidden = !visible.length;
    staff.style.setProperty("--staff-progress", progressFor(saved, visible));
    buttons.forEach((btn, idx) => {
      const supported = levels.includes(steps[idx].value);
      const active = selected === idx;
      const checked = saved === idx;
      const pos = visible.indexOf(idx);
      let passed = false;
      if (supported) {
        if (dragX !== null && trackW > 0) {
          passed = centerForPos(pos, visible.length, trackW) < dragX - 8;
        } else {
          passed = selectedPos >= 0 && pos >= 0 && pos < selectedPos;
        }
      }
      btn.hidden = !supported;
      btn.disabled = !supported;
      btn.setAttribute("aria-checked", String(checked));
      btn.classList.toggle("is-selected", active);
      btn.classList.toggle("is-passed", passed);
      if (active && dragX !== null && trackW > 0) {
        const selCx = centerForPos(pos, visible.length, trackW);
        btn.style.setProperty("--thumb-shift", `${(dragX - selCx).toFixed(2)}px`);
      } else {
        btn.style.removeProperty("--thumb-shift");
      }
      const desc = `${steps[idx].name} · ${LABELS[steps[idx].value] || steps[idx].value}`;
      btn.setAttribute("aria-label", desc);
      btn.title = desc;
      btn.tabIndex = !btn.disabled && (checked || (saved < 0 && visible[0] === idx)) ? 0 : -1;
    });
    if (defaultBtn) {
      defaultBtn.hidden = !state.showDefault;
      defaultBtn.setAttribute("aria-pressed", String(!effort));
    }
    label.textContent = LABELS[displayEffort] || displayEffort || "模型默认";
    hint.textContent = !levels.length ? "模型未声明可选档位" : "点击或拖动五线谱音符切换思考强度";
  };

  const choose = (idx) => {
    if (buttons[idx]?.disabled) return;
    const value = steps[idx].value;
    if (state.levels.includes(value) && value !== state.effort) onEffort(value);
  };

  let drag = null;
  const resolvePointer = (clientX, rect = null) => {
    const visible = visibleIndices(state.levels);
    const r = rect || staff.getBoundingClientRect();
    const w = Math.max(30, r.width);
    const x = Math.max(15, Math.min(w - 15, clientX - r.left));
    let best = visible[0] ?? -1, dist = Infinity;
    visible.forEach((stepIdx, pos) => {
      const d = Math.abs(x - centerForPos(pos, visible.length, w));
      if (d < dist) { best = stepIdx; dist = d; }
    });
    const pct = ((x - 15) / Math.max(1, w - 30)) * 100;
    return { idx: best, x, w, pct, visible };
  };
  staff.addEventListener("pointerdown", e => {
    if (!e.isPrimary || e.button !== 0 || !visibleIndices(state.levels).length) return;
    const start = e.target.closest("[data-orbit-index]");
    const rect = staff.getBoundingClientRect();
    const hit = resolvePointer(e.clientX, rect);
    if (hit.idx < 0) return;
    drag = { id: e.pointerId, startX: e.clientX, initial: start ? Number(start.dataset.orbitIndex) : hit.idx, moved: false, rect, lastIdx: -1 };
    staff.setPointerCapture(e.pointerId);
  });
  staff.addEventListener("pointermove", e => {
    if (drag?.id !== e.pointerId) return;
    if (!drag.moved && Math.abs(e.clientX - drag.startX) < 3) return;
    drag.moved = true;
    staff.classList.add("is-scrubbing");
    const hit = resolvePointer(e.clientX, drag.rect);
    if (hit.idx < 0) return;
    staff.style.setProperty("--staff-preview", `${hit.pct.toFixed(2)}%`);
    if (drag.lastIdx !== hit.idx) {
      drag.lastIdx = hit.idx;
      renderState(hit.idx, hit.x, hit.w);
    } else {
      const pos = hit.visible.indexOf(hit.idx);
      const selCx = centerForPos(pos, hit.visible.length, hit.w);
      buttons[hit.idx]?.style.setProperty("--thumb-shift", `${(hit.x - selCx).toFixed(2)}px`);
      hit.visible.forEach((stepIdx, p) => {
        buttons[stepIdx]?.classList.toggle("is-passed", centerForPos(p, hit.visible.length, hit.w) < hit.x - 8);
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
    const next = drag.moved ? resolvePointer(e.clientX).idx : drag.initial;
    finish();
    renderState();
    if (next >= 0) choose(next);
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
  defaultBtn?.addEventListener("click", () => { if (state.showDefault && state.effort) onEffort(null); });
  return {
    paint(next) {
      state = { ...state, ...next };
      renderState();
    },
  };
}
