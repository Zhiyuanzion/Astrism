// Antigravity (agy) model picker adapter:
// 1. Groups embedded-effort variants into single flat model rows (no legacy multi-level flyout).
// 2. Renders dual Plan + Execute model & effort sliders when an Orchestrator model is selected.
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

export function isOrchestratorModel(modelId, label = "") {
  const id = String(modelId || "").toLowerCase();
  const text = String(label || "").toLowerCase();
  return id.includes("orchestrator") || text.startsWith("orchestrator");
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

export const agyPicker = {
  id: "agy",
  disableFlyout: true,
  matchesOptions: options => Array.isArray(options) && options.some(o => isOrchestratorModel(o?.value || o?.id, o?.label)),
  parseEmbeddedEffort: parseEmbeddedEffortOption,
  matchesGroup: (entry, model) => entry.isOrchestrator && isOrchestratorModel(model),
  keepOpen: isOrchestratorModel,

  groupOptions(options) {
    return groupEmbeddedModelOptions(options);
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

        ctrl.planOrbit = mountOrbit(planOrbitEl, {
          ordinary: true,
          onEffort: (effort) => {
            if (!effort) return;
            ctrl.state.planEffort = effort;
            emit();
          },
        });
        ctrl.execOrbit = mountOrbit(execOrbitEl, {
          ordinary: true,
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
        showDefault: false,
      });
      ctrl.execOrbit.paint({
        levels: execFam?.levels?.length ? execFam.levels : DEFAULT_ORCH_LEVELS,
        effort: parsed.execEffort,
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
