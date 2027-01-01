// Antigravity (agy) model picker adapter:
// 1. Groups embedded-effort variants into single flat model entries.
// 2. Renders a Periodic Table of Gemini model picker with Orchestrator & Claude arranged in a dedicated bottom dock.
// 3. Renders dual Plan + Execute model & effort sliders when an Orchestrator model is selected.
import { mountPopoverSelect } from "astrism/scripts/popover-select.js";

const EMBEDDED_EFFORT_ORDER = ["off", "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra"];
const EMBEDDED_EFFORT_DISPLAY = {
  off: "Off",
  none: "None",
  minimal: "Minimal",
  low: "Low",
  medium: "Medium",
  high: "High",
  xhigh: "XHigh",
  max: "Max",
  ultra: "Ultra",
};
const DEFAULT_ORCH_LEVELS = ["low", "medium", "high", "xhigh"];

// Reuse the host orbit's supported levels, pointer capture and keyboard controls.
// Only the presentation belongs to this adapter; colour comes from the same
// periodic element palette as the model tile.
const ORBIT_STOP_VALUES = ["low", "medium", "high", "xhigh", "max", "ultra"];
const ORBIT_STOP_LABELS = ["低", "中", "高", "极高", "Max", "Ultra"];
let particleUid = 0;

function particleMarkup(rank) {
  const uid = "agy-particle-" + ++particleUid;
  const rings = Array.from({length: rank}, (_, i) => {
    const angle = -44 + i * 36;
    return `<ellipse cx="24" cy="24" rx="${18 + i * .45}" ry="${6 + i * 1.4}" transform="rotate(${angle} 24 24)" opacity="${Math.max(.22, .82 - i * .16)}"/>`;
  }).join("");
  const sparks = Array.from({length: rank}, (_, i) => {
    const angle = (i * 137.5 - 54) * Math.PI / 180;
    return `<circle cx="${(24 + 19 * Math.cos(angle)).toFixed(2)}" cy="${(24 + 19 * Math.sin(angle)).toFixed(2)}" r="${i % 2 ? 1 : 1.5}" class="agy-particle-spark" style="--spark-delay:${i * -.38}s"/>`;
  }).join("");
  return `<defs><radialGradient id="${uid}" cx="32%" cy="27%" r="78%"><stop offset="0" stop-color="white"/><stop offset=".42" stop-color="var(--agy-particle-hi)"/><stop offset="1" stop-color="var(--agy-particle-accent)"/></radialGradient></defs>
    <g class="agy-particle-rings" fill="none" stroke="currentColor" stroke-width="1.25">${rings}</g>
    <circle class="agy-particle-core" cx="24" cy="24" r="${8 + Math.min(rank, 3) * .8}" fill="url(#${uid})" stroke="white" stroke-opacity=".62" stroke-width=".85"/>
    <g fill="currentColor" stroke="none">${sparks}</g>`;
}

function mountAgyParticleOrbit(host, options) {
  const orbit = options.mountOrbit(host, options);
  host.classList.add("agy-particle-effort");
  const heading = host.querySelector(".aureole-effort-head > span:first-child");
  if (heading) heading.insertAdjacentHTML("afterbegin", '<svg class="agy-energy-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><ellipse cx="12" cy="12" rx="10" ry="4.3"/><ellipse cx="12" cy="12" rx="10" ry="4.3" transform="rotate(60 12 12)"/><ellipse cx="12" cy="12" rx="10" ry="4.3" transform="rotate(120 12 12)"/><circle cx="12" cy="12" r="1.6" fill="currentColor" stroke="none"/></svg>');
  const stopButtons = [...host.querySelectorAll("[data-orbit-index]")];
  stopButtons.forEach((btn, idx) => {
    const level = ORBIT_STOP_VALUES[idx];
    if (!level) return;
    btn.dataset.agyRank = String(idx);
    const label = document.createElement("span");
    label.className = "agy-energy-label";
    label.textContent = `n=${idx + 1} · ${ORBIT_STOP_LABELS[idx]}`;
    label.setAttribute("aria-hidden", "true");
    btn.append(label);
    const svgEl = btn.querySelector("svg");
    if (svgEl) {
      svgEl.classList.add("agy-particle-thumb");
      svgEl.setAttribute("viewBox", "0 0 48 48");
      svgEl.innerHTML = particleMarkup(idx);
    }
    const wave = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    wave.setAttribute("class", "agy-particle-wave");
    wave.setAttribute("viewBox", "0 0 102 28");
    wave.setAttribute("aria-hidden", "true");
    wave.innerHTML = '<path d="M0 14 Q23 14 34 14 T50 14 Q56 4 64 14 T80 14 T96 14 L102 14"/>' +
      '<path d="M0 14 Q34 14 50 14 Q57 24 64 14 T80 14 T96 14 L102 14"/>';
    btn.append(wave);
  });

  return {
    paint(next) {
      const tone = matchPeriodicElement({option:{value:next.model, label:next.modelLabel}})?.tone;
      host.dataset.agyTone = tone || (isClaudeModel(next.model, next.modelLabel) ? "amber" : "indigo");
      orbit.paint(next);
      // Host owns selection and keyboard/drag behavior. The accessible label
      // names the actual provider effort rather than the generic celestial icon.
      stopButtons.forEach((btn, idx) => {
        const level = ORBIT_STOP_VALUES[idx];
        if (!level) return;
        const label = EMBEDDED_EFFORT_DISPLAY[level];
        btn.setAttribute("aria-label", label);
        btn.title = label;
      });
    },
  };
}

