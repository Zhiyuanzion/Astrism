// Shared discrete orbit; provider capabilities, not the artwork, determine
// which exact wire values can be selected.
const STEPS = [
  {
    name: "小行星",
    value: "low",
    shape:
      '<path d="M5.5 9.2 8.8 4.6a2 2 0 0 1 1.8-.8l5 .5a2 2 0 0 1 1.6 1l2.1 3.9a2 2 0 0 1 .1 1.9l-1.8 4.6a2 2 0 0 1-1.4 1.2l-5 1.2a2 2 0 0 1-1.9-.5L5.8 14.8a2 2 0 0 1-.6-1.7l.3-3.9Z" fill="currentColor" fill-opacity=".14"/>' +
      '<circle cx="9.8" cy="10.2" r="2.1" fill="currentColor" fill-opacity=".22" stroke-width="1.35"/>' +
      '<circle cx="14.9" cy="14" r="1.4" fill="currentColor" fill-opacity=".16" stroke-width="1.25"/>' +
      '<circle cx="14.4" cy="8.2" r=".8" fill="currentColor" stroke="none"/>',
  },
  {
    name: "月亮",
    value: "medium",
    shape:
      '<path d="M19.2 14.5A7.5 7.5 0 0 1 9.5 4.8a7.8 7.8 0 1 0 9.7 9.7Z" fill="currentColor" fill-opacity=".2"/>' +
      '<path d="M16.9 5.1Q17.3 6.6 18.8 7Q17.3 7.4 16.9 8.9Q16.5 7.4 15 7Q16.5 6.6 16.9 5.1Z" fill="currentColor" stroke="none"/>',
  },
  {
    name: "地球",
    value: "high",
    shape:
      '<circle cx="12" cy="12" r="8.8" fill="currentColor" fill-opacity=".14" stroke-width="1.35"/>' +
      '<path d="M5.6 8.6c1.2-.8 2.6-.7 3.4.3.7.8.2 1.9-.3 2.7-.5.8-.2 1.6.5 2.2.8.7.6 2-.3 2.8-.6.6-1.5.7-2.2.2-1.7-1.4-2.5-3.6-2.3-5.8.1-.9.5-1.8 1.2-2.4Z" fill="currentColor" fill-opacity=".76" stroke="none"/>' +
      '<path d="M13.2 4.3c1.8.3 3.5 1.2 4.7 2.6.8.9.7 2.2-.2 2.9-.8.7-2 .7-2.8 1.4-.6.5-.5 1.4-.9 2-.5.8-1.6 1-2.2.3-.7-.7-.4-1.8-.3-2.7.1-.9-.7-1.6-.6-2.5.1-1.3.9-2.8 1.6-3.7.2-.2.4-.3.7-.3Z" fill="currentColor" fill-opacity=".76" stroke="none"/>' +
      '<path d="M15.4 14.5c1.1-.4 2.4.1 2.8 1.2.4 1.1-.2 2.3-1.2 2.9-.8.5-1.9.3-2.3-.5-.4-.9-.3-2.3.2-3.1.1-.2.3-.4.5-.5Z" fill="currentColor" fill-opacity=".72" stroke="none"/>',
  },
  {
    name: "太阳",
    value: "xhigh",
    shape:
      '<circle cx="12" cy="12" r="4.4" fill="currentColor" fill-opacity=".24"/>' +
      '<path d="M12 2.2v2.8M12 19v2.8M2.2 12H5M19 12h2.8"/>' +
      '<path d="m5.2 5.2 2 2m9.6 9.6 2 2m0-13.6-2 2m-9.6 9.6-2 2" stroke-width="1.4"/>',
  },
  {
    name: "银河",
    value: "max",
    shape:
      '<g transform="rotate(-24 12 12)">' +
      '<path d="M12 12c-3.1-1.5-2.6-5.2 1.2-6.3 3.4-1 6.7.6 7.8 3.6" stroke-width="1.5"/>' +
      '<path d="M12 12c3.1 1.5 2.6 5.2-1.2 6.3-3.4 1-6.7-.6-7.8-3.6" stroke-width="1.5"/>' +
      '<path d="M4.2 10.6c.8-3.8 4.4-6.4 9-6.4m6.6 9.2c-.8 3.8-4.4 6.4-9 6.4" stroke-width="1.1" opacity=".52"/>' +
      "</g>" +
      '<path d="M12 8.4Q12.6 11.4 15.6 12Q12.6 12.6 12 15.6Q11.4 12.6 8.4 12Q11.4 11.4 12 8.4Z" fill="currentColor" stroke="none"/>' +
      '<circle cx="4.7" cy="5.5" r=".9" fill="currentColor" stroke="none" opacity=".8"/>' +
      '<circle cx="19.3" cy="18.5" r=".8" fill="currentColor" stroke="none" opacity=".7"/>',
  },
];
const CANONICAL = new Set(STEPS.map(step => step.value));
const extraLevels = levels => levels.filter(value => !CANONICAL.has(value) && !["off","none"].includes(value.toLowerCase()));
const LABELS = { minimal:"Minimal", low:"Low", medium:"Medium", high:"High", xhigh:"XHigh", max:"Max", none:"关闭", off:"关闭", ultra:"Ultra", persistent:"持续" };
const svg = (body, box = "0 0 24 24") => `<svg viewBox="${box}" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">${body}</svg>`;

