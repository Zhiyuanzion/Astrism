// Iris 3-Tier AST -> safe HTML renderer.
// Light/Standard render strictly allowlisted native HTML (zero eval, zero inline on*).
// Boost delegates custom HTML/CSS/JS strictly to boost-sandbox.js (<iframe sandbox="allow-scripts">).
import { escapeHtml, normalizeTier, parseUiSegments, sanitizeUrl, compileUiBlock, compileJsonSpec } from "./compiler.js";
import { renderBoostHtml } from "./boost-sandbox.js";
import { renderArtifact } from "./artifact.js";

let instanceSeq = 0;

function fnv1aHash(str) {
  let h = 0x811c9dc5;
  const s = String(str ?? "");
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return (h >>> 0).toString(36);
}

function toneClass(tone) {
  return tone ? ` is-tone-${escapeHtml(tone)}` : "";
}

function encodeJsonAttr(obj) {
  try {
    return escapeHtml(JSON.stringify(obj ?? {}));
  } catch {
    return "{}";
  }
}

function renderInlineText(raw) {
  let safe = escapeHtml(raw);
  safe = safe.replace(/`([^`\n]+)`/g, "<code>$1</code>");
  safe = safe.replace(/\*\*([^*\n]+)\*\*/g, "<strong>$1</strong>");
  safe = safe.replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, (_, label, url) => {
    const clean = sanitizeUrl(url.replace(/&amp;/g, "&"));
    if (!clean) return `${label} (已拦截不安全链接)`;
    return `<a href="${escapeHtml(clean)}" target="_blank" rel="noopener noreferrer">${label}</a>`;
  });
  return safe.replace(/\n/g, "<br>");
}

function renderBarChart(node) {
  const data = node.data || [];
  if (!data.length) {
    return `<div class="iris-chart${toneClass(node.tone)}">${node.title ? `<div class="iris-chart-title">${escapeHtml(node.title)}</div>` : ""}<div class="iris-empty">暂无图表数据</div></div>`;
  }
  const width = 360;
  const height = 132;
  const padX = 18;
  const padTop = 20;
  const padBottom = data.some((d) => d.value < 0) ? 38 : 26;
  const plotW = width - padX * 2;
  const plotH = height - padTop - padBottom;
  // Normalize before subtracting so even extreme finite values cannot overflow the range.
  const scale = Math.max(Number.MIN_VALUE, ...data.map((d) => Math.abs(d.value)));
  const values = data.map((d) => d.value / scale);
  const minVal = Math.min(0, ...values);
  const maxVal = Math.max(0, ...values) || (minVal === 0 ? 1 : 0);
  const span = maxVal - minVal || 1;
  const toY = (value) => padTop + ((maxVal - value) / span) * plotH;
  const zeroY = toY(0);
  const slot = plotW / data.length;
  const barW = Math.max(8, Math.min(38, slot * 0.62));

  const bars = data
    .map((d, i) => {
      const valueY = toY(values[i]);
      const barH = Math.abs(valueY - zeroY);
      const x = padX + i * slot + (slot - barW) / 2;
      const y = Math.min(valueY, zeroY);
      const valText = `${d.value}${node.unit || ""}`;
      return `<g class="iris-bar-group">
        <rect class="iris-bar" x="${x.toFixed(1)}" y="${y.toFixed(1)}" width="${barW.toFixed(1)}" height="${barH.toFixed(1)}" rx="4">
          <title>${escapeHtml(d.label)}: ${escapeHtml(valText)}</title>
        </rect>
        <text class="iris-chart-val" x="${(x + barW / 2).toFixed(1)}" y="${(d.value < 0 ? Math.min(height - padBottom + 12, valueY + 12) : Math.max(12, valueY - 4)).toFixed(1)}" text-anchor="middle">${escapeHtml(valText)}</text>
        <text class="iris-chart-lbl" x="${(x + barW / 2).toFixed(1)}" y="${(height - 8).toFixed(1)}" text-anchor="middle">${escapeHtml(d.label)}</text>
      </g>`;
    })
    .join("");

  return `<figure class="iris-chart${toneClass(node.tone)}">
    ${node.title ? `<figcaption class="iris-chart-title">${escapeHtml(node.title)}</figcaption>` : ""}
    <svg class="iris-chart-svg" viewBox="0 0 ${width} ${height}" role="img" aria-label="${escapeHtml(node.title || "柱状图")}">
      <line class="iris-chart-axis" x1="${padX}" y1="${zeroY.toFixed(1)}" x2="${width - padX}" y2="${zeroY.toFixed(1)}" />
      ${bars}
    </svg>
  </figure>`;
}

function renderSparklineChart(node) {
  const data = node.data || [];
  if (!data.length) {
    return `<div class="iris-chart${toneClass(node.tone)}">${node.title ? `<div class="iris-chart-title">${escapeHtml(node.title)}</div>` : ""}<div class="iris-empty">暂无趋势数据</div></div>`;
  }
  const width = 360;
  const height = 96;
  const padX = 16;
  const padTop = 16;
  const padBottom = 22;
  const plotW = width - padX * 2;
  const plotH = height - padTop - padBottom;
  const values = data.map((d) => d.value);
  const minVal = Math.min(...values);
  const maxVal = Math.max(...values);
  const span = maxVal - minVal;
  // Preserve small finite differences. For a range that overflows, halve the
  // endpoints before subtracting so extreme finite values remain plottable.
  const overflow = !Number.isFinite(span);
  const safeSpan = overflow ? maxVal / 2 - minVal / 2 : span;
  const stepX = data.length > 1 ? plotW / (data.length - 1) : 0;

  const pts = data.map((d, i) => {
    const x = data.length > 1 ? padX + i * stepX : width / 2;
    const norm = maxVal === minVal ? 0.5 :
      (overflow ? d.value / 2 - minVal / 2 : d.value - minVal) / safeSpan;
    const y = padTop + plotH - norm * plotH;
    return { x, y, ...d };
  });

  const linePoints = pts.map((p) => `${p.x.toFixed(1)},${p.y.toFixed(1)}`).join(" ");
  const areaPoints = `${pts[0].x.toFixed(1)},${(padTop + plotH).toFixed(1)} ${linePoints} ${pts[pts.length - 1].x.toFixed(1)},${(padTop + plotH).toFixed(1)}`;
  const dots = pts
    .map(
      (p) =>
        `<circle class="iris-spark-dot" cx="${p.x.toFixed(1)}" cy="${p.y.toFixed(1)}" r="3"><title>${escapeHtml(p.label)}: ${escapeHtml(`${p.value}${node.unit || ""}`)}</title></circle>`,
    )
    .join("");
  const last = data[data.length - 1];
  const first = data[0];

  return `<figure class="iris-chart${toneClass(node.tone)}">
    ${
      node.title
        ? `<figcaption class="iris-chart-title"><span>${escapeHtml(node.title)}</span><strong class="iris-chart-summary">${escapeHtml(`${last.value}${node.unit || ""}`)}</strong></figcaption>`
        : ""
    }
    <svg class="iris-chart-svg" viewBox="0 0 ${width} ${height}" role="img" aria-label="${escapeHtml(node.title || "趋势折线图")}">
      <line class="iris-chart-axis" x1="${padX}" y1="${padTop + plotH}" x2="${width - padX}" y2="${padTop + plotH}" />
      <polygon class="iris-spark-area" points="${areaPoints}" />
      <polyline class="iris-spark-line" points="${linePoints}" />
      ${dots}
      <text class="iris-chart-lbl" x="${padX}" y="${height - 6}" text-anchor="start">${escapeHtml(first.label)}</text>
      <text class="iris-chart-lbl" x="${width - padX}" y="${height - 6}" text-anchor="end">${escapeHtml(last.label)}</text>
    </svg>
  </figure>`;
}

function renderNode(node, ctx) {
  if (!node) return "";
  const isStandard = ctx.tier === "standard" || ctx.tier === "boost";

  switch (node.type) {
    case "card": {
      const hasHead = node.title || node.subtitle || node.pending;
      return `<section class="iris-card${toneClass(node.tone)}${node.pending ? " is-pending" : ""}">
        ${
          hasHead
            ? `<header class="iris-card-head">
                <div class="iris-card-titles">
                  ${node.title ? `<h4 class="iris-card-title">${escapeHtml(node.title)}</h4>` : ""}
                  ${node.subtitle ? `<p class="iris-card-sub">${escapeHtml(node.subtitle)}</p>` : ""}
                </div>
                ${node.pending ? '<span class="iris-badge-pending">生成中…</span>' : ""}
              </header>`
            : ""
        }
        <div class="iris-card-body">${(node.children || []).map((c) => renderNode(c, ctx)).join("")}</div>
      </section>`;
    }

    case "metrics":
      return `<div class="iris-metrics${node.pending ? " is-pending" : ""}">${(node.children || [])
        .map((c) => renderNode(c, ctx))
        .join("")}</div>`;

    case "metric": {
      const bindAttr = node.bind ? ` data-iris-bind="${escapeHtml(node.bind)}"` : "";
      return `<div class="iris-metric${toneClass(node.tone)}">
        <span class="iris-metric-label">${escapeHtml(node.label)}</span>
        <div class="iris-metric-row">
          <strong class="iris-metric-value"${bindAttr}>${escapeHtml(node.value)}</strong>
          ${node.delta ? `<span class="iris-metric-delta">${escapeHtml(node.delta)}</span>` : ""}
        </div>
        ${node.sub ? `<span class="iris-metric-sub">${escapeHtml(node.sub)}</span>` : ""}
      </div>`;
    }

    case "table": {
      const cols = node.columns || [];
      const rows = node.rows || [];
      const sortable = isStandard && Boolean(node.sortable) && cols.length > 0;
      const filterable = isStandard && Boolean(node.filterable) && rows.length > 0;
      const tableKey = node.id || `tbl-${ctx.tableSeq++}`;
      if (sortable || filterable) ctx.interactive = true;

      const headHtml = cols.length
        ? `<thead><tr>${cols
            .map((c, idx) =>
              sortable
                ? `<th class="is-sortable" scope="col" data-iris-sort-col="${idx}" aria-sort="none" tabindex="0">${escapeHtml(c)}<span class="iris-sort-ind" aria-hidden="true">↕</span></th>`
                : `<th scope="col">${escapeHtml(c)}</th>`,
            )
            .join("")}</tr></thead>`
        : "";
      const bodyHtml = rows.length
        ? `<tbody>${rows
            .map(
              (r, rIdx) =>
                `<tr data-iris-row-idx="${rIdx}">${r
                  .map((cell) => `<td>${renderInlineText(cell)}</td>`)
                  .join("")}</tr>`,
            )
            .join("")}</tbody>`
        : `<tbody><tr><td class="iris-empty" colspan="${Math.max(1, cols.length)}">${node.pending ? "数据生成中…" : "暂无行数据"}</td></tr></tbody>`;

      const showHead = Boolean(node.title) || filterable;
      const headBar = showHead
        ? `<div class="iris-table-head">
            ${node.title ? `<span class="iris-table-title">${escapeHtml(node.title)}</span>` : ""}
            ${
              filterable
                ? `<div class="iris-table-tools">
                    <input type="search" class="iris-table-filter" data-iris-table-filter="${escapeHtml(tableKey)}" placeholder="筛选表格…" aria-label="${escapeHtml(node.title ? `筛选 ${node.title}` : "筛选表格")}">
                    <span class="iris-table-count" data-iris-table-count="${escapeHtml(tableKey)}">${rows.length} / ${rows.length}</span>
                  </div>`
                : ""
            }
          </div>`
        : "";

      return `<div class="iris-table-card${node.pending ? " is-pending" : ""}" data-iris-table="${escapeHtml(tableKey)}"${sortable ? ' data-iris-sortable="true"' : ""}${filterable ? ' data-iris-filterable="true"' : ""}>
        ${headBar}
        <div class="iris-table-wrap"><table class="iris-table">${headHtml}${bodyHtml}</table></div>
      </div>`;
    }

    case "tabs": {
      const tabs = (node.children || []).filter((c) => c.type === "tab");
      if (!tabs.length) return "";
      const tabsKey = node.id || `tabs-${ctx.tabsSeq++}`;
      const tabsDomKey = `${ctx.instanceId}-${ctx.tabsDomSeq++}`;

      if (!isStandard) {
        return `<div class="iris-tabs is-static${node.pending ? " is-pending" : ""}">
          ${node.title ? `<div class="iris-tabs-title">${escapeHtml(node.title)}</div>` : ""}
          ${tabs
            .map(
              (tab) => `<section class="iris-tab-static">
                <div class="iris-tab-static-title">${escapeHtml(tab.title)}</div>
                ${(tab.children || []).map((c) => renderNode(c, ctx)).join("")}
              </section>`,
            )
            .join("")}
        </div>`;
      }

      ctx.interactive = true;
      let activeIdx = tabs.findIndex(
        (t) => t.active || (node.active && (t.id === node.active || t.title === node.active)),
      );
      if (activeIdx < 0) activeIdx = 0;

      const tabButtons = tabs
        .map((tab, idx) => {
          const tabId = tab.id || `${tabsKey}-${idx}`;
          const selected = idx === activeIdx;
          return `<button type="button" role="tab" class="iris-tab-btn" id="iris-tab-btn-${escapeHtml(tabsDomKey)}-${idx}" aria-controls="iris-tab-panel-${escapeHtml(tabsDomKey)}-${idx}" aria-selected="${selected ? "true" : "false"}" tabindex="${selected ? "0" : "-1"}" data-iris-tab-btn="${escapeHtml(tabId)}">${escapeHtml(tab.title)}</button>`;
        })
        .join("");

      const tabPanels = tabs
        .map((tab, idx) => {
          const tabId = tab.id || `${tabsKey}-${idx}`;
          const selected = idx === activeIdx;
          return `<div role="tabpanel" class="iris-tab-panel" id="iris-tab-panel-${escapeHtml(tabsDomKey)}-${idx}" aria-labelledby="iris-tab-btn-${escapeHtml(tabsDomKey)}-${idx}" data-iris-tab-panel="${escapeHtml(tabId)}"${selected ? "" : " hidden"}>${(tab.children || []).map((c) => renderNode(c, ctx)).join("")}</div>`;
        })
        .join("");

      return `<div class="iris-tabs${node.pending ? " is-pending" : ""}" data-iris-tabs="${escapeHtml(tabsKey)}">
        ${node.title ? `<div class="iris-tabs-title">${escapeHtml(node.title)}</div>` : ""}
        <div class="iris-tablist" role="tablist" aria-label="${escapeHtml(node.title || "选项卡")}">${tabButtons}</div>
        <div class="iris-tabpanels">${tabPanels}</div>
      </div>`;
    }

    case "checklist": {
      const items = (node.children || []).filter((c) => c.type === "check");
      if (!items.length) return "";
      const listKey = node.id || `chk-${ctx.checkSeq++}`;
      const doneCount = items.filter((it) => it.checked).length;
      if (isStandard) ctx.interactive = true;

      const rowsHtml = items
        .map((item, idx) => {
          const itemId = item.id || `${listKey}-${idx}`;
          if (!isStandard) {
            return `<div class="iris-check-item is-static${item.checked ? " is-checked" : ""}">
              <span class="iris-check-mark" aria-hidden="true">${item.checked ? "✓" : "○"}</span>
              <div class="iris-check-body">
                <span class="iris-check-label">${renderInlineText(item.label)}</span>
                ${item.note ? `<span class="iris-check-note">${renderInlineText(item.note)}</span>` : ""}
              </div>
            </div>`;
          }
          return `<label class="iris-check-item${item.checked ? " is-checked" : ""}" data-iris-check-row="${escapeHtml(itemId)}">
            <input type="checkbox" class="iris-check-input" data-iris-check-input="${escapeHtml(itemId)}"${item.checked ? " checked" : ""}>
            <div class="iris-check-body">
              <span class="iris-check-label">${renderInlineText(item.label)}</span>
              ${item.note ? `<span class="iris-check-note">${renderInlineText(item.note)}</span>` : ""}
            </div>
          </label>`;
        })
        .join("");

      return `<section class="iris-checklist${node.pending ? " is-pending" : ""}" data-iris-checklist="${escapeHtml(listKey)}">
        <header class="iris-checklist-head">
          <span class="iris-checklist-title">${escapeHtml(node.title || "检查清单")}</span>
          <span class="iris-checklist-progress" data-iris-check-progress="${escapeHtml(listKey)}">${doneCount} / ${items.length}</span>
        </header>
        <div class="iris-checklist-items">${rowsHtml}</div>
      </section>`;
    }

    case "collapse":
      return `<details class="iris-collapse${node.pending ? " is-pending" : ""}"${node.open ? " open" : ""}>
        <summary class="iris-collapse-summary">${escapeHtml(node.title)}${node.pending ? ' <span class="iris-badge-pending">生成中…</span>' : ""}</summary>
        <div class="iris-collapse-body">${(node.children || []).map((c) => renderNode(c, ctx)).join("")}</div>
      </details>`;

    case "form": {
      ctx.interactive = true;
      const body = (node.children || []).map((c) => renderNode(c, ctx)).join("");
      const hasSubmit = (node.children || []).some((c) => c.type === "button" && c.action === "submit");
      return `<form class="iris-form${node.pending ? " is-pending" : ""}" data-iris-form="${escapeHtml(node.id)}" novalidate>
        ${node.title ? `<div class="iris-form-title">${escapeHtml(node.title)}</div>` : ""}
        <div class="iris-form-fields">${body}</div>
        ${
          !hasSubmit && node.submitLabel
            ? `<div class="iris-form-actions"><button type="submit" class="iris-btn is-tone-blue" data-iris-action="submit">${escapeHtml(node.submitLabel)}</button></div>`
            : ""
        }
      </form>`;
    }

    case "input": {
      ctx.interactive = true;
      const nameAttr = node.name ? ` name="${escapeHtml(node.name)}" data-iris-input="${escapeHtml(node.name)}"` : "";
      if (node.inputType === "select") {
        const opts = (node.options || [])
          .map(
            (opt) =>
              `<option value="${escapeHtml(opt)}"${String(opt) === String(node.value) ? " selected" : ""}>${escapeHtml(opt)}</option>`,
          )
          .join("");
        return `<label class="iris-field"><span class="iris-field-label">${escapeHtml(node.label)}</span><select class="iris-control"${nameAttr}>${opts}</select></label>`;
      }
      const numAttrs =
        node.inputType === "number"
          ? `${node.min !== undefined ? ` min="${node.min}"` : ""}${node.max !== undefined ? ` max="${node.max}"` : ""}${node.step !== undefined ? ` step="${node.step}"` : ""}`
          : "";
      return `<label class="iris-field"><span class="iris-field-label">${escapeHtml(node.label)}</span><input class="iris-control" type="${node.inputType}" value="${escapeHtml(node.value)}" placeholder="${escapeHtml(node.placeholder)}"${nameAttr}${numAttrs}></label>`;
    }

    case "button": {
      ctx.interactive = true;
      const isSubmit = node.action === "submit";
      const attrs = [
        `type="${isSubmit ? "submit" : "button"}"`,
        `class="iris-btn${toneClass(node.tone)}"`,
        `data-iris-action="${escapeHtml(node.action)}"`,
      ];
      if (node.target) attrs.push(`data-iris-target="${escapeHtml(node.target)}"`);
      if (node.value !== "") attrs.push(`data-iris-value="${escapeHtml(node.value)}"`);
      if (node.action === "increment") attrs.push(`data-iris-step="${node.step}"`);
      if (node.text) attrs.push(`data-iris-copy-text="${escapeHtml(node.text)}"`);
      return `<button ${attrs.join(" ")}>${escapeHtml(node.label)}</button>`;
    }

    case "progress": {
      const pct = Math.max(0, Math.min(100, (node.value / node.max) * 100));
      const bindAttr = node.bind ? ` data-iris-bind-progress="${escapeHtml(node.bind)}"` : "";
      const bindTextAttr = node.bind ? ` data-iris-bind="${escapeHtml(node.bind)}"` : "";
      return `<div class="iris-progress-block${toneClass(node.tone)}"${bindAttr} data-iris-max="${node.max}">
        <div class="iris-progress-head">
          <span class="iris-progress-label">${escapeHtml(node.label || "进度")}</span>
          <span class="iris-progress-value"><span${bindTextAttr}>${escapeHtml(String(node.value))}</span> / ${escapeHtml(String(node.max))}</span>
        </div>
        <div class="iris-progress-track" role="progressbar" aria-valuemin="0" aria-valuemax="${node.max}" aria-valuenow="${node.value}" aria-label="${escapeHtml(node.label || "进度")}">
          <div class="iris-progress-fill" style="width:${pct.toFixed(1)}%"></div>
        </div>
      </div>`;
    }

    case "chart":
      return node.chartType === "sparkline" ? renderSparklineChart(node) : renderBarChart(node);

    case "text":
      return `<p class="iris-text">${renderInlineText(node.text)}</p>`;

    case "pending":
      return `<div class="iris-pending" role="status">
        <div class="iris-pending-head"><span class="iris-pending-dot"></span><span>${node.kind === "json" ? "正在流式解析 ui-spec 组件…" : `正在流式生成 ${escapeHtml(node.tagName || "组件")}…`}</span></div>
        ${node.raw ? `<pre class="iris-pending-raw">${escapeHtml(node.raw)}</pre>` : ""}
      </div>`;

    case "escaped":
      return `<div class="iris-escaped" title="非白名单或格式异常内容已安全转义"><code>${escapeHtml(node.raw)}</code></div>`;

    default:
      return "";
  }
}

export function renderAstRoot(compiled, options = {}) {
  const tier = normalizeTier(options.tier, "standard");
  const instanceId = `iris-${++instanceSeq}`;
  const ctx = {
    interactive: false,
    tier,
    instanceId,
    tableSeq: 0,
    tabsSeq: 0,
    tabsDomSeq: 0,
    checkSeq: 0,
  };
  const body = (compiled.nodes || []).map((n) => renderNode(n, ctx)).join("");
  const warnings = compiled.warnings || [];
  const warningHtml =
    warnings.length && options.showWarnings !== false
      ? `<div class="iris-warnings" role="note">${escapeHtml(warnings.slice(0, 3).join(" · "))}</div>`
      : "";
  const statusHtml = ctx.interactive
    ? `<div class="iris-status" role="status" aria-live="polite" hidden></div>`
    : "";

  const widgetId = options.widgetId || (compiled.raw ? `w-${fnv1aHash(compiled.raw)}` : instanceId);
  const sessionAttr = options.sessionId ? ` data-iris-session-id="${escapeHtml(options.sessionId)}"` : "";

  return `<div class="iris-root${compiled.pending ? " is-streaming" : ""}" data-iris-instance="${instanceId}" data-iris-tier="${escapeHtml(tier)}" data-iris-widget-id="${escapeHtml(widgetId)}"${sessionAttr} data-iris-pending="${compiled.pending ? "true" : "false"}" data-iris-initial-state="${encodeJsonAttr(compiled.initialState)}">${body}${warningHtml}${statusHtml}</div>`;
}

// Used by the existing renderer and by an explicitly edited source preview.
export function renderArtifactPreview(source, meta) {
  if (meta.format === "html") return renderBoostHtml(source, meta);
  const compile = meta.format === "json" ? compileJsonSpec : compileUiBlock;
  return renderAstRoot({ ...compile(source, { maxNodes: meta.maxNodes }), raw: source }, meta);
}

export function renderBoostArtifact(html, options = {}) {
  const raw = String(html ?? "");
  const meta = {
    format: "html",
    tier: normalizeTier(options.tier, "boost"),
    title: options.title || "Iris Boost 交互界面",
    widgetId: options.widgetId || `boost-${fnv1aHash(raw)}`,
    sessionId: options.sessionId || "",
    height: options.height,
  };
  return renderArtifact(renderBoostHtml(raw, { ...options, ...meta }), raw, meta);
}

function defaultEscapeMarkdown(raw) {
  return escapeHtml(String(raw ?? ""))
    .split(/\n{2,}/)
    .map((block) => block.trim())
    .filter(Boolean)
    .map((block) => `<p>${block.replace(/\n/g, "<br>")}</p>`)
    .join("");
}

export function renderMarkdownWithUi(raw, options = {}) {
  const tier = normalizeTier(options.tier, "standard");
  const mdRenderer =
    typeof options.renderMarkdown === "function" ? options.renderMarkdown : defaultEscapeMarkdown;
  const segments = parseUiSegments(raw, {
    streaming: Boolean(options.streaming),
    allowJsonFence: options.allowJsonFence !== false,
    maxNodes: options.maxNodes,
  });

  if (!segments.length) return "";

  return segments
    .map((seg, idx) => {
      if (seg.kind === "markdown") return mdRenderer(seg.text);
      if (seg.kind === "boost") {
        if (seg.pending) {
          return `<div class="iris-boost-card iris-pending" role="status"><div class="iris-pending-head"><span class="iris-pending-dot"></span><span>正在流式生成 Boost 沙箱界面…</span></div></div>`;
        }
        const wid = seg.widgetId || (options.widgetId ? `${options.widgetId}-b${idx}` : `boost-${fnv1aHash(seg.html)}`);
        return renderBoostArtifact(seg.html, {
          tier,
          title: seg.title,
          widgetId: wid,
          sessionId: options.sessionId || "",
          height: seg.height,
          theme: options.theme,
        });
      }
      const wid = options.widgetId ? (segments.length > 1 ? `${options.widgetId}-${idx}` : options.widgetId) : `w-${fnv1aHash(seg.raw)}`;
      const meta = {
        tier, format: seg.format || "markup",
        showWarnings: options.showWarnings !== false,
        sessionId: options.sessionId || "",
        widgetId: wid,
        maxNodes: options.maxNodes,
      };
      const body = renderAstRoot(seg, meta);
      return options.streaming ? body : renderArtifact(body, seg.raw, meta);
    })
    .join("");
}