// First 5 periods of the periodic table (1 H .. 54 Xe).
// Row 5 fades softly at the bottom unless an element in it is active/available.
const PERIODIC_ELEMENTS = [
  [1, "H", "Hydrogen", 1, 1, "azure"],
  [2, "He", "Helium", 1, 18, "teal"],
  [3, "Li", "Lithium", 2, 1, "indigo"],
  [4, "Be", "Beryllium", 2, 2, "cyan"],
  [5, "B", "Boron", 2, 13, "emerald"],
  [6, "C", "Carbon", 2, 14, "violet"],
  [7, "N", "Nitrogen", 2, 15, "azure"],
  [8, "O", "Oxygen", 2, 16, "rose"],
  [9, "F", "Fluorine", 2, 17, "amber"],
  [10, "Ne", "Neon", 2, 18, "coral"],
  [11, "Na", "Sodium", 3, 1, "indigo"],
  [12, "Mg", "Magnesium", 3, 2, "cyan"],
  [13, "Al", "Aluminum", 3, 13, "slate"],
  [14, "Si", "Silicon", 3, 14, "violet"],
  [15, "P", "Phosphorus", 3, 15, "amber"],
  [16, "S", "Sulfur", 3, 16, "amber"],
  [17, "Cl", "Chlorine", 3, 17, "emerald"],
  [18, "Ar", "Argon", 3, 18, "indigo"],
  [19, "K", "Potassium", 4, 1, "violet"],
  [20, "Ca", "Calcium", 4, 2, "cyan"],
  [21, "Sc", "Scandium", 4, 3, "slate"],
  [22, "Ti", "Titanium", 4, 4, "cyan"],
  [23, "V", "Vanadium", 4, 5, "indigo"],
  [24, "Cr", "Chromium", 4, 6, "azure"],
  [25, "Mn", "Manganese", 4, 7, "rose"],
  [26, "Fe", "Iron", 4, 8, "amber"],
  [27, "Co", "Cobalt", 4, 9, "azure"],
  [28, "Ni", "Nickel", 4, 10, "teal"],
  [29, "Cu", "Copper", 4, 11, "coral"],
  [30, "Zn", "Zinc", 4, 12, "slate"],
  [31, "Ga", "Gallium", 4, 13, "teal"],
  [32, "Ge", "Germanium", 4, 14, "violet"],
  [33, "As", "Arsenic", 4, 15, "emerald"],
  [34, "Se", "Selenium", 4, 16, "coral"],
  [35, "Br", "Bromine", 4, 17, "rose"],
  [36, "Kr", "Krypton", 4, 18, "indigo"],
  [37, "Rb", "Rubidium", 5, 1, "violet"],
  [38, "Sr", "Strontium", 5, 2, "cyan"],
  [39, "Y", "Yttrium", 5, 3, "slate"],
  [40, "Zr", "Zirconium", 5, 4, "cyan"],
  [41, "Nb", "Niobium", 5, 5, "indigo"],
  [42, "Mo", "Molybdenum", 5, 6, "azure"],
  [43, "Tc", "Technetium", 5, 7, "teal"],
  [44, "Ru", "Ruthenium", 5, 8, "violet"],
  [45, "Rh", "Rhodium", 5, 9, "rose"],
  [46, "Pd", "Palladium", 5, 10, "slate"],
  [47, "Ag", "Silver", 5, 11, "cyan"],
  [48, "Cd", "Cadmium", 5, 12, "amber"],
  [49, "In", "Indium", 5, 13, "indigo"],
  [50, "Sn", "Tin", 5, 14, "slate"],
  [51, "Sb", "Antimony", 5, 15, "violet"],
  [52, "Te", "Tellurium", 5, 16, "teal"],
  [53, "I", "Iodine", 5, 17, "rose"],
  [54, "Xe", "Xenon", 5, 18, "azure"],
].map(([z, sym, name, row, col, tone]) => ({
  z,
  sym,
  name,
  row,
  col,
  tone,
  re: new RegExp(`\\b${name === "Aluminum" ? "alumin(?:um|ium)" : name}\\b`, "i"),
}));

const CLAUDE_MODEL_RE = /\b(claude|opus|sonnet|haiku)\b/i;

export function isOrchestratorModel(modelId, label = "") {
  const id = String(modelId || "").toLowerCase();
  const text = String(label || "").toLowerCase();
  return id.includes("orchestrator") || text.startsWith("orchestrator");
}

function isClaudeModel(modelId, label = "") {
  return CLAUDE_MODEL_RE.test(`${modelId || ""} ${label || ""}`);
}

