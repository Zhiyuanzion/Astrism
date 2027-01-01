// Codex-specific model picker adapter:
// 1. Owns service_tier=fast toggle & trigger badge.
// 2. Renders a 4-column celestial model picker (Astra -> Sol -> Terra -> Luna)
//    with version numbers sorted descending (only showing actually available models).
// 3. Maps the effort orbit thumb icon to the selected Codex model family
//    (luna -> Moon, terra -> Earth, sol -> Sun, astra -> Galaxy) instead of effort level.

let fastState = { loaded: false, enabled: false, busy: false, pending: null };
const fastListeners = new Set();

function notifyFast() {
  for (const fn of [...fastListeners]) fn();
}

async function ensureFastMode(api) {
  if (fastState.loaded) return fastState.enabled;
  if (fastState.pending) return fastState.pending;
  fastState.pending = (async () => {
    try {
      const list = await api.pluginList();
      const codex = Array.isArray(list) ? list.find((p) => p?.id === "agent-codex") : null;
      fastState.enabled = Boolean(codex?.settings?.fast_mode);
      fastState.loaded = true;
    } catch {
      // Ignore transient load error; allow retry on next mount.
    } finally {
      fastState.pending = null;
      notifyFast();
    }
    return fastState.enabled;
  })();
  return fastState.pending;
}

async function toggleFastMode(api) {
  if (fastState.busy) return;
  const prev = fastState.enabled;
  const next = !prev;
  fastState.busy = true;
  fastState.enabled = next;
  fastState.loaded = true;
  notifyFast();
  try {
    await api.pluginConfigure("agent-codex", { settings: { fast_mode: next } });
  } catch {
    fastState.enabled = prev;
  } finally {
    fastState.busy = false;
    notifyFast();
  }
}

const BOLT_SVG = `<svg width="14" height="14" viewBox="0 0 24 24" aria-hidden="true"><path d="M13 2 4.5 13.5h6.3L9.8 22l9.7-11.5h-6.3L13 2Z"/></svg>`;

