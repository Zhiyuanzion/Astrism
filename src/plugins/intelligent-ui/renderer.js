// Pure AST -> safe native HTML renderer (zero iframe, zero eval, zero inline on*).
import { escapeHtml, parseUiSegments, sanitizeUrl } from "./compiler.js";

let instanceSeq = 0;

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
  // Minimal safe inline formatting (bold, inline code, safe http/https links) for widget body text.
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
    return `<div class="iui-chart${toneClass(node.tone)}">${node.title ? `<div class="iui-chart-title">${escapeHtml(node.title)}</div>` : ""}<div class="iui-empty">暂无图表数据</div></div>`;
  }
  const width = 360;
  const height = 132;
  const padX = 18;
  const padTop = 20;
  const padBottom = 26;
  const plotW = width - padX * 2;
  const plotH = height - padTop - padBottom;
  const maxVal = Math.max(1, ...data.map((d) => Math.max(0, d.value)));
  const slot = plotW / data.length;
  const barW = Math.max(8, Math.min(38, slot * 0.62));

  const bars = data
    .map((d, i) => {
      const clamped = Math.max(0, d.value);
      const barH = Math.max(2, (clamped / maxVal) * plotH);
      const x = padX + i * slot + (slot - barW) / 2;
      const y = padTop + plotH - barH;
      const valText = `${d.value}${node.unit || ""}`;
      return `<g class="iui-bar-group">
        <rect class="iui-bar" x="${x.toFixed(1)}" y="${y.toFixed(1)}" width="${barW.toFixed(1)}" height="${barH.toFixed(1)}" rx="4">
          <title>${escapeHtml(d.label)}: ${escapeHtml(valText)}</title>
        </rect>
        <text class="iui-chart-val" x="${(x + barW / 2).toFixed(1)}" y="${Math.max(12, y - 4).toFixed(1)}" text-anchor="middle">${escapeHtml(valText)}</text>
        <text class="iui-chart-lbl" x="${(x + barW / 2).toFixed(1)}" y="${(height - 8).toFixed(1)}" text-anchor="middle">${escapeHtml(d.label)}</text>
      </g>`;
    })
    .join("");

  return `<figure class="iui-chart${toneClass(node.tone)}">
    ${node.title ? `<figcaption class="iui-chart-title">${escapeHtml(node.title)}</figcaption>` : ""}
    <svg class="iui-chart-svg" viewBox="0 0 ${width} ${height}" role="img" aria-label="${escapeHtml(node.title || "柱状图")}">
      <line class="iui-chart-axis" x1="${padX}" y1="${padTop + plotH}" x2="${width - padX}" y2="${padTop + plotH}" />
      ${bars}
    </svg>
  </figure>`;
}