function matchPeriodicElement(entry) {
  const raw = entry.grouped
    ? `${entry.baseLabel} ${entry.baseId}`
    : `${entry.option?.label || ""} ${entry.option?.value || ""}`;
  if (isOrchestratorModel(raw, raw) || isClaudeModel(raw, raw)) return null;
  const normalized = raw.replace(/[-_/]+/g, " ");
  for (const el of PERIODIC_ELEMENTS) {
    if (el.re.test(normalized)) return el;
  }
  return null;
}

function entryDisplayInfo(entry, currentModel, configuredModel) {
  if (entry.grouped) {
    const activeVariant = entry.variants.find((v) => v.value === currentModel);
    const defaultVariant =
      activeVariant ||
      entry.variants.find((v) => v.value === configuredModel) ||
      entry.variants.find((v) => v.effortKey === "medium") ||
      entry.variants[0];
    return {
      title: entry.baseLabel,
      value: defaultVariant.value,
      effortLabel: defaultVariant.effortLabel,
      sub: entry.sub || "",
      active: Boolean(activeVariant),
      isDefault: entry.variants.some((v) => v.value === configuredModel),
      grouped: true,
    };
  }
  const o = entry.option;
  const active = o.value === currentModel || (entry.isOrchestrator && isOrchestratorModel(currentModel));
  const isDefault = o.value === configuredModel || (entry.isOrchestrator && isOrchestratorModel(configuredModel));
  return {
    title: o.label || o.value,
    value: o.value,
    effortLabel: "",
    sub: o.sub || "",
    active,
    isDefault,
    grouped: false,
  };
}

function claudeBadgeSymbol(title, value) {
  const text = `${title} ${value}`.toLowerCase();
  if (text.includes("opus")) return { code: "Op", tag: "Opus" };
  if (text.includes("sonnet")) return { code: "So", tag: "Sonnet" };
  if (text.includes("haiku")) return { code: "Ha", tag: "Haiku" };
  return { code: "Cl", tag: "Claude" };
}

export function parseEmbeddedEffortOption(option) {
  const rawLabel = String(option?.label || option?.value || "").trim();
  const rawValue = String(option?.value || "").trim();
  if (isOrchestratorModel(rawValue, rawLabel)) return null;
  const parenMatch = rawLabel.match(/^(.*?)\s*\(([^()]+)\)\s*$/);
  if (parenMatch) {
    const baseLabel = parenMatch[1].trim() || rawLabel;
    const rawVariant = parenMatch[2].trim();
    const effortKey = rawVariant.toLowerCase();
    const isEffort = Object.prototype.hasOwnProperty.call(EMBEDDED_EFFORT_DISPLAY, effortKey);
    if (isEffort) {
      return {
        baseId: rawValue.replace(/-(off|none|minimal|low|medium|high|xhigh|max|ultra)$/i, ""),
        baseLabel,
        effortKey,
        effortLabel: EMBEDDED_EFFORT_DISPLAY[effortKey],
        isEffort: true,
      };
    }
  }
  const idMatch = rawValue.match(/^(.*?)-(off|none|minimal|low|medium|high|xhigh|max|ultra)$/i);
  if (idMatch) {
    const effortKey = idMatch[2].toLowerCase();
    return {
      baseId: idMatch[1],
      baseLabel: rawLabel,
      effortKey,
      effortLabel: EMBEDDED_EFFORT_DISPLAY[effortKey] || idMatch[2],
      isEffort: true,
    };
  }
  return null;
}

export function groupEmbeddedModelOptions(options) {
  const groups = [];
  const byBase = new Map();
  const orchOptions = options.filter((opt) => isOrchestratorModel(opt?.value, opt?.label));
  const primaryOrch = orchOptions.find((opt) => String(opt.value || "").trim().toLowerCase() === "orchestrator") || orchOptions[0] || null;
  let orchInserted = false;
  for (const opt of options) {
    if (isOrchestratorModel(opt?.value, opt?.label)) {
      if (!orchInserted && primaryOrch) {
        orchInserted = true;
        groups.push({
          grouped: false,
          isOrchestrator: true,
          option: {
            ...primaryOrch,
            label: "Orchestrator",
            sub: "规划 + 执行",
          },
        });
      }
      continue;
    }
    const parsed = parseEmbeddedEffortOption(opt);
    if (!parsed) {
      groups.push({ grouped: false, option: opt });
      continue;
    }
    const key = parsed.baseLabel.toLowerCase();
    let grp = byBase.get(key);
    if (!grp) {
      grp = {
        grouped: true,
        baseId: parsed.baseId,
        baseLabel: parsed.baseLabel,
        sub: opt.sub || "",
        isEffort: true,
        variants: [],
      };
      byBase.set(key, grp);
      groups.push(grp);
    }
    grp.variants.push({ ...opt, effortKey: parsed.effortKey, effortLabel: parsed.effortLabel });
  }
  return groups.map((g) => {
    if (!g.grouped) return g;
    if (g.variants.length <= 1) return { grouped: false, option: g.variants[0] };
    g.variants.sort((a, b) => {
      const ia = EMBEDDED_EFFORT_ORDER.indexOf(a.effortKey);
      const ib = EMBEDDED_EFFORT_ORDER.indexOf(b.effortKey);
      return (ia === -1 ? 99 : ia) - (ib === -1 ? 99 : ib);
    });
    return g;
  });
}

