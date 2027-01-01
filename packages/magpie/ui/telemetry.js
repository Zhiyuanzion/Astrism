import { escapeHtml } from "astrism/scripts/store.js";
import { formatRelativeCountdown, isQuotaResetPending } from "astrism/scripts/ui-utils.js";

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
    const route = String(modelId || "").replace(/^magpie:/, "")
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

    const compactProviderLabel = (it) => {
      const prov = String(it?.provider || "").toLowerCase();
      const disp = String(it?.display_name || "");
      if (prov === "agy-cli" || prov === "agy" || prov === "antigravity" || /antigravity|agy\s*cli/i.test(disp)) {
        return "AGY";
      }
      return disp || it?.provider || "";
    };
    const compactWindowLabel = (raw, fallback) => {
      const s = String(raw || fallback || "").trim();
      if (/weekly|7\s*d|7\s*day/i.test(s)) return "7D";
      if (/5\s*h|5\s*hour/i.test(s)) return "5H";
      return s;
    };

    const pPending = primary ? isQuotaResetPending(primary.reset_at, nowMs) : false;
    const pPct = primary ? (pPending ? 100 : Number(primary.remaining_pct)) : item.min_remaining_pct;
    const pLevel = pPct != null && pPct <= 10 ? "is-danger" : pPct != null && pPct <= 25 ? "is-warn" : "";
    const pLabel = compactWindowLabel(primary?.label, "5H");

    const sPending = secondary ? isQuotaResetPending(secondary.reset_at, nowMs) : false;
    const sPct = secondary ? (sPending ? 100 : Number(secondary.remaining_pct)) : null;
    const sLabel = compactWindowLabel(secondary?.label, "7D");

    const capsuleProvider = compactProviderLabel(item);

    hostEl.innerHTML = `
      <button type="button" class="composer-telemetry-capsule" title="${escapeHtml(`${item.display_name || item.provider} (${item.account}) · 点击查看明细`)}">
        <span class="telemetry-dot ${pLevel}"></span>
        <span class="telemetry-provider">${escapeHtml(capsuleProvider)}</span>
        ${
          pPct != null
            ? `<span class="telemetry-sep"></span>
               <span class="telemetry-val ${pLevel}">${escapeHtml(pLabel)} ${pPct.toFixed(0)}%</span>`
            : ""
        }
        ${
          sPct != null
            ? `<span class="telemetry-sep telemetry-secondary"></span>
               <span class="telemetry-val telemetry-secondary">${escapeHtml(sLabel)} ${sPct.toFixed(0)}%</span>`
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

  const DOCK_SCALE_KEY = "astrism.quotaDockScale";
  const DOCK_PREFS_KEY = "astrism.quotaDockPrefs";
  const DEFAULT_DOCK_PREFS = {
    scale: 1,
    surface: "glass", // blend | glass | card | contrast
    layout: "auto",   // auto | single | stacked
    windows: "both",  // both | 5h | 7d
    hiddenProviders: [],
  };

  function clampScale(v) {
    const n = Number(v);
    if (!Number.isFinite(n)) return 1;
    return Math.min(1.85, Math.max(0.75, +n.toFixed(2)));
  }

  function readDockPrefs() {
    let legacyScale = 1;
    try {
      const rawLegacy = Number(localStorage.getItem(DOCK_SCALE_KEY));
      if (Number.isFinite(rawLegacy)) legacyScale = clampScale(rawLegacy);
    } catch {}
    try {
      const raw = localStorage.getItem(DOCK_PREFS_KEY);
      if (raw) {
        const parsed = JSON.parse(raw);
        return {
          scale: clampScale(parsed?.scale ?? legacyScale),
          surface: ["blend", "glass", "card", "contrast"].includes(parsed?.surface) ? parsed.surface : DEFAULT_DOCK_PREFS.surface,
          layout: ["auto", "single", "stacked"].includes(parsed?.layout) ? parsed.layout : DEFAULT_DOCK_PREFS.layout,
          windows: ["both", "5h", "7d"].includes(parsed?.windows) ? parsed.windows : DEFAULT_DOCK_PREFS.windows,
          hiddenProviders: Array.isArray(parsed?.hiddenProviders)
            ? parsed.hiddenProviders.map((x) => String(x)).filter(Boolean)
            : [],
        };
      }
    } catch {}
    return { ...DEFAULT_DOCK_PREFS, hiddenProviders: [], scale: legacyScale };
  }

  function writeDockPrefs(next) {
    const merged = { ...readDockPrefs(), ...next };
    merged.scale = clampScale(merged.scale);
    try {
      localStorage.setItem(DOCK_PREFS_KEY, JSON.stringify(merged));
      localStorage.setItem(DOCK_SCALE_KEY, merged.scale.toFixed(2));
    } catch {}
    return merged;
  }

  let activeDockMenu = null;
  function closeDockMenu() {
    if (activeDockMenu) {
      activeDockMenu.remove();
      activeDockMenu = null;
    }
  }

  function syncDockLayout(hostEl) {
    if (!hostEl || hostEl.hidden) return;
    const prefs = readDockPrefs();
    hostEl.dataset.surface = prefs.surface;
    hostEl.dataset.windows = prefs.windows;
    hostEl.style.setProperty("--quota-scale", prefs.scale.toFixed(2));

    const rows = hostEl.querySelectorAll(".quota-dock-row:not(.is-offline)");
    if (rows.length < 2) {
      hostEl.dataset.layout = "stacked";
      return;
    }
    if (prefs.layout === "single" || prefs.layout === "stacked") {
      hostEl.dataset.layout = prefs.layout;
      return;
    }
    // Auto mode: fit onto a single horizontal row when width allows, otherwise stack into 2 aligned rows.
    hostEl.dataset.layout = "single";
    const fitsSingle = hostEl.scrollWidth <= hostEl.clientWidth + 1;
    if (!fitsSingle) {
      hostEl.dataset.layout = "stacked";
    }
  }

  function openDockContextMenu(hostEl, clientX, clientY) {
    closeDockMenu();
    const prefs = readDockPrefs();
    const menu = document.createElement("div");
    menu.className = "quota-dock-menu";
    menu.setAttribute("role", "menu");

    const surfaceItems = [
      { id: "blend", label: "透明融入（与背景齐平）" },
      { id: "glass", label: "轻毛玻璃（默认）" },
      { id: "card", label: "清晰卡片（明显区分）" },
      { id: "contrast", label: "高对比实体" },
    ];
    const layoutItems = [
      { id: "auto", label: "自动（能一行就一行）" },
      { id: "single", label: "始终单行" },
      { id: "stacked", label: "始终两行对齐" },
    ];
    const windowItems = [
      { id: "both", label: "显示 5H + 7D" },
      { id: "5h", label: "仅显示 5H" },
      { id: "7d", label: "仅显示 7D" },
    ];

    const renderGroup = (title, kind, list, activeId) => `
      <div class="quota-menu-section">${title}</div>
      ${list
        .map(
          (it) => `<button type="button" class="quota-menu-item ${it.id === activeId ? "is-active" : ""}" data-kind="${kind}" data-val="${it.id}">
            <span class="quota-menu-check">${it.id === activeId ? "✓" : ""}</span>
            <span>${it.label}</span>
          </button>`,
        )
        .join("")}
    `;

    const allProviders = Array.isArray(hostEl._allDockLabels) ? hostEl._allDockLabels : [];
    const hiddenSet = new Set(prefs.hiddenProviders || []);
    const providerSection = allProviders.length
      ? `
      <div class="quota-menu-section">显示供应商（可多选）</div>
      ${allProviders
        .map((p) => {
          const shown = !hiddenSet.has(p.label);
          const text = p.fullName && p.fullName !== p.label ? `${p.label} · ${p.fullName}` : p.label;
          return `<button type="button" class="quota-menu-item ${shown ? "is-active" : ""}" data-kind="provider" data-val="${escapeHtml(p.label)}">
            <span class="quota-menu-check">${shown ? "✓" : ""}</span>
            <span>${escapeHtml(text)}</span>
          </button>`;
        })
        .join("")}
      <div class="quota-menu-sep"></div>`
      : "";

    menu.innerHTML = `
      ${providerSection}
      ${renderGroup("与背景区分度", "surface", surfaceItems, prefs.surface)}
      <div class="quota-menu-sep"></div>
      ${renderGroup("排列方式", "layout", layoutItems, prefs.layout)}
      <div class="quota-menu-sep"></div>
      ${renderGroup("显示维度", "windows", windowItems, prefs.windows)}
      <div class="quota-menu-sep"></div>
      <div class="quota-menu-section">字号缩放 (${Math.round(prefs.scale * 100)}%)</div>
      <div class="quota-menu-scale-row">
        <button type="button" class="quota-menu-chip" data-kind="scale" data-val="down">缩小 -</button>
        <button type="button" class="quota-menu-chip" data-kind="scale" data-val="reset">100%</button>
        <button type="button" class="quota-menu-chip" data-kind="scale" data-val="up">放大 +</button>
      </div>
      <div class="quota-menu-sep"></div>
      <button type="button" class="quota-menu-item" data-kind="action" data-val="open">
        <span class="quota-menu-check"></span>
        <span>打开 Magpie 额度面板</span>
      </button>
    `;

    menu.addEventListener("click", (e) => {
      const btn = e.target.closest("button[data-kind]");
      if (!btn) return;
      e.stopPropagation();
      const { kind, val } = btn.dataset;
      if (kind === "provider") {
        const curHidden = new Set(readDockPrefs().hiddenProviders || []);
        if (curHidden.has(val)) curHidden.delete(val);
        else curHidden.add(val);
        writeDockPrefs({ hiddenProviders: Array.from(curHidden) });
        const nowShown = !curHidden.has(val);
        btn.classList.toggle("is-active", nowShown);
        const chk = btn.querySelector(".quota-menu-check");
        if (chk) chk.textContent = nowShown ? "✓" : "";
        renderQuotaDock(hostEl);
        return;
      } else if (kind === "surface") {
        writeDockPrefs({ surface: val });
        syncDockLayout(hostEl);
      } else if (kind === "layout") {
        writeDockPrefs({ layout: val });
        syncDockLayout(hostEl);
      } else if (kind === "windows") {
        writeDockPrefs({ windows: val });
        renderQuotaDock(hostEl);
      } else if (kind === "scale") {
        const cur = readDockPrefs().scale;
        const nextScale = val === "reset" ? 1 : clampScale(cur + (val === "up" ? 0.08 : -0.08));
        writeDockPrefs({ scale: nextScale });
        syncDockLayout(hostEl);
      } else if (kind === "action" && val === "open") {
        ctx.open();
      }
      closeDockMenu();
    });

    document.body.appendChild(menu);
    activeDockMenu = menu;

    const rect = menu.getBoundingClientRect();
    const pad = 8;
    const left = Math.min(Math.max(pad, clientX), Math.max(pad, window.innerWidth - rect.width - pad));
    const top = Math.min(Math.max(pad, clientY - rect.height), Math.max(pad, window.innerHeight - rect.height - pad));
    menu.style.left = `${left}px`;
    menu.style.top = `${top}px`;

    const onOutside = (ev) => {
      if (!menu.contains(ev.target)) {
        closeDockMenu();
        cleanup();
      }
    };
    const onKey = (ev) => {
      if (ev.key === "Escape") {
        closeDockMenu();
        cleanup();
      }
    };
    const cleanup = () => {
      window.removeEventListener("mousedown", onOutside, true);
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("resize", closeDockMenu);
    };
    setTimeout(() => {
      window.addEventListener("mousedown", onOutside, true);
      window.addEventListener("keydown", onKey, true);
      window.addEventListener("resize", closeDockMenu, { once: true });
    }, 0);
  }

  function bindDockInteractions(hostEl) {
    const prefs = readDockPrefs();
    hostEl.style.setProperty("--quota-scale", prefs.scale.toFixed(2));
    hostEl.dataset.surface = prefs.surface;
    hostEl.title = "左键打开 Magpie 明细 · 右键自定义背景/排版 · 滚轮缩放";
    if (hostEl.dataset.quotaBound === "1") return;
    hostEl.dataset.quotaBound = "1";

    hostEl.addEventListener(
      "wheel",
      (e) => {
        if (!e.deltaY) return;
        e.preventDefault();
        e.stopPropagation();
        const dir = e.deltaY < 0 ? 1 : -1;
        const cur = readDockPrefs().scale;
        writeDockPrefs({ scale: clampScale(cur + dir * 0.08) });
        syncDockLayout(hostEl);
      },
      { passive: false },
    );

    hostEl.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      e.stopPropagation();
      openDockContextMenu(hostEl, e.clientX, e.clientY);
    });

    if (typeof ResizeObserver !== "undefined") {
      let raf = 0;
      const ro = new ResizeObserver(() => {
        if (!raf) {
          raf = requestAnimationFrame(() => {
            raf = 0;
            syncDockLayout(hostEl);
          });
        }
      });
      ro.observe(hostEl);
    }
  }

  function renderQuotaDock(hostEl) {
    if (!hostEl) return;
    bindDockInteractions(hostEl);
    const prefs = readDockPrefs();
    if (!state.online) {
      hostEl.hidden = false;
      hostEl.innerHTML = `<span class="quota-dock-row is-offline"><span class="quota-dock-lead"><span class="quota-dock-dot is-offline"></span><span class="quota-dock-name">额度离线</span></span></span>`;
      hostEl.onclick = () => ctx.open();
      syncDockLayout(hostEl);
      return;
    }
    const items = (state.items || []).filter((it) => it.enabled !== false && !it.error);
    const shortDockLabel = (it) => {
      const prov = String(it?.provider || "").toLowerCase();
      if (/^(codex|chatgpt|openai)$/.test(prov)) return "GPT";
      if (/^(agy-cli|agy|antigravity)$/.test(prov)) return "AGY";
      if (/^(claude|anthropic)$/.test(prov)) return "CLD";
      if (/deepseek/.test(prov)) return "DS";
      if (/qwen/.test(prov)) return "QWN";
      if (/glm|zhipu/.test(prov)) return "GLM";
      return String(it?.display_name || it?.provider || "").slice(0, 6).toUpperCase();
    };
    const grouped = new Map();
    for (const it of items) {
      const label = shortDockLabel(it);
      if (!label) continue;
      const prev = grouped.get(label);
      if (!prev || (it.min_remaining_pct ?? 999) < (prev.min_remaining_pct ?? 999)) {
        grouped.set(label, it);
      }
    }
    const priority = ["GPT", "AGY", "CLD", "QWN", "GLM", "DS"];
    const allSlots = Array.from(grouped.entries())
      .sort(([a], [b]) => {
        const ia = priority.indexOf(a);
        const ib = priority.indexOf(b);
        if (ia !== -1 || ib !== -1) return (ia === -1 ? 99 : ia) - (ib === -1 ? 99 : ib);
        return a.localeCompare(b);
      })
      .map(([label, item]) => ({ label, item }));
    hostEl._allDockLabels = allSlots.map(({ label, item }) => ({
      label,
      fullName: String(item?.display_name || item?.provider || label),
    }));

    if (!allSlots.length) {
      hostEl.hidden = true;
      hostEl.replaceChildren();
      return;
    }
    const hiddenSet = new Set(prefs.hiddenProviders || []);
    const slots = allSlots.filter(({ label }) => !hiddenSet.has(label));
    if (!slots.length) {
      hostEl.hidden = false;
      hostEl.innerHTML = `<span class="quota-dock-row is-offline"><span class="quota-dock-lead"><span class="quota-dock-name">已隐藏全部 · 右键选择供应商</span></span></span>`;
      hostEl.onclick = () => ctx.open();
      syncDockLayout(hostEl);
      return;
    }

    const nowMs = Date.now();
    const levelClass = (pct) =>
      pct == null ? "is-offline" : pct <= 10 ? "is-danger" : pct <= 25 ? "is-warn" : "is-ok";
    const pctText = (w) => {
      if (!w || w.remaining_pct == null) return null;
      const pend = isQuotaResetPending(w.reset_at, nowMs);
      return pend ? 100 : Number(w.remaining_pct);
    };
    const pickWindow = (it, re) => {
      const all = Array.isArray(it.windows) ? it.windows : [];
      const found = all.find((w) => !w.aside && w.remaining_pct != null && re.test(`${w.label || ""} ${w.name || ""}`));
      if (found) return found;
      return all.find((w) => w.remaining_pct != null && re.test(`${w.label || ""} ${w.name || ""}`)) || null;
    };

    const show5h = prefs.windows !== "7d";
    const show7d = prefs.windows !== "5h";

    hostEl.hidden = false;
    hostEl.innerHTML = slots
      .map(({ label, item }) => {
        if (item.kind === "limit") {
          const remaining = item.min_remaining_pct;
          const amount = item.raw?.remaining || "";
          return `<span class="quota-dock-row" title="${escapeHtml(amount)}">
            <span class="quota-dock-lead">
              <span class="quota-dock-dot ${levelClass(remaining)}"></span>
              <span class="quota-dock-name">${escapeHtml(label)}</span>
            </span>
            <span class="quota-dock-metric">
              <span class="quota-dock-val ${levelClass(remaining)}">${escapeHtml(amount)} · ${remaining.toFixed(0)}%</span>
            </span>
          </span>`;
        }
        const w5 = item.window_5h || pickWindow(item, /5\s*h|5\s*hour/i);
        const w7 = item.window_weekly || pickWindow(item, /weekly|7\s*d|7\s*day/i);
        const p5 = pctText(w5);
        const p7 = pctText(w7);
        const minPct = item.min_remaining_pct ?? Math.min(...[p5, p7].filter((v) => v != null));
        const dotCls = levelClass(Number.isFinite(minPct) ? minPct : null);
        return `<span class="quota-dock-row">
          <span class="quota-dock-lead">
            <span class="quota-dock-dot ${dotCls}"></span>
            <span class="quota-dock-name">${escapeHtml(label)}</span>
          </span>
          ${
            show5h
              ? `<span class="quota-dock-metric">${
                  p5 != null
                    ? `<span class="quota-dock-win">5H</span><span class="quota-dock-val ${levelClass(p5)}">${p5.toFixed(0)}%</span>`
                    : ""
                }</span>`
              : ""
          }
          ${
            show7d
              ? `<span class="quota-dock-metric">${
                  p7 != null
                    ? `<span class="quota-dock-win">7D</span><span class="quota-dock-val ${levelClass(p7)}">${p7.toFixed(0)}%</span>`
                    : ""
                }</span>`
              : ""
          }
        </span>`;
      })
      .join("");
    hostEl.onclick = () => ctx.open();
    syncDockLayout(hostEl);
  }

  return {
    render: renderTelemetryCapsule,
    renderDock: renderQuotaDock,
    get stamp() {
      return state.fetchedAtMs;
    },
  };
}
