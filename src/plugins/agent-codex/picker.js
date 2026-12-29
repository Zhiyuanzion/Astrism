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

export const codexPicker = {
  id: "codex",
  orbitOptions: { codex: true },

  mount({ hostEl, trigger, footerHost, api }) {
    const fastBadge = trigger.querySelector("[data-mtp-fast-badge]");
    if (footerHost) {
      footerHost.innerHTML = `<div class="codex-fast-row" data-codex-fast-row>
        <div class="codex-fast-copy">
          <span class="codex-fast-title"><svg viewBox="0 0 24 24" aria-hidden="true" fill="currentColor"><path d="M13 2 4.5 13.2h6.2L9.8 22l9.7-11.8h-6.3L13 2Z"/></svg>快速模式</span>
          <span class="codex-fast-sub">service_tier=fast · 更快响应</span>
        </div>
        <button type="button" role="switch" aria-checked="false" class="codex-fast-switch" data-codex-fast-toggle aria-label="开启 Codex 快速模式"><i></i></button>
      </div>`;
    }
    const fastRow = footerHost?.querySelector("[data-codex-fast-row]");
    const fastToggle = footerHost?.querySelector("[data-codex-fast-toggle]");

    const paint = () => {
      const on = Boolean(fastState.enabled);
      if (fastBadge) {
        fastBadge.hidden = !on;
        fastBadge.title = "Codex 快速模式已开启";
      }
      trigger.classList.toggle("is-fast-mode", on);
      if (fastRow) fastRow.classList.toggle("is-on", on);
      if (fastToggle) {
        fastToggle.setAttribute("aria-checked", String(on));
        fastToggle.disabled = fastState.busy;
      }
    };

    const onSync = () => {
      if (!hostEl.isConnected) {
        fastListeners.delete(onSync);
        return;
      }
      paint();
    };
    fastListeners.add(onSync);
    fastToggle?.addEventListener("click", (e) => {
      e.stopPropagation();
      toggleFastMode(api);
    });
    paint();
    ensureFastMode(api);
    return { paint };
  },
};