function baseFamiliesFromOptions(options) {
  const grouped = groupEmbeddedModelOptions(options);
  const families = [];
  const seen = new Set();
  for (const entry of grouped) {
    if (entry.grouped) {
      if (seen.has(entry.baseId)) continue;
      seen.add(entry.baseId);
      families.push({
        id: entry.baseId,
        label: entry.baseLabel,
        levels: entry.variants.map((v) => v.effortKey),
      });
    } else if (!isOrchestratorModel(entry.option.value, entry.option.label)) {
      const parsed = parseEmbeddedEffortOption(entry.option);
      const id = String(parsed?.baseId || entry.option.value || "").trim();
      if (!id || seen.has(id)) continue;
      seen.add(id);
      const levels = Array.isArray(entry.option.thinking) && entry.option.thinking.length
        ? entry.option.thinking
        : DEFAULT_ORCH_LEVELS;
      families.push({
        id,
        label: String(parsed?.baseLabel || entry.option.label || id).trim(),
        levels,
      });
    }
  }
  return families;
}

const ORCH_PLAN_RE = /\b(neon|carbon|opus)\b/i;
const ORCH_EXEC_RE = /\b(neon|helium|hydrogen|sonnet)\b/i;

function filterOrchFamilies(families, role) {
  const re = role === "plan" ? ORCH_PLAN_RE : ORCH_EXEC_RE;
  const matched = families.filter((f) => re.test(`${f.id} ${f.label}`));
  return matched.length ? matched : families;
}

function defaultOrchFamily(modelId, families, role) {
  const scoped = filterOrchFamilies(families, role);
  if (!scoped.length) return { id: role === "plan" ? "gemini-4-neon" : "gemini-4-helium", label: role === "plan" ? "Gemini Neon" : "Gemini Helium", levels: DEFAULT_ORCH_LEVELS };
  const id = String(modelId || "").toLowerCase();
  const find = (pat) => scoped.find((f) => f.id.toLowerCase().includes(pat) || f.label.toLowerCase().includes(pat));
  if (role === "plan") {
    if (id.includes("carbon")) return find("carbon") || scoped[0];
    return find("neon") || find("carbon") || scoped[0];
  }
  return find("helium") || find("hydrogen") || find("neon") || scoped[0];
}

export function parseOrchestratorThinking(thinking, modelId, options = []) {
  const families = baseFamiliesFromOptions(options);
  const defPlan = defaultOrchFamily(modelId, families, "plan");
  const defExec = defaultOrchFamily(modelId, families, "exec");
  const state = {
    planModel: defPlan.id,
    planEffort: defPlan.levels.includes("medium") ? "medium" : (defPlan.levels.includes("high") ? "high" : (defPlan.levels[0] || "medium")),
    execModel: defExec.id,
    execEffort: defExec.levels.includes("high") ? "high" : (defExec.levels.includes("medium") ? "medium" : (defExec.levels[0] || "high")),
  };
  const raw = String(thinking || "").trim();
  if (raw) {
    for (const part of raw.split(";")) {
      const trimmed = part.trim();
      const match = trimmed.match(/^(plan|exec)=([^:]+):([a-z0-9_-]+)$/i);
      if (!match) continue;
      const [, role, m, e] = match;
      const eff = e.toLowerCase();
      if (role.toLowerCase() === "plan") {
        state.planModel = m.trim();
        state.planEffort = eff;
      } else {
        state.execModel = m.trim();
        state.execEffort = eff;
      }
    }
  }
  const planList = filterOrchFamilies(families, "plan");
  const execList = filterOrchFamilies(families, "exec");
  if (planList.length && !planList.some((f) => f.id === state.planModel)) {
    state.planModel = defPlan.id;
  }
  if (execList.length && !execList.some((f) => f.id === state.execModel)) {
    state.execModel = defExec.id;
  }
  return { ...state, families };
}