function renderSparklineChart(node) {
  const data = node.data || [];
  if (!data.length) {
    return `<div class="iui-chart${toneClass(node.tone)}">${node.title ? `<div class="iui-chart-title">${escapeHtml(node.title)}</div>` : ""}<div class="iui-empty">暂无趋势数据</div></div>`;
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
  const span = Math.max(1e-6, maxVal - minVal);
  const stepX = data.length > 1 ? plotW / (data.length - 1) : 0;

  const pts = data.map((d, i) => {
    const x = data.length > 1 ? padX + i * stepX : width / 2;
    const norm = maxVal === minVal ? 0.5 : (d.value - minVal) / span;
    const y = padTop + plotH - norm * plotH;
    return { x, y, ...d };
  });

  const linePoints = pts.map((p) => `${p.x.toFixed(1)},${p.y.toFixed(1)}`).join(" ");
  const areaPoints = `${pts[0].x.toFixed(1)},${(padTop + plotH).toFixed(1)} ${linePoints} ${pts[pts.length - 1].x.toFixed(1)},${(padTop + plotH).toFixed(1)}`;
  const dots = pts
    .map(
      (p) =>
        `<circle class="iui-spark-dot" cx="${p.x.toFixed(1)}" cy="${p.y.toFixed(1)}" r="3"><title>${escapeHtml(p.label)}: ${escapeHtml(`${p.value}${node.unit || ""}`)}</title></circle>`,
    )
    .join("");
  const last = data[data.length - 1];
  const first = data[0];

  return `<figure class="iui-chart${toneClass(node.tone)}">
    ${
      node.title
        ? `<figcaption class="iui-chart-title"><span>${escapeHtml(node.title)}</span><strong class="iui-chart-summary">${escapeHtml(`${last.value}${node.unit || ""}`)}</strong></figcaption>`
        : ""
    }
    <svg class="iui-chart-svg" viewBox="0 0 ${width} ${height}" role="img" aria-label="${escapeHtml(node.title || "趋势折线图")}">
      <line class="iui-chart-axis" x1="${padX}" y1="${padTop + plotH}" x2="${width - padX}" y2="${padTop + plotH}" />
      <polygon class="iui-spark-area" points="${areaPoints}" />
      <polyline class="iui-spark-line" points="${linePoints}" />
      ${dots}
      <text class="iui-chart-lbl" x="${padX}" y="${height - 6}" text-anchor="start">${escapeHtml(first.label)}</text>
      <text class="iui-chart-lbl" x="${width - padX}" y="${height - 6}" text-anchor="end">${escapeHtml(last.label)}</text>
    </svg>
  </figure>`;
}

function renderNode(node, ctx) {
  if (!node) return "";
  switch (node.type) {
    case "card": {
      const hasHead = node.title || node.subtitle || node.pending;
      return `<section class="iui-card${toneClass(node.tone)}${node.pending ? " is-pending" : ""}">
        ${
          hasHead
            ? `<header class="iui-card-head">
                <div class="iui-card-titles">
                  ${node.title ? `<h4 class="iui-card-title">${escapeHtml(node.title)}</h4>` : ""}
                  ${node.subtitle ? `<p class="iui-card-sub">${escapeHtml(node.subtitle)}</p>` : ""}
                </div>
                ${node.pending ? '<span class="iui-badge-pending">生成中…</span>' : ""}
              </header>`
            : ""
        }
        <div class="iui-card-body">${(node.children || []).map((c) => renderNode(c, ctx)).join("")}</div>
      </section>`;
    }

    case "metrics":
      return `<div class="iui-metrics${node.pending ? " is-pending" : ""}">${(node.children || [])
        .map((c) => renderNode(c, ctx))
        .join("")}</div>`;

    case "metric": {
      const bindAttr = node.bind ? ` data-iui-bind="${escapeHtml(node.bind)}"` : "";
      return `<div class="iui-metric${toneClass(node.tone)}">
        <span class="iui-metric-label">${escapeHtml(node.label)}</span>
        <div class="iui-metric-row">
          <strong class="iui-metric-value"${bindAttr}>${escapeHtml(node.value)}</strong>
          ${node.delta ? `<span class="iui-metric-delta">${escapeHtml(node.delta)}</span>` : ""}
        </div>
        ${node.sub ? `<span class="iui-metric-sub">${escapeHtml(node.sub)}</span>` : ""}
      </div>`;
    }

    case "table": {
      const cols = node.columns || [];
      const rows = node.rows || [];
      const headHtml = cols.length
        ? `<thead><tr>${cols.map((c) => `<th>${escapeHtml(c)}</th>`).join("")}</tr></thead>`
        : "";
      const bodyHtml = rows.length
        ? `<tbody>${rows
            .map(
              (r) =>
                `<tr>${r
                  .map((cell) => `<td>${renderInlineText(cell)}</td>`)
                  .join("")}</tr>`,
            )
            .join("")}</tbody>`
        : `<tbody><tr><td class="iui-empty" colspan="${Math.max(1, cols.length)}">${node.pending ? "数据生成中…" : "暂无行数据"}</td></tr></tbody>`;
      return `<div class="iui-table-card${node.pending ? " is-pending" : ""}">
        ${node.title ? `<div class="iui-table-title">${escapeHtml(node.title)}</div>` : ""}
        <div class="iui-table-wrap"><table class="iui-table">${headHtml}${bodyHtml}</table></div>
      </div>`;
    }

    case "collapse":
      return `<details class="iui-collapse${node.pending ? " is-pending" : ""}"${node.open ? " open" : ""}>
        <summary class="iui-collapse-summary">${escapeHtml(node.title)}${node.pending ? ' <span class="iui-badge-pending">生成中…</span>' : ""}</summary>
        <div class="iui-collapse-body">${(node.children || []).map((c) => renderNode(c, ctx)).join("")}</div>
      </details>`;

    case "form": {
      ctx.interactive = true;
      const body = (node.children || []).map((c) => renderNode(c, ctx)).join("");
      const hasSubmit = (node.children || []).some((c) => c.type === "button" && c.action === "submit");
      return `<form class="iui-form${node.pending ? " is-pending" : ""}" data-iui-form="${escapeHtml(node.id)}" novalidate>
        ${node.title ? `<div class="iui-form-title">${escapeHtml(node.title)}</div>` : ""}
        <div class="iui-form-fields">${body}</div>
        ${
          !hasSubmit && node.submitLabel
            ? `<div class="iui-form-actions"><button type="submit" class="iui-btn is-tone-blue" data-iui-action="submit">${escapeHtml(node.submitLabel)}</button></div>`
            : ""
        }
      </form>`;
    }

    case "input": {
      ctx.interactive = true;
      const nameAttr = node.name ? ` name="${escapeHtml(node.name)}" data-iui-input="${escapeHtml(node.name)}"` : "";
      if (node.inputType === "select") {
        const opts = (node.options || [])
          .map(
            (opt) =>
              `<option value="${escapeHtml(opt)}"${String(opt) === String(node.value) ? " selected" : ""}>${escapeHtml(opt)}</option>`,
          )
          .join("");
        return `<label class="iui-field"><span class="iui-field-label">${escapeHtml(node.label)}</span><select class="iui-control"${nameAttr}>${opts}</select></label>`;
      }
      const numAttrs =
        node.inputType === "number"
          ? `${node.min !== undefined ? ` min="${node.min}"` : ""}${node.max !== undefined ? ` max="${node.max}"` : ""}${node.step !== undefined ? ` step="${node.step}"` : ""}`
          : "";
      return `<label class="iui-field"><span class="iui-field-label">${escapeHtml(node.label)}</span><input class="iui-control" type="${node.inputType}" value="${escapeHtml(node.value)}" placeholder="${escapeHtml(node.placeholder)}"${nameAttr}${numAttrs}></label>`;
    }

    case "button": {
      ctx.interactive = true;
      const isSubmit = node.action === "submit";
      const attrs = [
        `type="${isSubmit ? "submit" : "button"}"`,
        `class="iui-btn${toneClass(node.tone)}"`,
        `data-iui-action="${escapeHtml(node.action)}"`,
      ];
      if (node.target) attrs.push(`data-iui-target="${escapeHtml(node.target)}"`);
      if (node.value !== "") attrs.push(`data-iui-value="${escapeHtml(node.value)}"`);
      if (node.action === "increment") attrs.push(`data-iui-step="${node.step}"`);
      if (node.text) attrs.push(`data-iui-copy-text="${escapeHtml(node.text)}"`);
      return `<button ${attrs.join(" ")}>${escapeHtml(node.label)}</button>`;
    }

    case "progress": {
      const pct = Math.max(0, Math.min(100, (node.value / node.max) * 100));
      const bindAttr = node.bind ? ` data-iui-bind-progress="${escapeHtml(node.bind)}"` : "";
      const bindTextAttr = node.bind ? ` data-iui-bind="${escapeHtml(node.bind)}"` : "";
      return `<div class="iui-progress-block${toneClass(node.tone)}"${bindAttr} data-iui-max="${node.max}">
        <div class="iui-progress-head">
          <span class="iui-progress-label">${escapeHtml(node.label || "进度")}</span>
          <span class="iui-progress-value"><span${bindTextAttr}>${escapeHtml(String(node.value))}</span> / ${escapeHtml(String(node.max))}</span>
        </div>
        <div class="iui-progress-track" role="progressbar" aria-valuemin="0" aria-valuemax="${node.max}" aria-valuenow="${node.value}" aria-label="${escapeHtml(node.label || "进度")}">
          <div class="iui-progress-fill" style="width:${pct.toFixed(1)}%"></div>
        </div>
      </div>`;
    }

    case "chart":
      return node.chartType === "sparkline" ? renderSparklineChart(node) : renderBarChart(node);

    case "text":
      return `<p class="iui-text">${renderInlineText(node.text)}</p>`;

    case "pending":
      return `<div class="iui-pending" role="status">
        <div class="iui-pending-head"><span class="iui-pending-dot"></span><span>${node.kind === "json" ? "正在流式解析 ui-spec 组件…" : `正在流式生成 ${escapeHtml(node.tagName || "组件")}…`}</span></div>
        ${node.raw ? `<pre class="iui-pending-raw">${escapeHtml(node.raw)}</pre>` : ""}
      </div>`;

    case "escaped":
      return `<div class="iui-escaped" title="非白名单或格式异常内容已安全转义"><code>${escapeHtml(node.raw)}</code></div>`;

    default:
      return "";
  }
}

export function renderAstRoot(compiled, options = {}) {
  const ctx = { interactive: false };
  const id = `iui-${++instanceSeq}`;
  const body = (compiled.nodes || []).map((n) => renderNode(n, ctx)).join("");
  const warnings = compiled.warnings || [];
  const warningHtml =
    warnings.length && options.showWarnings !== false
      ? `<div class="iui-warnings" role="note">${escapeHtml(warnings.slice(0, 3).join(" · "))}</div>`
      : "";
  const statusHtml = ctx.interactive
    ? `<div class="iui-status" role="status" aria-live="polite" hidden></div>`
    : "";

  return `<div class="iui-root${compiled.pending ? " is-streaming" : ""}" data-iui-instance="${id}" data-iui-pending="${compiled.pending ? "true" : "false"}" data-iui-initial-state="${encodeJsonAttr(compiled.initialState)}">${body}${warningHtml}${statusHtml}</div>`;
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
  const mdRenderer =
    typeof options.renderMarkdown === "function" ? options.renderMarkdown : defaultEscapeMarkdown;
  const segments = parseUiSegments(raw, {
    streaming: Boolean(options.streaming),
    allowJsonFence: options.allowJsonFence !== false,
    maxNodes: options.maxNodes,
  });

  if (!segments.length) return "";

  return segments
    .map((seg) => {
      if (seg.kind === "markdown") return mdRenderer(seg.text);
      return renderAstRoot(seg, { showWarnings: options.showWarnings !== false });
    })
    .join("");
}
