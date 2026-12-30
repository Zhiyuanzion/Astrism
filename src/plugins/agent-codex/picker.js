// Codex-specific model picker adapter: owns service_tier=fast toggle & trigger badge.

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

export const codexPicker = {
  id: "codex",
  orbitOptions: { peakEffort: "ultra" },

  mount({ hostEl, trigger, levelsHost, footerHost, api }) {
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
