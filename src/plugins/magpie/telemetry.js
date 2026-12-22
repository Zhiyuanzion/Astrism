import { escapeHtml } from "../../scripts/store.js";
import { formatRelativeCountdown, isQuotaResetPending } from "../../scripts/ui-utils.js";

export function telemetry(ctx, state) {
  const MAGPIE_PROVIDER_MATCHERS = [
    {
      test: (k) => k.includes("codex") || k.includes("openai") || k.includes("gpt"),
      prov: /^(codex|chatgpt|openai)$/i,
    },
    {
      test: (k) => k.includes("antigravity") || k.includes("agy") || k.includes("gemini"),
      prov: /^(agy-cli|agy|antigravity)$/i,
    },
    { test: (k) => k.includes("qwen") || k.includes("minimax"), prov: /^(qwen-cn|qwen|workbuddy)$/i },
    { test: (k) => k.includes("glm") || k.includes("zcode"), prov: /^(zcode|glm|zhipu)$/i },
    { test: (k) => k.includes("claude"), prov: /^(claude|anthropic|agy-cli)$/i },
    { test: (k) => k.includes("deepseek"), prov: /^(deepseek|workbuddy)$/i },
  ];

  function matchMagpieItemForAgent(agentType, modelId = null) {
    const items = state.items || [];
    if (!items.length) return null;
    const key = String(agentType || "")
      .toLowerCase()
      .trim();
    // Routed providers belong to the selected model, not the globally lowest account.
    const route = String(modelId || "")
      .split("/")
      .filter(Boolean);
    const modelProvider = route[0]?.toLowerCase() === "magpie" ? route[1] : route.length > 1 ? route[0] : "";
    if (modelProvider) {
      const byModel = items.filter(
        (it) =>
          it.enabled !== false &&
          !it.error &&
          String(it.provider || "").toLowerCase() === modelProvider.toLowerCase(),
      );
      return byModel.sort((a, b) => (a.min_remaining_pct ?? 999) - (b.min_remaining_pct ?? 999))[0] || null;
    }
    // An unrouted native agent may have a matching provider. Never substitute
    // a different provider's quota (e.g. WorkBuddy for an unconfigured OMP).
    for (const m of MAGPIE_PROVIDER_MATCHERS) {
      if (m.test(key)) {
        const matched = items.filter(
          (it) => it.enabled !== false && !it.error && m.prov.test(String(it.provider || "")),
        );
        if (matched.length) {
          return matched.sort((a, b) => (a.min_remaining_pct ?? 999) - (b.min_remaining_pct ?? 999))[0];
        }
      }
    }
    return null;
  }

  function renderTelemetryCapsule(hostEl, agentType, modelId = null) {
    if (!hostEl) return;
    if (!state.online) {
      hostEl.innerHTML = `
        <button type="button" class="composer-telemetry-capsule" id="${hostEl.id}-btn" title="Magpie 离线，点击前往额度监控">
          <span class="telemetry-dot is-offline"></span>
          <span class="telemetry-provider">额度离线</span>
        </button>
      `;
      hostEl.querySelector("button")?.addEventListener("click", () => ctx.open());
      return;
    }
    const item = matchMagpieItemForAgent(agentType, modelId);
    if (!item) {
      hostEl.innerHTML = "";
      return;
    }
    const nowMs = Date.now();
    // Which windows are meaningful depends on the provider: WorkBuddy's
    // per-DeepSeek token estimates (aside est. pools) are noise in the capsule.
    const providerKey = String(item.provider || "").toLowerCase();
    const dropWindow = (w) => {
      const name = String(w?.name || w?.label || "");
      const aside = w?.aside === true;
      if (providerKey.includes("workbuddy")) {
        // WorkBuddy's per-DeepSeek token estimates are meaningless here.
        return /token|est\.?/i.test(name);
      }
      return aside && /token/i.test(name);
    };
    const windows = (
      Array.isArray(item.windows) && item.windows.length
        ? item.windows
        : [item.window_5h, item.window_weekly].filter(Boolean)
    ).filter((w) => !dropWindow(w));
    const primary = windows.find((w) => !w.aside && w.remaining_pct != null) || windows[0] || null;
    const secondary = windows.filter((w) => w !== primary && !w.aside && w.remaining_pct != null)[0] || null;

    const pPending = primary ? isQuotaResetPending(primary.reset_at, nowMs) : false;
    const pPct = primary ? (pPending ? 100 : Number(primary.remaining_pct)) : item.min_remaining_pct;
    const pLevel = pPct != null && pPct <= 10 ? "is-danger" : pPct != null && pPct <= 25 ? "is-warn" : "";
    const pCd = primary ? formatRelativeCountdown(primary.reset_at, nowMs) : { short: "", full: "" };

    const sPending = secondary ? isQuotaResetPending(secondary.reset_at, nowMs) : false;
    const sPct = secondary ? (sPending ? 100 : Number(secondary.remaining_pct)) : null;

    hostEl.innerHTML = `
      <button type="button" class="composer-telemetry-capsule" title="${escapeHtml(`${item.display_name || item.provider} (${item.account}) · 点击查看明细`)}">
        <span class="telemetry-dot ${pLevel}"></span>
        <span class="telemetry-provider">${escapeHtml(item.display_name || item.provider)}</span>
        ${
          pPct != null
            ? `<span class="telemetry-sep"></span>
               <span class="telemetry-val ${pLevel}">${escapeHtml(primary?.label || "5h")} ${pPct.toFixed(0)}%</span>
               ${pCd.short ? `<span class="telemetry-reset">${escapeHtml(pCd.short)}</span>` : ""}`
            : ""
        }
        ${
          sPct != null
            ? `<span class="telemetry-sep telemetry-secondary"></span>
               <span class="telemetry-val telemetry-secondary">${escapeHtml(secondary?.label || "7d")} ${sPct.toFixed(0)}%</span>`
            : ""
        }
      </button>
      <div class="telemetry-popover is-hidden">
        <div style="display:flex;justify-content:space-between;align-items:center;border-bottom:1px solid var(--line);padding-bottom:6px;">
          <strong style="font-size:12.5px;">${escapeHtml(item.display_name || item.provider)}</strong>
          <span class="tag">${escapeHtml(item.account)}</span>
        </div>
        ${windows
          .map((w) => {
            const pend = isQuotaResetPending(w.reset_at, nowMs);
            const val = pend ? 100 : Number(w.remaining_pct ?? 0);
            const cd = formatRelativeCountdown(w.reset_at, nowMs);
            return `
              <div style="display:flex;flex-direction:column;gap:3px;">
                <div style="display:flex;justify-content:space-between;font-size:11.5px;">
                  <span>${escapeHtml(w.name || w.label)}</span>
                  <span style="font-family:var(--font-mono);font-weight:600;">${val.toFixed(1)}% ${cd.short ? `· ${escapeHtml(cd.short)}` : ""}</span>
                </div>
                <div class="progress-track"><div class="progress-fill ${val <= 10 ? "is-danger" : val <= 25 ? "is-warn" : ""}" style="width:${val}%"></div></div>
              </div>`;
          })
          .join("")}
        <button type="button" class="btn btn-sm" data-goto-magpie="1" style="margin-top:4px;justify-content:center;">打开 Magpie 额度面板</button>
      </div>
    `;

    const triggerBtn = hostEl.querySelector(".composer-telemetry-capsule");
    const pop = hostEl.querySelector(".telemetry-popover");
    triggerBtn?.addEventListener("click", (e) => {
      e.stopPropagation();
      const willOpen = pop.classList.contains("is-hidden");
      for (const p of document.querySelectorAll(".model-popover, .telemetry-popover")) {
        p.classList.add("is-hidden");
      }
      if (willOpen) pop.classList.remove("is-hidden");
    });
    pop?.querySelector("[data-goto-magpie]")?.addEventListener("click", () => {
      pop.classList.add("is-hidden");
      ctx.open();
    });
  }

  return {
    render: renderTelemetryCapsule,
    get stamp() {
      return state.fetchedAtMs;
    },
  };
}
