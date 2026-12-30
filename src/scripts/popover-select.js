import { escapeHtml } from "./store.js";

/**
 * Unified frosted-glass popover select replacing native `<select>` controls.
 * Mirrors `.model-picker-trigger` / `.model-popover` / `.model-option-btn` styling.
 */
export function mountPopoverSelect(
  hostEl,
  {
    value = "",
    options = [],
    placeholder = "请选择",
    searchable = false,
    compact = false,
    disabled = false,
    dropDirection = "up",
    onChange = null,
  } = {}
) {
  if (!hostEl) return { setValue() {}, close() {} };

  const normalized = (Array.isArray(options) ? options : []).map((opt) =>
    typeof opt === "object" && opt !== null
      ? {
          value: String(opt.value ?? ""),
          label: String(opt.label ?? opt.name ?? opt.value ?? ""),
          sub: opt.sub ? String(opt.sub) : "",
          iconHtml: opt.iconHtml ? String(opt.iconHtml) : "",
        }
      : { value: String(opt), label: String(opt), sub: "", iconHtml: "" }
  );

  let currentValue = String(value ?? "");
  let currentOpt =
    normalized.find((o) => o.value === currentValue) ||
    normalized[0] || { value: currentValue, label: placeholder, sub: "", iconHtml: "" };
  const useSearch = Boolean(searchable || normalized.length > 6);

  hostEl.classList.add("popover-select-wrap");
  hostEl.innerHTML = `
    <button
      class="model-picker-trigger popover-select-trigger ${compact ? "is-compact" : ""}"
      type="button"
      ${disabled ? "disabled" : ""}
      title="${escapeHtml(currentOpt.label)}"
    >
      ${currentOpt.iconHtml ? `<span class="popover-select-icon">${currentOpt.iconHtml}</span>` : ""}
      <span class="model-picker-label">${escapeHtml(currentOpt.label || placeholder)}</span>
      <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2">
        <polyline points="6 9 12 15 18 9"/>
      </svg>
    </button>
    <div class="model-popover popover-select-menu ${dropDirection === "down" ? "is-down" : ""} is-hidden">
      ${
        useSearch
          ? `<div class="model-popover-search"><input type="text" placeholder="搜索..." /><button class="icon-mini-btn popover-select-close" type="button" title="收起">✕</button></div>`
          : `<div class="popover-select-close-bar"><span>选择</span><button class="icon-mini-btn popover-select-close" type="button" title="收起">✕</button></div>`
      }
      <div class="model-popover-list popover-select-list"></div>
    </div>
  `;

  const trigger = hostEl.querySelector(".popover-select-trigger");
  const popover = hostEl.querySelector(".popover-select-menu");
  const searchInput = hostEl.querySelector(".model-popover-search input");
  const closeBtn = hostEl.querySelector(".popover-select-close");
  const listEl = hostEl.querySelector(".popover-select-list");

  function renderRows(q = "") {
    const norm = q.trim().toLowerCase();
    const filtered = norm
      ? normalized.filter(
          (o) =>
            o.label.toLowerCase().includes(norm) ||
            o.value.toLowerCase().includes(norm) ||
            o.sub.toLowerCase().includes(norm)
        )
      : normalized;

    if (!filtered.length) {
      listEl.innerHTML = `<div class="account-note" style="padding:8px;text-align:center;">无匹配项</div>`;
      return;
    }

    listEl.innerHTML = filtered
      .map(
        (o) => `
        <button class="model-option-btn ${o.value === currentValue ? "is-active" : ""}" type="button" data-ps-val="${escapeHtml(o.value)}">
          <span class="popover-select-opt-main">
            ${o.iconHtml ? `<span class="popover-select-icon">${o.iconHtml}</span>` : ""}
            <span style="overflow:hidden;text-overflow:ellipsis;white-space:nowrap;">${escapeHtml(o.label)}</span>
          </span>
          ${o.sub ? `<span class="model-option-sub">${escapeHtml(o.sub)}</span>` : ""}
        </button>
      `
      )
      .join("");
  }

  function close() {
    popover.classList.add("is-hidden");
  }

  function closeOthers() {
    for (const p of document.querySelectorAll(".model-popover")) {
      if (p !== popover && !p.contains(popover)) p.classList.add("is-hidden");
    }
  }

  renderRows();

  trigger.addEventListener("click", (e) => {
    e.stopPropagation();
    if (disabled) return;
    const opening = popover.classList.contains("is-hidden");
    closeOthers();
    if (opening) {
      popover.classList.remove("is-hidden");
      if (searchInput) {
        searchInput.value = "";
        renderRows("");
        setTimeout(() => searchInput.focus(), 10);
      }
    } else {
      close();
    }
  });

  if (searchInput) {
    searchInput.addEventListener("input", () => renderRows(searchInput.value));
    searchInput.addEventListener("keydown", (e) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        close();
      }
    });
  }

  popover.addEventListener("click", (e) => e.stopPropagation());
  closeBtn?.addEventListener("click", (e) => {
    e.stopPropagation();
    close();
  });

  listEl.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-ps-val]");
    if (!btn) return;
    const nextVal = btn.dataset.psVal;
    currentValue = nextVal;
    currentOpt = normalized.find((o) => o.value === nextVal) || currentOpt;
    const labelEl = trigger.querySelector(".model-picker-label");
    if (labelEl) labelEl.textContent = currentOpt.label || nextVal;
    const existingIcon = trigger.querySelector(".popover-select-icon");
    if (currentOpt.iconHtml) {
      if (existingIcon) existingIcon.innerHTML = currentOpt.iconHtml;
    } else if (existingIcon) {
      existingIcon.remove();
    }
    trigger.title = currentOpt.label;
    renderRows(searchInput?.value || "");
    close();
    onChange?.(nextVal, currentOpt);
  });

  return {
    close,
    setValue(nextVal) {
      currentValue = String(nextVal ?? "");
      currentOpt = normalized.find((o) => o.value === currentValue) || currentOpt;
      const labelEl = trigger.querySelector(".model-picker-label");
      if (labelEl) labelEl.textContent = currentOpt.label || placeholder;
      renderRows();
    },
  };
}
