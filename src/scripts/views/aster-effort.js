// Aster-only discrete orbit; provider capabilities, not the artwork, determine
// which exact wire values can be selected.
const STEPS = [
  { name: "小行星", value: "low", shape: '<path d="M3 9 7 3 15 2 21 8 20 16 13 22 5 18Z"/><path d="m7 8 3-2m5 9 2 2m-7-4-2 2"/>' },
  { name: "月亮", value: "medium", shape: '<path transform="translate(4 -1.25)" d="M18 16A9 9 0 0 1 8 3a9 9 0 1 0 10 13Z"/>' },
  { name: "地球", value: "high", shape: '<circle cx="12" cy="12" r="9"/><path d="m4 8 6 1 3 5-2 6m8-13-5 3 3 4 4 1"/>' },
  { name: "太阳", value: "xhigh", shape: '<circle cx="12" cy="12" r="5"/><path d="M12 1v3m0 16v3M1 12h3m16 0h3M4 4l2 2m12 12 2 2M4 20l2-2M18 6l2-2"/>' },
  { name: "银河", value: "max", shape: '<g transform="rotate(-25 12 12)"><path d="M12 12C8 10 10 6 14 5c4-1 7 1 8 4"/><path d="M12 12c4 2 2 6-2 7-4 1-7-1-8-4"/><path d="M4 10c1-4 5-7 10-7m6 11c-1 4-5 7-10 7" stroke-width="1" opacity=".65"/></g><path d="m12 9.6.6 1.8 1.8.6-1.8.6-.6 1.8-.6-1.8-1.8-.6 1.8-.6Z" fill="currentColor" stroke="none"/><path d="M4.5 3v3m-1.5-1.5h3M20 18v3m-1.5-1.5h3" stroke-width="1"/>' },
];
const CANONICAL = new Set(STEPS.map(step => step.value));
const extraLevels = levels => levels.filter(value => !CANONICAL.has(value) && !["off","none"].includes(value.toLowerCase()));
const LABELS = { minimal:"Minimal", low:"Low", medium:"Medium", high:"High", xhigh:"XHigh", max:"Max", none:"关闭", off:"关闭", ultra:"Ultra", persistent:"持续" };
const svg = (body) => '<svg viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">'+body+'</svg>';
const FOUR = '<path d="M12 1 14.5 9.5 23 12 14.5 14.5 12 23 9.5 14.5 1 12 9.5 9.5Z" fill="currentColor" stroke="none"/>';
const EIGHT = '<path d="M12 1 14 8 20 4 16 10 23 12 16 14 20 20 14 16 12 23 10 16 4 20 8 14 1 12 8 10 4 4 10 8Z" fill="currentColor" stroke="none"/>';