let starUid = 0;
function starFour() {
  const id = `aster-sf-${++starUid}`;
  return svg(
    `<defs><linearGradient id="${id}" x1="15%" y1="10%" x2="85%" y2="90%"><stop offset="0%" stop-color="var(--star-dormant-hi)"/><stop offset="100%" stop-color="var(--star-dormant-lo)"/></linearGradient></defs>` +
    `<path d="M12 2.4Q13.4 10.6 21.6 12Q13.4 13.4 12 21.6Q10.6 13.4 2.4 12Q10.6 10.6 12 2.4Z" fill="url(#${id})" stroke="none"/>`
  );
}
function starEight() {
  const id = `aster-se-${++starUid}`;
  return svg(
    `<defs><radialGradient id="${id}" cx="50%" cy="50%" r="52%"><stop offset="0%" stop-color="var(--star-hi)"/><stop offset="32%" stop-color="var(--star-mid)"/><stop offset="100%" stop-color="var(--star-lo)"/></radialGradient></defs>` +
    `<path d="M18 15.5 29.2 6.8 20.5 18 29.2 29.2 18 20.5 6.8 29.2 15.5 18 6.8 6.8Z" fill="url(#${id})" fill-opacity=".92" stroke="none"/>` +
    `<path d="M18 1.5Q19.7 16.3 34.5 18Q19.7 19.7 18 34.5Q16.3 19.7 1.5 18Q16.3 16.3 18 1.5Z" fill="url(#${id})" stroke="none"/>` +
    `<path d="M18 11.4Q18.8 17.2 24.6 18Q18.8 18.8 18 24.6Q17.2 18.8 11.4 18Q17.2 17.2 18 11.4Z" fill="#ffffff" fill-opacity=".92" stroke="none"/>`,
    "0 0 36 36"
  );
}

