// Doubao CLI picker adapter.
// Uses the host's generic single-line model list (with brand logos) and provides
// Doubao's custom avatar effort slider.

const EFFORT_AVATARS = [
  new URL("./assets/effort/effort-low.jpg", import.meta.url).href,
  new URL("./assets/effort/effort-medium.jpg", import.meta.url).href,
  new URL("./assets/effort/effort-high.jpg", import.meta.url).href,
  new URL("./assets/effort/effort-xhigh.jpg", import.meta.url).href,
  new URL("./assets/effort/effort-max.jpg", import.meta.url).href,
];

// Canonical STEPS order in host aureole-effort.js:
// 0: low, 1: medium, 2: high, 3: xhigh, 4: max, 5: ultra
const CANONICAL_STOP_KEYS = ["low", "medium", "high", "xhigh", "max", "ultra"];

function thumbMarkup(stageIdx) {
  const idx = Math.max(0, Math.min(EFFORT_AVATARS.length - 1, stageIdx));
  return `<img class="doubao-morph-img" src="${EFFORT_AVATARS[idx]}" alt="" draggable="false"/>`;
}

function stageForKey(key, levels, isNative) {
  const k = String(key || "").trim().toLowerCase();
  // Doubao native 3-level models: low -> drool (0), medium -> clean Doubao (1), high -> Nailong (4)
  if (isNative && Array.isArray(levels) && levels.length === 3) {
    if (!k || k === "off" || k === "none" || k === "inherit" || k === "minimal" || k === "low") return 0;
    if (k === "medium" || k === "mid" || k === "normal") return 1;
    return 4;
  }
  if (!k || k === "off" || k === "none" || k === "inherit" || k === "minimal" || k === "low") return 0;
  if (k === "medium" || k === "mid" || k === "normal") return 1;
  if (k === "high") return 2;
  if (k === "xhigh") return 3;
  if (k === "max" || k === "ultra" || k === "highest") return 4;
  return 0;
}

function isDoubaoNativeModel(state) {
  return /豆包|doubao|seed/i.test(`${state?.modelLabel || ""} ${state?.model || ""}`);
}

function syncEffortVisuals(host, state) {
  const levels = Array.isArray(state?.levels) ? state.levels : [];
  const isNative = isDoubaoNativeModel(state);
  const stops = [...host.querySelectorAll(".aureole-orbit-stop")];

  let activeStage = null;
  for (let i = 0; i < stops.length; i++) {
    const stop = stops[i];
    const key = CANONICAL_STOP_KEYS[Number(stop.dataset.orbitIndex ?? i)] || "";
    const stageIdx = stageForKey(key, levels, isNative);

    let badge = stop.querySelector(".doubao-thumb-morph");
    if (!badge) {
      badge = document.createElement("span");
      badge.className = "doubao-thumb-morph";
      badge.setAttribute("aria-hidden", "true");
      stop.append(badge);
    }
    if (badge.dataset.stage !== String(stageIdx)) {
      badge.dataset.stage = String(stageIdx);
      badge.innerHTML = thumbMarkup(stageIdx);
    }
    if (!stop.hidden && stop.classList.contains("is-selected")) {
      activeStage = stageIdx;
    }
  }

  if (activeStage === null) {
    const current = state?.effort ?? state?.value ?? state?.current ?? state?.thinking ?? "";
    activeStage = stageForKey(current, levels, isNative);
  }
  host.dataset.nailongStage = String(activeStage);
}

export const doubaoPicker = {
  keepOpen: () => true,
  mountEffort(host, options) {
    const orbit = options.mountOrbit(host, options);
    host.classList.add("is-doubao-effort");
    let latestState = options || {};

    const orbitEl = host.querySelector(".aureole-orbit");
    if (orbitEl && typeof MutationObserver !== "undefined") {
      const mo = new MutationObserver(() => {
        syncEffortVisuals(host, latestState);
      });
      mo.observe(orbitEl, { subtree: true, attributes: true, attributeFilter: ["class"] });
    }

    syncEffortVisuals(host, latestState);
    return {
      paint(next) {
        latestState = next || latestState;
        orbit.paint(next);
        syncEffortVisuals(host, latestState);
      },
    };
  },
};

export const doubaoUi = {
  picker: doubaoPicker,
};