export function serializeOrchestratorThinking({ planModel, planEffort, execModel, execEffort }) {
  return `plan=${planModel}:${planEffort};exec=${execModel}:${execEffort}`;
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

function entryKey(entry) {
  return entry.isOrchestrator
    ? "__orch__"
    : entry.grouped
      ? `grp:${entry.baseLabel.toLowerCase()}`
      : `opt:${entry.option?.value || ""}`;
}

function fitPeriodicPopover(menu) {
  if (!menu?.classList?.contains?.("agy-periodic-popover") || typeof menu.closest !== "function") return;
  const host = menu.parentElement;
  const stage = menu.closest(".new-chat-stage, .chat-stage, .herdr-chat-main, .herdr-chat, main");
  if (!stage || !host) return;
  const stageRect = stage.getBoundingClientRect();
  const hostRect = host.getBoundingClientRect();
  if (stageRect.width <= 0) return;

  // Compute available width from the popover's left anchor to the right edge of the chat column.
  const leftAnchor = Math.max(stageRect.left + 10, hostRect.left);
  const availFromAnchor = stageRect.right - leftAnchor - 12;
  const maxStageW = stageRect.width - 24;
  const targetW = Math.floor(Math.max(320, Math.min(620, availFromAnchor > 340 ? availFromAnchor : maxStageW)));

  menu.style.width = `${targetW}px`;
  // If anchor is too close to the right edge, shift menu left so it stays fully inside stage.
  const overflowRight = (hostRect.left + targetW) - (stageRect.right - 12);
  if (overflowRight > 0) {
    const maxShift = Math.max(0, hostRect.left - (stageRect.left + 12));
    menu.style.left = `${-Math.min(overflowRight, maxShift)}px`;
  } else {
    menu.style.removeProperty("left");
  }

  const compact = targetW < 540;
  const tight = targetW < 450;
  menu.classList.toggle("is-compact-pt", compact);
  menu.classList.toggle("is-tight-pt", tight);

  const pad = tight ? 16 : compact ? 20 : 24;
  const gap = tight ? 2 : compact ? 2.5 : 3;
  const cellH = Math.max(22, Math.min(32, Math.floor((targetW - pad - 17 * gap) / 18) + 1));
  menu.style.setProperty("--agy-pt-row", `${cellH}px`);
}

export const agyPicker = {
  id: "agy",
  disableFlyout: true,
  matchesOptions: options => Array.isArray(options) && options.some(o => isOrchestratorModel(o?.value || o?.id, o?.label)),
  parseEmbeddedEffort: parseEmbeddedEffortOption,
  matchesGroup: (entry, model) => entry.isOrchestrator && isOrchestratorModel(model),
  keepOpen: isOrchestratorModel,

  mount({ menu, list }) {
    if (menu) {
      menu.classList.add("agy-periodic-popover");
      if (!menu._agyResizeBound && typeof ResizeObserver !== "undefined") {
        menu._agyResizeBound = true;
        const stage = menu.closest(".new-chat-stage, .chat-stage, .herdr-chat-main, .herdr-chat, main");
        if (stage) {
          const ro = new ResizeObserver(() => {
            if (!menu.isConnected) {
              ro.disconnect();
              return;
            }
            if (!menu.classList.contains("is-hidden")) fitPeriodicPopover(menu);
          });
          ro.observe(stage);
        }
      }
    }
    if (list && !list._agyHoverBound) {
      list._agyHoverBound = true;
      const updatePreview = (target) => {
        const previewEl = list.querySelector("[data-agy-pt-preview]");
        if (!previewEl) return;
        const card = target?.closest?.("[data-agy-preview]");
        previewEl.textContent = card?.dataset.agyPreview || previewEl.dataset.defaultPreview || "";
      };
      list.addEventListener("pointerover", (e) => updatePreview(e.target));
      list.addEventListener("focusin", (e) => updatePreview(e.target));
      list.addEventListener("pointerleave", () => {
        const previewEl = list.querySelector("[data-agy-pt-preview]");
        if (previewEl) previewEl.textContent = previewEl.dataset.defaultPreview || "";
      });
    }
    return {};
  },

  groupOptions(options) {
    return groupEmbeddedModelOptions(options);
  },

  paintModels({ menu, list, query = [], options = [], matches = [], groupedEntries = [], currentModel, configuredModel, message, countEl }) {
    if (!options.length) {
      menu?.classList.remove("agy-periodic-popover");
      if (countEl) countEl.textContent = "0";
      list.innerHTML = `<div class="account-note">${escapeText(message)}</div>`;
      return true;
    }

    const allEntries = groupEmbeddedModelOptions(options);
    const matchedKeys = new Set(groupedEntries.map(entryKey));
    const matchedIndexByKey = new Map(groupedEntries.map((e, i) => [entryKey(e), i]));
    const hasQuery = query.length > 0;

    const elementMap = new Map();
    const orchItems = [];
    const claudeItems = [];
    const otherItems = [];

    for (const entry of allEntries) {
      const key = entryKey(entry);
      const isMatched = !hasQuery || matchedKeys.has(key);
      const groupIdx = matchedIndexByKey.has(key) ? matchedIndexByKey.get(key) : -1;
      const info = entryDisplayInfo(entry, currentModel, configuredModel);
      const item = { entry, info, isMatched, groupIdx };

      if (entry.isOrchestrator) {
        orchItems.push(item);
        continue;
      }
      if (isClaudeModel(info.value, info.title)) {
        claudeItems.push(item);
        continue;
      }
      const el = matchPeriodicElement(entry);
      if (el && !elementMap.has(el.z)) {
        elementMap.set(el.z, { ...item, el });
      } else {
        otherItems.push(item);
      }
    }

    // If catalog has no periodic-table elements and no Orchestrator/Claude (e.g. generic fallback),
    // still render the periodic table if there are any Gemini elements, otherwise fall back gracefully.
    const availableElementCount = elementMap.size;
    if (availableElementCount === 0 && orchItems.length === 0 && claudeItems.length === 0) {
      menu?.classList.remove("agy-periodic-popover");
      return false;
    }

    menu?.classList.add("agy-periodic-popover");
    fitPeriodicPopover(menu);
    if (typeof requestAnimationFrame === "function") {
      requestAnimationFrame(() => fitPeriodicPopover(menu));
    }
    if (countEl) countEl.textContent = String(hasQuery ? groupedEntries.length : allEntries.length);

    if (hasQuery && !matches.length) {
      list.innerHTML = `<div class="account-note">${escapeText(message)}</div>`;
      return true;
    }

    let defaultPreview = `${availableElementCount} 个元素模型可用`;
    for (const item of [...elementMap.values(), ...orchItems, ...claudeItems, ...otherItems]) {
      if (item.info.active) {
        const eff = item.info.effortLabel ? ` · ${item.info.effortLabel}` : (item.info.sub ? ` · ${item.info.sub}` : "");
        defaultPreview = item.el
          ? `${item.el.z} ${item.el.sym} · ${item.info.title}${eff}`
          : `${item.info.title}${eff}`;
        break;
      }
    }

    const cellsHtml = PERIODIC_ELEMENTS.map((el) => {
      const bound = elementMap.get(el.z);
      const posStyle = `grid-row:${el.row};grid-column:${el.col}`;
      const fadeCls = el.row === 5 && !bound ? " is-fade" : "";
      if (!bound) {
        return `<span class="agy-pt-cell is-placeholder${fadeCls}" style="${posStyle}" aria-hidden="true">
          <span class="agy-pt-z">${el.z}</span>
          <span class="agy-pt-sym">${el.sym}</span>
        </span>`;
      }
      const { info, isMatched, groupIdx } = bound;
      const dimmed = hasQuery && !isMatched;
      const effText = info.effortLabel ? ` · ${info.effortLabel}` : "";
      const preview = `${el.z} ${el.sym} · ${info.title}${effText}`;
      const groupAttr = info.grouped && groupIdx >= 0 ? ` data-mtp-group-idx="${groupIdx}"` : "";
      return `<button type="button"
        class="agy-pt-cell is-available${info.active ? " is-active" : ""}${dimmed ? " is-dimmed" : ""}"
        style="${posStyle}"
        data-agy-tone="${el.tone}"
        data-agy-preview="${escapeAttr(preview)}"
        data-mtp-model-val="${escapeAttr(info.value)}"${groupAttr}
        aria-pressed="${info.active}"
        title="${escapeAttr(`${info.title}${effText} (${info.value})`)}"
        ${dimmed ? "disabled" : ""}>
        <span class="agy-pt-z">${el.z}</span>
        <span class="agy-pt-sym">${el.sym}</span>
        ${info.active ? '<span class="agy-pt-dot" aria-hidden="true"></span>' : ""}
      </button>`;
    }).join("");

    const renderDockCard = (item, kind) => {
      const { info, isMatched, groupIdx } = item;
      const dimmed = hasQuery && !isMatched;
      const groupAttr = info.grouped && groupIdx >= 0 ? ` data-mtp-group-idx="${groupIdx}"` : "";
      let badgeNum = "★";
      let badgeSym = "AI";
      let tone = "other";
      let subText = info.effortLabel || info.sub || "";

      if (kind === "orch") {
        badgeNum = "∞";
        badgeSym = "Or";
        tone = "orch";
        subText = "规划 + 执行";
      } else if (kind === "claude") {
        const b = claudeBadgeSymbol(info.title, info.value);
        badgeNum = "Cl";
        badgeSym = b.code;
        tone = "claude";
        subText = info.effortLabel || info.sub || b.tag;
      }

      const preview = subText ? `${info.title} · ${subText}` : info.title;
      return `<button type="button"
        class="agy-dock-card${info.active ? " is-active" : ""}${dimmed ? " is-dimmed" : ""}"
        data-agy-dock="${tone}"
        data-agy-preview="${escapeAttr(preview)}"
        data-mtp-model-val="${escapeAttr(info.value)}"${groupAttr}
        aria-pressed="${info.active}"
        title="${escapeAttr(`${info.title} (${info.value})`)}"
        ${dimmed ? "disabled" : ""}>
        <span class="agy-dock-tile" aria-hidden="true">
          <span class="agy-dock-z">${badgeNum}</span>
          <span class="agy-dock-sym">${badgeSym}</span>
        </span>
        <span class="agy-dock-body">
          <span class="agy-dock-title">${escapeText(info.title)}</span>
          ${subText ? `<span class="agy-dock-sub">${escapeText(subText)}</span>` : ""}
        </span>
        ${info.isDefault && !info.active ? '<span class="agy-dock-pill">默认</span>' : ""}
        ${info.active ? '<span class="agy-dock-check" aria-hidden="true">●</span>' : ""}
      </button>`;
    };

    const dockSections = [];
    if (orchItems.length) {
      dockSections.push(`<div class="agy-dock-group agy-dock-orch">
        <div class="agy-dock-label">Orchestrator</div>
        <div class="agy-dock-row">${orchItems.map((it) => renderDockCard(it, "orch")).join("")}</div>
      </div>`);
    }
    if (claudeItems.length) {
      dockSections.push(`<div class="agy-dock-group agy-dock-claude">
        <div class="agy-dock-label">Claude</div>
        <div class="agy-dock-row">${claudeItems.map((it) => renderDockCard(it, "claude")).join("")}</div>
      </div>`);
    }
    if (otherItems.length) {
      dockSections.push(`<div class="agy-dock-group agy-dock-other">
        <div class="agy-dock-label">其他模型</div>
        <div class="agy-dock-row">${otherItems.map((it) => renderDockCard(it, "other")).join("")}</div>
      </div>`);
    }

    list.innerHTML = `<div class="agy-pt-shell">
      <div class="agy-pt-grid" role="group" aria-label="Gemini 元素周期表模型选择器">
        <div class="agy-pt-hero">
          <div class="agy-pt-eyebrow">THE PERIODIC TABLE OF</div>
          <div class="agy-pt-brand">Gemini</div>
          <div class="agy-pt-meta">
            <span class="agy-pt-count-pill">${availableElementCount}</span>
            <span class="agy-pt-preview" data-agy-pt-preview data-default-preview="${escapeAttr(defaultPreview)}">${escapeText(defaultPreview)}</span>
          </div>
        </div>
        ${cellsHtml}
      </div>
      ${dockSections.length ? `<div class="agy-pt-dock">${dockSections.join("")}</div>` : ""}
    </div>`;

    return true;
  },

  mountEffort(host, options) {
    return mountAgyParticleOrbit(host, options);
  },

  matchModel(models, modelId) {
    return models.find((m) => m.label === modelId || m.id === modelId) || null;
  },

  normalizeChoice(model, thinking, options = []) {
    if (isOrchestratorModel(model)) {
      const parsed = parseOrchestratorThinking(thinking, model, options);
      return { model, thinking: serializeOrchestratorThinking(parsed) };
    }
    const opt = options.find((o) => o.value === model);
    if (opt && parseEmbeddedEffortOption(opt)) {
      return { model, thinking: null };
    }
    return { model, thinking: thinking || null };
  },

  formatTrigger(selected, currentModel, currentThinking, options = []) {
    if (isOrchestratorModel(currentModel, selected?.label)) {
      const parsed = parseOrchestratorThinking(currentThinking, currentModel, options);
      const pLabel = EMBEDDED_EFFORT_DISPLAY[parsed.planEffort] || parsed.planEffort;
      const eLabel = EMBEDDED_EFFORT_DISPLAY[parsed.execEffort] || parsed.execEffort;
      return {
        label: "Orchestrator",
        level: `规 ${pLabel} · 执 ${eLabel}`,
      };
    }
    if (selected) {
      const parsed = parseEmbeddedEffortOption(selected);
      if (parsed) {
        return { label: parsed.baseLabel, level: parsed.effortLabel };
      }
    }
    return null;
  },

  // Renders either Orchestrator's dual (Plan + Exec) model+effort bars
  // or the unified single orbit slider for embedded-effort models.
  paintEffort({ levelsHost, currentModel, currentThinking, options, mountOrbit, onUpdate }) {
    levelsHost.classList.remove("agy-orch-host");
    if (isOrchestratorModel(currentModel)) {
      levelsHost.hidden = false;
      levelsHost.classList.add("agy-orch-host");
      levelsHost.classList.remove(
        "aureole-effort",
        "agy-particle-effort",
        "is-max",
        "is-ultra",
        "is-peak",
        "is-persistent",
        "is-hypernova",
        "is-kimi-staff",
        "is-kimi-notes",
        "is-hypernova-entering",
        "is-hypernova-exiting",
        "is-persistent-entering",
        "is-persistent-exiting"
      );
      const parsed = parseOrchestratorThinking(currentThinking, currentModel, options);
      const families = parsed.families;

      if (!levelsHost._agyOrch) {
        levelsHost.innerHTML = `<div class="agy-orch-dual" data-agy-orch-dual data-picker-control>
          <div class="agy-orch-lane" data-orch-lane="plan">
            <div class="agy-orch-lane-bar">
              <span class="agy-orch-tag">规划</span>
              <div class="agy-orch-select-host" data-orch-model="plan" aria-label="规划模型"></div>
              <span class="agy-orch-effort-pill" data-orch-effort="plan"></span>
            </div>
            <div class="agy-orch-orbit" data-orch-orbit="plan"></div>
          </div>
          <div class="agy-orch-lane" data-orch-lane="exec">
            <div class="agy-orch-lane-bar">
              <span class="agy-orch-tag">执行</span>
              <div class="agy-orch-select-host" data-orch-model="exec" aria-label="执行模型"></div>
              <span class="agy-orch-effort-pill" data-orch-effort="exec"></span>
            </div>
            <div class="agy-orch-orbit" data-orch-orbit="exec"></div>
          </div>
        </div>`;

        const planHost = levelsHost.querySelector('[data-orch-model="plan"]');
        const execHost = levelsHost.querySelector('[data-orch-model="exec"]');
        const planEffortEl = levelsHost.querySelector('[data-orch-effort="plan"]');
        const execEffortEl = levelsHost.querySelector('[data-orch-effort="exec"]');
        const planOrbitEl = levelsHost.querySelector('[data-orch-orbit="plan"]');
        const execOrbitEl = levelsHost.querySelector('[data-orch-orbit="exec"]');

        const ctrl = {
          state: parsed,
          currentModel,
          onUpdate,
          planHost,
          execHost,
          planEffortEl,
          execEffortEl,
          planPicker: null,
          execPicker: null,
          planOrbit: null,
          execOrbit: null,
          emit: null,
          applyModel: null,
        };

        const emit = () => {
          const nextThinking = serializeOrchestratorThinking(ctrl.state);
          ctrl.onUpdate(ctrl.currentModel, nextThinking, { preservePicker: true });
        };
        ctrl.emit = emit;

        ctrl.applyModel = (role, nextId) => {
          const fam = ctrl.families.find((f) => f.id === nextId);
          const levels = fam?.levels?.length ? fam.levels : DEFAULT_ORCH_LEVELS;
          if (role === "plan") {
            ctrl.state.planModel = nextId;
            if (!levels.includes(ctrl.state.planEffort)) ctrl.state.planEffort = levels[levels.length - 1];
          } else {
            ctrl.state.execModel = nextId;
            if (!levels.includes(ctrl.state.execEffort)) ctrl.state.execEffort = levels[0];
          }
          emit();
        };

        planHost.addEventListener("click", (e) => e.stopPropagation());
        execHost.addEventListener("click", (e) => e.stopPropagation());

        ctrl.planOrbit = mountAgyParticleOrbit(planOrbitEl, {
          ordinary: true,
          mountOrbit,
          onEffort: (effort) => {
            if (!effort) return;
            ctrl.state.planEffort = effort;
            emit();
          },
        });
        ctrl.execOrbit = mountAgyParticleOrbit(execOrbitEl, {
          ordinary: true,
          mountOrbit,
          onEffort: (effort) => {
            if (!effort) return;
            ctrl.state.execEffort = effort;
            emit();
          },
        });

        levelsHost._agyOrch = ctrl;
      }

      const ctrl = levelsHost._agyOrch;
      ctrl.currentModel = currentModel;
      ctrl.onUpdate = onUpdate;
      ctrl.state = {
        planModel: parsed.planModel,
        planEffort: parsed.planEffort,
        execModel: parsed.execModel,
        execEffort: parsed.execEffort,
      };
      ctrl.families = families;

      const syncPicker = (hostEl, pickerKey, role, currentVal) => {
        const scoped = filterOrchFamilies(families, role);
        const list = scoped.length
          ? scoped
          : [{ id: currentVal, label: currentVal, levels: DEFAULT_ORCH_LEVELS }];
        const activeVal = list.some((f) => f.id === currentVal) ? currentVal : list[0].id;
        const sig = list.map((f) => f.id).join("|");
        if (hostEl.dataset.sig !== sig || !ctrl[pickerKey]) {
          hostEl.dataset.sig = sig;
          ctrl[pickerKey] = mountPopoverSelect(hostEl, {
            value: activeVal,
            options: list.map((f) => ({ value: f.id, label: f.label })),
            placeholder: role === "plan" ? "规划模型" : "执行模型",
            compact: true,
            searchable: list.length > 8,
            dropDirection: role === "exec" ? "up" : "down",
            onChange: (nextId) => ctrl.applyModel(role, nextId),
          });
          const trigger = hostEl.querySelector(".popover-select-trigger");
          if (trigger) trigger.setAttribute("aria-label", role === "plan" ? "规划模型" : "执行模型");
        } else if (list.some((f) => f.id === activeVal)) {
          ctrl[pickerKey].setValue(activeVal);
        }
      };
      syncPicker(ctrl.planHost, "planPicker", "plan", parsed.planModel);
      syncPicker(ctrl.execHost, "execPicker", "exec", parsed.execModel);

      if (ctrl.planEffortEl) {
        ctrl.planEffortEl.textContent = EMBEDDED_EFFORT_DISPLAY[parsed.planEffort] || parsed.planEffort;
      }
      if (ctrl.execEffortEl) {
        ctrl.execEffortEl.textContent = EMBEDDED_EFFORT_DISPLAY[parsed.execEffort] || parsed.execEffort;
      }

      const planFam = families.find((f) => f.id === parsed.planModel);
      const execFam = families.find((f) => f.id === parsed.execModel);
      ctrl.planOrbit.paint({
        levels: planFam?.levels?.length ? planFam.levels : DEFAULT_ORCH_LEVELS,
        effort: parsed.planEffort,
        model: parsed.planModel, modelLabel: planFam?.label,
        showDefault: false,
      });
      ctrl.execOrbit.paint({
        levels: execFam?.levels?.length ? execFam.levels : DEFAULT_ORCH_LEVELS,
        effort: parsed.execEffort,
        model: parsed.execModel, modelLabel: execFam?.label,
        showDefault: false,
      });
      return true;
    }

    // Leaving Orchestrator mode: clear dual-lane DOM if previously mounted.
    if (levelsHost._agyOrch) {
      levelsHost._agyOrch = null;
      levelsHost.innerHTML = "";
    }
    return false;
  },
};