export function mountAureoleEffort(host, { onEffort, onHypernova, onSettings, ordinary = false }) {
  const extraFor = levels => ordinary ? levels.filter(value => !CANONICAL.has(value)) : extraLevels(levels);
  host.classList.add("aureole-effort");
  host.innerHTML = `
    <div class="aureole-effort-head"><span>思考强度</span><span data-orbit-label></span></div>
    <div class="aureole-orbit-row">
      <div class="aureole-orbit" role="radiogroup" aria-label="${ordinary ? "思考强度" : "Aureole 思考强度"}">
        <div class="aureole-orbit-track" aria-hidden="true"><i></i></div>
        ${STEPS.map((step, idx) => `<button type="button" role="radio" aria-checked="false" data-orbit-index="${idx}" class="aureole-orbit-stop"><i></i>${svg(step.shape)}</button>`).join("")}
      </div>
      ${ordinary ? "" : `<button type="button" role="switch" aria-checked="false" data-hypernova-toggle class="aureole-hypernova-toggle" aria-label="Hypernova"><span class="aureole-nova-four">${starFour()}</span><span class="aureole-nova-eight">${starEight()}</span></button>`}
    </div>
    <div class="aureole-effort-detail">
      <label data-extra-label hidden>模型专属档位 <select aria-label="模型专属思考强度" data-extra-effort></select></label>
      <span data-orbit-hint></span>
      ${ordinary ? `<button type="button" data-orbit-default class="btn btn-sm" hidden>跟随模型</button>` : `<button type="button" data-hypernova-settings class="btn btn-sm" hidden>路由设置</button>`}
    </div>`;
  const orbit = host.querySelector(".aureole-orbit");
  const track = host.querySelector(".aureole-orbit-track");
  const buttons = [...host.querySelectorAll("[data-orbit-index]")];
  const toggle = host.querySelector("[data-hypernova-toggle]");
  const extra = host.querySelector("[data-extra-effort]");
  const hint = host.querySelector("[data-orbit-hint]");
  const settings = host.querySelector("[data-hypernova-settings]");
  const label = host.querySelector("[data-orbit-label]");
  const defaultBtn = host.querySelector("[data-orbit-default]");
  let state = { levels: [], effort: null, hypernova: false, toggleDisabled: false };
  let lastLevels = "";
  let prevHypernova = null;
  let novaAnimTimer = 0;

  const visibleIndices = (levels) => STEPS.map((step, idx) => levels.includes(step.value) ? idx : -1).filter(idx => idx >= 0);
  const progressFor = (idx, visible) => {
    if (idx < 0 || !visible.length) return "0%";
    const pos = visible.indexOf(idx);
    if (pos < 0) return "0%";
    if (visible.length === 1) return "100%";
    if (pos === 0) return "20px";
    const r = pos / (visible.length - 1);
    return `calc(20px + ${r} * (100% - 20px))`;
  };
  const centerForPos = (pos, count, trackWidth) => {
    if (count <= 1) return trackWidth / 2;
    return 10 + (pos / (count - 1)) * (trackWidth - 20);
  };

  const triggerNovaTransition = (entering) => {
    clearTimeout(novaAnimTimer);
    host.classList.remove("is-hypernova-entering", "is-hypernova-exiting");
    void host.offsetWidth;
    host.classList.add(entering ? "is-hypernova-entering" : "is-hypernova-exiting");
    novaAnimTimer = setTimeout(() => {
      host.classList.remove("is-hypernova-entering", "is-hypernova-exiting");
    }, entering ? 680 : 480);
  };

  const renderState = (previewIdx = null, dragX = null, trackW = 0) => {
    const { levels, effort, hypernova, toggleDisabled } = state;
    const visible = visibleIndices(levels);
    const savedSelected = STEPS.findIndex(step => step.value === effort && levels.includes(effort));
    const selected = previewIdx !== null ? previewIdx : savedSelected;
    const selectedPos = visible.indexOf(selected);
    const displayEffort = previewIdx !== null ? STEPS[previewIdx].value : effort;
    if (prevHypernova !== null && prevHypernova !== hypernova) {
      triggerNovaTransition(hypernova);
    }
    prevHypernova = hypernova;
    host.classList.toggle("is-hypernova", hypernova);
    host.classList.toggle("is-max", displayEffort === "max" && selected === 4 && !hypernova);
    orbit.classList.toggle("is-single", visible.length === 1);
    if (ordinary) orbit.parentElement.hidden = !visible.length;
    orbit.style.setProperty("--orbit-progress", hypernova ? "100%" : progressFor(savedSelected, visible));
    buttons.forEach((button, idx) => {
      const supported = levels.includes(STEPS[idx].value);
      // The moving thumb is a visual preview only. The radio semantics
      // and tab stop describe the committed provider effort until pointerup.
      const active = selected === idx && !hypernova;
      const checked = savedSelected === idx && !hypernova;
      const pos = visible.indexOf(idx);
      let passed = false;
      if (!hypernova && supported) {
        if (dragX !== null && trackW > 0) {
          passed = centerForPos(pos, visible.length, trackW) < dragX - 6;
        } else {
          passed = selectedPos >= 0 && pos >= 0 && pos < selectedPos;
        }
      }
      button.hidden = !supported;
      button.disabled = hypernova || !supported;
      button.setAttribute("aria-checked", String(checked));
      button.classList.toggle("is-selected", active);
      button.classList.toggle("is-passed", passed);
      if (active && dragX !== null && trackW > 0) {
        const selCx = centerForPos(pos, visible.length, trackW);
        button.style.setProperty("--thumb-shift", `${(dragX - selCx).toFixed(2)}px`);
      } else {
        button.style.removeProperty("--thumb-shift");
      }
      const desc = STEPS[idx].name + " · " + (supported ? LABELS[STEPS[idx].value] : LABELS[STEPS[idx].value] + "（当前模型不支持）");
      button.setAttribute("aria-label", desc);
      button.title = desc;
      button.tabIndex = !button.disabled && (checked || (savedSelected < 0 && visible[0] === idx)) ? 0 : -1;
    });
    const additional = extraFor(levels);
    const exactSig = JSON.stringify(additional);
    if (exactSig !== lastLevels) {
      lastLevels = exactSig;
      const placeholder = new Option("选择档位", "");
      placeholder.disabled = true;
      extra.replaceChildren(placeholder, ...additional.map(value => new Option(LABELS[value] || value, value)));
    }
    host.querySelector("[data-extra-label]").hidden = !additional.length || hypernova;
    extra.disabled = hypernova || !additional.length;
    extra.value = additional.includes(effort) ? effort : "";
    if (toggle) {
      toggle.disabled = toggleDisabled;
      toggle.setAttribute("aria-checked", String(hypernova));
      toggle.title = state.disabledReason || (hypernova ? "关闭 Hypernova，恢复普通思考强度" : "开启 Hypernova 对齐计划与路由");
    }
    if (settings) settings.hidden = !hypernova || !onSettings;
    if (defaultBtn) {
      defaultBtn.hidden = !state.showDefault;
      defaultBtn.setAttribute("aria-pressed", String(!effort));
    }
    label.textContent = hypernova ? "Hypernova" : (LABELS[displayEffort] || displayEffort || "模型默认");
    hint.textContent = hypernova ? "使用任务路由" : effort && !levels.includes(effort)
      ? "原档位未在当前模型声明；请选择可用档位" : !levels.length
        ? "模型未声明可选档位" : ordinary && !visible.length ? "选择模型支持的档位" : "点击或拖动轨道切换思考强度";
  };

  const paint = (next) => {
    const nextState = { ...state, ...next, ...(ordinary ? { hypernova: false } : {}) };
    // Never commit a drag against a changed capability set or newer mode.
    if (drag && (nextState.effort !== state.effort ||
        nextState.hypernova !== state.hypernova ||
        JSON.stringify(nextState.levels) !== JSON.stringify(state.levels))) {
      finishDrag();
    }
    state = nextState;
    if (drag?.moved && drag.hit) renderState(drag.hit.idx, drag.hit.x, drag.hit.w);
    else renderState();
  };

  const choose = (idx) => {
    if (buttons[idx]?.disabled) return;
    const value = STEPS[idx].value;
    if (!state.levels.includes(value)) return;
    if (value !== state.effort) onEffort(value);
  };

  // Continuous pointer capture dragging: thumb and fill glide with the pointer
  // and soften into the nearest supported stop on release.
  let drag = null;
  const resolvePointer = (clientX) => {
    const visible = visibleIndices(state.levels);
    const r = track.getBoundingClientRect();
    const w = Math.max(20, r.width);
    const x = Math.max(10, Math.min(w - 10, clientX - r.left));
    let best = visible[0] ?? -1, dist = Infinity;
    visible.forEach((stepIdx, pos) => {
      const d = Math.abs(x - centerForPos(pos, visible.length, w));
      if (d < dist) { best = stepIdx; dist = d; }
    });
    return { x, w, idx: best };
  };
  const finishDrag = () => {
    const current = drag;
    drag = null;
    orbit.classList.remove("is-scrubbing");
    orbit.style.removeProperty("--orbit-preview");
    buttons.forEach(b => b.style.removeProperty("--thumb-shift"));
    if (current && orbit.hasPointerCapture(current.id)) orbit.releasePointerCapture(current.id);
    return current;
  };
  orbit.addEventListener("pointerdown", e => {
    if (!e.isPrimary || e.button !== 0 || state.hypernova || !visibleIndices(state.levels).length) return;
    const start = e.target.closest("[data-orbit-index]");
    if (start?.disabled || start?.hidden) return;
    const hit = resolvePointer(e.clientX);
    if (hit.idx < 0) return;
    drag = { id: e.pointerId, startX: e.clientX, initial: start ? Number(start.dataset.orbitIndex) : hit.idx, moved: false };
    orbit.setPointerCapture(e.pointerId);
  });
  orbit.addEventListener("pointermove", e => {
    if (drag?.id !== e.pointerId) return;
    if (!drag.moved && Math.abs(e.clientX - drag.startX) < 3) return;
    if (!drag.moved) {
      drag.moved = true;
      orbit.classList.add("is-scrubbing");
    }
    const hit = resolvePointer(e.clientX);
    if (hit.idx < 0) return;
    drag.hit = hit;
    orbit.style.setProperty("--orbit-preview", `${(hit.x + 10).toFixed(2)}px`);
    renderState(hit.idx, hit.x, hit.w);
  });
  orbit.addEventListener("pointerup", e => {
    if (drag?.id !== e.pointerId) return;
    const next = drag.moved ? resolvePointer(e.clientX).idx : drag.initial;
    finishDrag();
    renderState();
    if (next >= 0 && !state.hypernova) choose(next);
  });
  orbit.addEventListener("pointercancel", e => { if (drag?.id === e.pointerId) { finishDrag(); renderState(); } });
  orbit.addEventListener("lostpointercapture", e => { if (drag?.id === e.pointerId) { finishDrag(); renderState(); } });
  orbit.addEventListener("click", e => {
    // Captured pointerup handles physical clicks, while keyboard/AT-generated
    // clicks still need the ordinary radio activation path.
    if (e.detail !== 0) return;
    const button = e.target.closest("[data-orbit-index]");
    if (button) choose(Number(button.dataset.orbitIndex));
  });
  orbit.addEventListener("keydown", e => {
    if (!["ArrowLeft","ArrowRight","ArrowUp","ArrowDown","Home","End"].includes(e.key)) return;
    e.preventDefault(); e.stopPropagation();
    const available = buttons.map((b, i) => b.disabled || b.hidden ? -1 : i).filter(i => i >= 0);
    if (!available.length) return;
    const at = available.indexOf(Number(e.target.closest("[data-orbit-index]")?.dataset.orbitIndex));
    const next = e.key === "Home" ? available[0] : e.key === "End" ? available.at(-1) :
      available[(at + (["ArrowRight","ArrowDown"].includes(e.key) ? 1 : available.length - 1)) % available.length];
    choose(next);
    buttons[next]?.focus({ preventScroll: true });
  });
  extra.addEventListener("change", e => {
    const value = e.target.value;
    if (!state.hypernova && extraFor(state.levels).includes(value)) onEffort(value);
  });
  extra.addEventListener("keydown", e => { if (e.key.startsWith("Arrow")) e.stopPropagation(); });
  toggle?.addEventListener("click", () => onHypernova?.(!state.hypernova));
  settings?.addEventListener("click", () => onSettings?.());
  defaultBtn?.addEventListener("click", () => { if (state.showDefault && state.effort) onEffort(null); });
  return { paint };
}