export function mountAsterEffort(host, { onEffort, onHypernova, onSettings }) {
  host.classList.add("aster-effort");
  host.innerHTML = `
    <div class="aster-effort-head"><span>思考强度</span><span data-orbit-label></span></div>
    <div class="aster-orbit-row">
      <div class="aster-orbit" role="radiogroup" aria-label="Aster 思考强度">
        <div class="aster-orbit-track" aria-hidden="true"><i></i></div>
        ${STEPS.map((step, idx) => `<button type="button" role="radio" aria-checked="false" data-orbit-index="${idx}" class="aster-orbit-stop"><i></i>${svg(step.shape)}</button>`).join("")}
      </div>
      <button type="button" role="switch" aria-checked="false" data-hypernova-toggle class="aster-hypernova-toggle" aria-label="Hypernova"><span class="aster-nova-four">${svg(FOUR)}</span><span class="aster-nova-eight">${svg(EIGHT)}</span></button>
    </div>
    <div class="aster-effort-detail">
      <label data-extra-label hidden>模型专属档位 <select aria-label="模型专属思考强度" data-extra-effort></select></label>
      <span data-orbit-hint></span>
      <button type="button" data-hypernova-settings class="btn btn-sm" hidden>路由设置</button>
    </div>`;
  const orbit = host.querySelector(".aster-orbit");
  const buttons = [...host.querySelectorAll("[data-orbit-index]")];
  const toggle = host.querySelector("[data-hypernova-toggle]");
  const extra = host.querySelector("[data-extra-effort]");
  const hint = host.querySelector("[data-orbit-hint]");
  const settings = host.querySelector("[data-hypernova-settings]");
  let state = { levels: [], effort:null, hypernova:false, toggleDisabled:false };
  let lastLevels = "";
  const paint = (next) => {
    state = { ...state, ...next };
    const { levels, effort, hypernova, toggleDisabled } = state;
    const selected = STEPS.findIndex(step => step.value === effort && levels.includes(effort));
    host.classList.toggle("is-hypernova", hypernova);
    host.classList.toggle("is-max", effort === "max" && selected === 4 && !hypernova);
    orbit.style.setProperty("--orbit-progress", hypernova ? "100%" : selected < 0 ? "0%" : `${selected * 25}%`);
    buttons.forEach((button, idx) => {
      const supported = levels.includes(STEPS[idx].value);
      const active = selected === idx && !hypernova;
      button.disabled = hypernova || !supported;
      button.setAttribute("aria-checked", String(active));
      button.classList.toggle("is-selected", active);
      const desc = STEPS[idx].name + " · " + (supported ? LABELS[STEPS[idx].value] : LABELS[STEPS[idx].value]+"（当前模型不支持）");
      button.setAttribute("aria-label", desc);
      button.title = desc;
      button.tabIndex = active || (selected < 0 && buttons.findIndex((_, i) => levels.includes(STEPS[i].value)) === idx) ? 0 : -1;
    });
    const additional = extraLevels(levels);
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
    toggle.disabled = toggleDisabled;
    toggle.setAttribute("aria-checked", String(hypernova));
    toggle.title = state.disabledReason || (hypernova ? "关闭 Hypernova，恢复普通思考强度" : "开启 Hypernova 对齐计划与路由");
    settings.hidden = !hypernova || !onSettings;
    host.querySelector("[data-orbit-label]").textContent = hypernova ? "Hypernova" : (LABELS[effort] || effort || "模型默认");
    hint.textContent = hypernova ? "使用任务路由" : effort && !levels.includes(effort)
      ? "原档位未在当前模型声明；请选择可用档位" : !levels.length
        ? "模型未声明可选档位" : "灰点表示未选；禁用档位不可选";
  };
  const choose = (idx) => {
    if (buttons[idx]?.disabled) return;
    const value = STEPS[idx].value;
    if (!state.levels.includes(value)) return;
    if (value !== state.effort) onEffort(value);
  };
  // Pointer capture gives the orbit real scrub/drag behavior on mouse, pen,
  // and touch. Preview only the nearest enabled tick; commit once on release.
  let drag = null;
  const nearestEnabled = x => {
    let nearest = -1, distance = Infinity;
    buttons.forEach((button, idx) => {
      if (button.disabled) return;
      const rect = button.getBoundingClientRect();
      const d = Math.abs(x - (rect.left + rect.width/2));
      if (d < distance) { nearest = idx; distance = d; }
    });
    return nearest;
  };
  const finishDrag = () => {
    const current = drag;
    drag = null;
    orbit.classList.remove("is-scrubbing");
    orbit.style.removeProperty("--orbit-preview");
    if (current && orbit.hasPointerCapture(current.id)) orbit.releasePointerCapture(current.id);
    return current;
  };
  orbit.addEventListener("pointerdown", e => {
    if (!e.isPrimary || e.button !== 0 || state.hypernova || !buttons.some(b => !b.disabled)) return;
    const start=e.target.closest("[data-orbit-index]");
    if (start?.disabled) return;
    const idx = nearestEnabled(e.clientX);
    drag = {id:e.pointerId, startX:e.clientX, initial:start ? Number(start.dataset.orbitIndex) : idx, next:idx, moved:false};
    orbit.setPointerCapture(e.pointerId);
    if (start) start.focus({preventScroll:true});
  });
  orbit.addEventListener("pointermove", e => {
    if (drag?.id !== e.pointerId) return;
    drag.moved ||= Math.abs(e.clientX-drag.startX) > 3;
    if (!drag.moved) return;
    drag.next = nearestEnabled(e.clientX);
    if (drag.next < 0) return;
    orbit.classList.add("is-scrubbing");
    orbit.style.setProperty("--orbit-preview", `${drag.next * 25}%`);
  });
  orbit.addEventListener("pointerup", e => {
    if (drag?.id !== e.pointerId) return;
    const next = drag.moved ? nearestEnabled(e.clientX) : drag.initial;
    finishDrag();
    if (next >= 0 && !state.hypernova) { choose(next); buttons[next].focus({preventScroll:true}); }
  });
  orbit.addEventListener("pointercancel", e => { if (drag?.id === e.pointerId) finishDrag(); });
  orbit.addEventListener("lostpointercapture", e => { if (drag?.id === e.pointerId) finishDrag(); });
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
    const available = buttons.map((b,i) => b.disabled ? -1 : i).filter(i => i >= 0);
    if (!available.length) return;
    const at = available.indexOf(Number(e.target.closest("[data-orbit-index]")?.dataset.orbitIndex));
    const next = e.key === "Home" ? available[0] : e.key === "End" ? available.at(-1) :
      available[(at + (["ArrowRight","ArrowDown"].includes(e.key) ? 1 : available.length-1)) % available.length];
    choose(next);
    buttons[next]?.focus({preventScroll:true});
  });
  extra.addEventListener("change", e => {
    const value = e.target.value;
    if (!state.hypernova && extraLevels(state.levels).includes(value)) onEffort(value);
  });
  extra.addEventListener("keydown", e => { if (e.key.startsWith("Arrow")) e.stopPropagation(); });
  toggle.addEventListener("click", () => onHypernova?.(!state.hypernova));
  settings.addEventListener("click", () => onSettings?.());
  return { paint };
}