// Ordered from Astra (Galaxy) -> Sol (Sun) -> Terra (Earth) -> Luna (Moon)
const CELESTIAL_MODELS = [
  {
    key: "astra",
    title: "Astra",
    name: "银河",
    re: /(^|[^a-z])astra([^a-z]|$)/i,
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
  {
    key: "sol",
    title: "Sol",
    name: "太阳",
    re: /(^|[^a-z])sol([^a-z]|$)/i,
    shape:
      '<circle cx="12" cy="12" r="4.4" fill="currentColor" fill-opacity=".24"/>' +
      '<path d="M12 2.2v2.8M12 19v2.8M2.2 12H5M19 12h2.8"/>' +
      '<path d="m5.2 5.2 2 2m9.6 9.6 2 2m0-13.6-2 2m-9.6 9.6-2 2" stroke-width="1.4"/>',
  },
  {
    key: "terra",
    title: "Terra",
    name: "地球",
    re: /(^|[^a-z])terra([^a-z]|$)/i,
    shape:
      '<circle cx="12" cy="12" r="8.8" fill="currentColor" fill-opacity=".14" stroke-width="1.35"/>' +
      '<path d="M5.6 8.6c1.2-.8 2.6-.7 3.4.3.7.8.2 1.9-.3 2.7-.5.8-.2 1.6.5 2.2.8.7.6 2-.3 2.8-.6.6-1.5.7-2.2.2-1.7-1.4-2.5-3.6-2.3-5.8.1-.9.5-1.8 1.2-2.4Z" fill="currentColor" fill-opacity=".76" stroke="none"/>' +
      '<path d="M13.2 4.3c1.8.3 3.5 1.2 4.7 2.6.8.9.7 2.2-.2 2.9-.8.7-2 .7-2.8 1.4-.6.5-.5 1.4-.9 2-.5.8-1.6 1-2.2.3-.7-.7-.4-1.8-.3-2.7.1-.9-.7-1.6-.6-2.5.1-1.3.9-2.8 1.6-3.7.2-.2.4-.3.7-.3Z" fill="currentColor" fill-opacity=".76" stroke="none"/>' +
      '<path d="M15.4 14.5c1.1-.4 2.4.1 2.8 1.2.4 1.1-.2 2.3-1.2 2.9-.8.5-1.9.3-2.3-.5-.4-.9-.3-2.3.2-3.1.1-.2.3-.4.5-.5Z" fill="currentColor" fill-opacity=".72" stroke="none"/>',
  },
  {
    key: "luna",
    title: "Luna",
    name: "月亮",
    re: /(^|[^a-z])luna([^a-z]|$)/i,
    shape:
      '<path d="M19.2 14.5A7.5 7.5 0 0 1 9.5 4.8a7.8 7.8 0 1 0 9.7 9.7Z" fill="currentColor" fill-opacity=".2"/>' +
      '<path d="M16.9 5.1Q17.3 6.6 18.8 7Q17.3 7.4 16.9 8.9Q16.5 7.4 15 7Q16.5 6.6 16.9 5.1Z" fill="currentColor" stroke="none"/>',
  },
];

function celestialArtwork(key) {
  if (key === "astra") {
    return `<svg class="codex-cel-svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <g transform="rotate(-24 12 12)">
        <path d="M12 12c-3.1-1.5-2.6-5.2 1.2-6.3 3.4-1 6.7.6 7.8 3.6" stroke-width="1.45"/>
        <path d="M12 12c3.1 1.5 2.6 5.2-1.2 6.3-3.4 1-6.7-.6-7.8-3.6" stroke-width="1.45"/>
        <path d="M4.2 10.6c.8-3.8 4.4-6.4 9-6.4m6.6 9.2c-.8 3.8-4.4 6.4-9 6.4" stroke-width="1.05" opacity="0.52"/>
      </g>
      <path d="M12 8.2Q12.6 11.4 15.8 12Q12.6 12.6 12 15.8Q11.4 12.6 8.2 12Q11.4 11.4 12 8.2Z" fill="currentColor" stroke="none"/>
      <circle cx="4.6" cy="5.4" r="0.95" fill="currentColor" stroke="none" opacity="0.82"/>
      <circle cx="19.4" cy="18.6" r="0.85" fill="currentColor" stroke="none" opacity="0.72"/>
      <circle cx="18.8" cy="5.8" r="0.65" fill="currentColor" stroke="none" opacity="0.55"/>
      <circle cx="5.4" cy="18.2" r="0.65" fill="currentColor" stroke="none" opacity="0.5"/>
    </svg>`;
  }
  if (key === "sol") {
    return `<svg class="codex-cel-svg" viewBox="0 0 40 40" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <circle cx="20" cy="20" r="9.2" fill="currentColor" fill-opacity="0.22" stroke-width="1.8"/>
      <path d="M20 2.6v4.8M20 32.6v4.8M2.6 20h4.8M32.6 20h4.8" stroke-width="1.8"/>
      <path d="m7.7 7.7 3.4 3.4m17.8 17.8 3.4 3.4m0-24.6-3.4 3.4m-17.8 17.8-3.4 3.4" stroke-width="1.6" opacity="0.88"/>
    </svg>`;
  }
  if (key === "terra") {
    return `<svg class="codex-cel-svg" viewBox="0 0 40 40" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <g transform="translate(5.6 5.6) scale(1.2)">
        <circle cx="12" cy="12" r="8.6" fill="currentColor" fill-opacity="0.14" stroke-width="1.4"/>
        <path d="M5.6 8.6c1.2-.8 2.6-.7 3.4.3.7.8.2 1.9-.3 2.7-.5.8-.2 1.6.5 2.2.8.7.6 2-.3 2.8-.6.6-1.5.7-2.2.2-1.7-1.4-2.5-3.6-2.3-5.8.1-.9.5-1.8 1.2-2.4Z" fill="currentColor" fill-opacity="0.78" stroke="none"/>
        <path d="M13.2 4.3c1.8.3 3.5 1.2 4.7 2.6.8.9.7 2.2-.2 2.9-.8.7-2 .7-2.8 1.4-.6.5-.5 1.4-.9 2-.5.8-1.6 1-2.2.3-.7-.7-.4-1.8-.3-2.7.1-.9-.7-1.6-.6-2.5.1-1.3.9-2.8 1.6-3.7.2-.2.4-.3.7-.3Z" fill="currentColor" fill-opacity="0.78" stroke="none"/>
        <path d="M15.4 14.5c1.1-.4 2.4.1 2.8 1.2.4 1.1-.2 2.3-1.2 2.9-.8.5-1.9.3-2.3-.5-.4-.9-.3-2.3.2-3.1.1-.2.3-.4.5-.5Z" fill="currentColor" fill-opacity="0.74" stroke="none"/>
      </g>
    </svg>`;
  }
  return `<svg class="codex-cel-svg" viewBox="0 0 40 40" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M28.2 23.6A9.4 9.4 0 0 1 16.4 11.8a9.8 9.8 0 1 0 11.8 11.8Z" fill="currentColor" fill-opacity="0.18" stroke-width="1.75"/>
    <path d="M26 10.2Q26.5 12.6 28.9 13.1Q26.5 13.6 26 16Q25.5 13.6 23.1 13.1Q25.5 12.6 26 10.2Z" fill="currentColor" stroke="none" opacity="0.9"/>
    <circle cx="21.8" cy="10.8" r="1" fill="currentColor" stroke="none" opacity="0.56"/>
  </svg>`;
}

export function resolveCodexCelestial(modelId, modelLabel = "") {
  const text = `${modelId || ""} ${modelLabel || ""}`.trim();
  if (!text) return null;
  for (const item of CELESTIAL_MODELS) {
    if (item.re.test(text)) return item;
  }
  return null;
}

function parseCodexVersion(option, familyKey) {
  const id = String(option?.value || "").trim();
  const label = String(option?.label || id).trim();
  const text = `${id} ${label}`;
  const m = text.match(/gpt[-\s_]*(\d+(?:\.\d+)*)/i);
  const parts = m ? m[1].split(".").map((n) => Number.parseInt(n, 10) || 0) : [];
  const versionStr = m ? `GPT-${m[1]}` : label;

  // Detect any distinguishing suffix (e.g. mini / codex / preview / spark) beyond gpt-X.Y-<family>
  const stripped = id
    .replace(/^.*\//, "")
    .replace(/gpt[-\s_]*\d+(?:\.\d+)*/i, "")
    .replace(new RegExp(`(^|[-_\\s])${familyKey}([-_\\s]|$)`, "i"), " ")
    .replace(/[-_]+/g, " ")
    .trim();

  return {
    parts,
    display: versionStr,
    tag: stripped,
  };
}

function compareVersionsDesc(a, b) {
  const len = Math.max(a.parts.length, b.parts.length);
  for (let i = 0; i < len; i++) {
    const va = a.parts[i] ?? -1;
    const vb = b.parts[i] ?? -1;
    if (va !== vb) return vb - va;
  }
  // Prefer clean base version (no suffix tag) before suffixed variants
  if (Boolean(a.tag) !== Boolean(b.tag)) return a.tag ? 1 : -1;
  return a.option.value.localeCompare(b.option.value);
}

function escapeAttr(value) {
  return String(value ?? "")
    .replace(/&/g, "&amp;")
    .replace(/"/g, "&quot;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;");
}

function escapeText(value) {
  return String(value ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;");
}

function fitCodexPopover(menu) {
  if (!menu?.classList?.contains?.("codex-celestial-popover") || typeof menu.closest !== "function") return;
  const host = menu.parentElement;
  const stage = menu.closest(".new-chat-stage, .chat-stage, .herdr-chat-main, .herdr-chat, main");
  if (!stage || !host) return;
  const stageRect = stage.getBoundingClientRect();
  const hostRect = host.getBoundingClientRect();
  if (stageRect.width <= 0) return;

  const colCount = Number(menu.dataset.codexCols || "4") || 4;
  const idealW = Math.min(520, Math.max(320, colCount * 124 + 28));
  const leftAnchor = Math.max(stageRect.left + 10, hostRect.left);
  const availFromAnchor = stageRect.right - leftAnchor - 12;
  const maxStageW = stageRect.width - 24;
  const targetW = Math.floor(Math.max(300, Math.min(idealW, availFromAnchor > 320 ? availFromAnchor : maxStageW)));

  menu.style.width = `${targetW}px`;
  const overflowRight = (hostRect.left + targetW) - (stageRect.right - 12);
  if (overflowRight > 0) {
    const maxShift = Math.max(0, hostRect.left - (stageRect.left + 12));
    menu.style.left = `${-Math.min(overflowRight, maxShift)}px`;
  } else {
    menu.style.removeProperty("left");
  }
  menu.classList.toggle("is-compact-codex", targetW < 420);
}

export const codexPicker = {
  id: "codex",
  orbitOptions: { peakEffort: "ultra" },
  keepOpen: () => true,

  paintModels({ menu, list, query = [], options = [], matches = [], currentModel, configuredModel, message, countEl }) {
    if (!options.length) {
      menu?.classList.remove("codex-celestial-popover");
      if (countEl) countEl.textContent = "0";
      list.innerHTML = `<div class="account-note">${escapeText(message)}</div>`;
      return true;
    }

    const activeSet = new Set(matches.map((m) => m.value));
    const hasQuery = query.length > 0;
    const buckets = new Map(CELESTIAL_MODELS.map((c) => [c.key, []]));
    const others = [];

    for (const opt of options) {
      if (hasQuery && !activeSet.has(opt.value)) continue;
      const cel = resolveCodexCelestial(opt.value, opt.label);
      if (cel) {
        const ver = parseCodexVersion(opt, cel.key);
        buckets.get(cel.key).push({ option: opt, ...ver });
      } else {
        others.push(opt);
      }
    }

    // Only keep columns that actually have existing models
    const activeColumns = CELESTIAL_MODELS.filter((c) => buckets.get(c.key).length > 0);
    if (!activeColumns.length) {
      menu?.classList.remove("codex-celestial-popover");
      if (hasQuery && !matches.length) {
        if (countEl) countEl.textContent = "0";
        list.innerHTML = `<div class="account-note">${escapeText(message)}</div>`;
        return true;
      }
      return false;
    }

    menu?.classList.add("codex-celestial-popover");
    if (menu) menu.dataset.codexCols = String(activeColumns.length);
    if (countEl) countEl.textContent = String(hasQuery ? matches.length : options.length);

    const colsHtml = activeColumns
      .map((cel) => {
        const items = buckets.get(cel.key).sort(compareVersionsDesc);
        const hasActive = items.some((it) => it.option.value === currentModel);
        const btnsHtml = items
          .map((it) => {
            const active = it.option.value === currentModel;
            const isDefault = it.option.value === configuredModel;
            return `<button type="button"
              class="codex-ver-btn${active ? " is-active" : ""}"
              data-mtp-model-val="${escapeAttr(it.option.value)}"
              aria-pressed="${active}"
              title="${escapeAttr(it.option.value)}">
              <span class="codex-ver-main">${escapeText(it.display)}</span>
              ${it.tag ? `<span class="codex-ver-tag">${escapeText(it.tag)}</span>` : ""}
            </button>`;
          })
          .join("");

        return `<div class="codex-cel-col${hasActive ? " has-active" : ""}" data-codex-col="${cel.key}">
          <div class="codex-cel-head">
            <span class="codex-cel-logo">${celestialArtwork(cel.key)}</span>
            <span class="codex-cel-name">${cel.title}</span>
          </div>
          <div class="codex-cel-list">${btnsHtml}</div>
        </div>`;
      })
      .join("");

    const othersHtml = others.length
      ? `<div class="codex-other-row">
          <span class="codex-other-label">其他模型</span>
          <div class="codex-other-list">${others
            .map((o) => {
              const active = o.value === currentModel;
              const isDefault = o.value === configuredModel;
              return `<button type="button"
                class="codex-other-chip${active ? " is-active" : ""}"
                data-mtp-model-val="${escapeAttr(o.value)}"
                aria-pressed="${active}"
                title="${escapeAttr(o.value)}">
                <span>${escapeText(o.label || o.value)}</span>
              </button>`;
            })
            .join("")}</div>
        </div>`
      : "";

    list.innerHTML = `<div class="codex-cel-shell">
      <div class="codex-cel-grid" style="--codex-cols:${activeColumns.length}" role="group" aria-label="GPT 模型选择">
        ${colsHtml}
      </div>
      ${othersHtml}
    </div>`;

    fitCodexPopover(menu);
    if (typeof requestAnimationFrame === "function") {
      requestAnimationFrame(() => fitCodexPopover(menu));
    }
    return true;
  },

  mountEffort(host, options) {
    const orbit = options.mountOrbit(host, options);
    const stopButtons = [...host.querySelectorAll("[data-orbit-index]")];
    const defaultShapes = stopButtons.map((btn) => btn.querySelector("svg")?.innerHTML || "");
    let appliedKey = null;

    const applyCelestial = (celestial) => {
      const nextKey = celestial?.key || "";
      if (nextKey) host.dataset.codexCelestial = nextKey;
      else delete host.dataset.codexCelestial;

      if (appliedKey !== nextKey) {
        appliedKey = nextKey;
        stopButtons.forEach((btn, idx) => {
          const svgEl = btn.querySelector("svg");
          if (svgEl) svgEl.innerHTML = celestial ? celestial.shape : defaultShapes[idx];
        });
      }

      if (celestial) {
        stopButtons.forEach((btn) => {
          const curLabel = btn.getAttribute("aria-label") || "";
          const sep = curLabel.indexOf(" · ");
          if (sep >= 0) {
            const nextDesc = `${celestial.name}${curLabel.slice(sep)}`;
            btn.setAttribute("aria-label", nextDesc);
            btn.title = nextDesc;
          }
        });
      }
    };

    return {
      paint(next) {
        orbit.paint(next);
        applyCelestial(resolveCodexCelestial(next?.model, next?.modelLabel));
      },
    };
  },

  mount({ hostEl, trigger, menu, levelsHost, footerHost, api }) {
    if (menu && !menu._codexResizeBound && typeof ResizeObserver !== "undefined") {
      menu._codexResizeBound = true;
      const stage = menu.closest(".new-chat-stage, .chat-stage, .herdr-chat-main, .herdr-chat, main");
      if (stage) {
        const ro = new ResizeObserver(() => {
          if (!menu.isConnected) {
            ro.disconnect();
            return;
          }
          if (!menu.classList.contains("is-hidden")) fitCodexPopover(menu);
        });
        ro.observe(stage);
      }
    }

    const fastBadge = document.createElement("span");
    fastBadge.className = "mtp-fast-badge";
    fastBadge.hidden = true;
    fastBadge.setAttribute("aria-hidden", "true");
    fastBadge.innerHTML = BOLT_SVG.replace("<svg ", '<svg fill="currentColor" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round" ');
    trigger.prepend(fastBadge);
    const fastToggle = document.createElement("button");
    fastToggle.type = "button";
    fastToggle.setAttribute("role", "switch");
    fastToggle.setAttribute("aria-checked", "false");
    fastToggle.setAttribute("aria-label", "切换 Codex 快速模式");
    fastToggle.className = "codex-fast-btn";
    fastToggle.dataset.codexFastToggle = "";
    fastToggle.innerHTML = BOLT_SVG;

    const fallbackRow = document.createElement("div");
    fallbackRow.className = "codex-fast-fallback";
    fallbackRow.innerHTML = "<span>快速模式</span>";

    const placeToggle = () => {
      const effortHead = levelsHost && !levelsHost.hidden
        ? levelsHost.querySelector(".aureole-effort-head")
        : null;
      if (effortHead) {
        const labelSpan = effortHead.firstElementChild;
        if (fastToggle.parentElement !== effortHead) {
          if (labelSpan) labelSpan.insertAdjacentElement("afterend", fastToggle);
          else effortHead.prepend(fastToggle);
        }
        if (footerHost) {
          footerHost.innerHTML = "";
          footerHost.hidden = true;
        }
        return;
      }
      if (footerHost) {
        footerHost.hidden = false;
        if (fallbackRow.parentElement !== footerHost) {
          footerHost.innerHTML = "";
          footerHost.appendChild(fallbackRow);
        }
        if (fastToggle.parentElement !== fallbackRow) {
          fallbackRow.appendChild(fastToggle);
        }
      }
    };

    const paint = () => {
      const on = Boolean(fastState.enabled);
      placeToggle();
      if (fastBadge) {
        fastBadge.hidden = !on;
        fastBadge.title = "Codex 快速模式已开启";
      }
      trigger.classList.toggle("is-fast-mode", on);
      fastToggle.setAttribute("aria-checked", String(on));
      fastToggle.disabled = fastState.busy;
      fastToggle.title = on ? "快速模式已开启 (service_tier=fast)" : "开启快速模式 (service_tier=fast)";
    };

    const onSync = () => {
      if (!hostEl.isConnected) {
        fastListeners.delete(onSync);
        return;
      }
      paint();
    };
    fastListeners.add(onSync);
    fastToggle.addEventListener("click", (e) => {
      e.stopPropagation();
      toggleFastMode(api);
    });
    paint();
    ensureFastMode(api);
    return { paint };
  },
};
