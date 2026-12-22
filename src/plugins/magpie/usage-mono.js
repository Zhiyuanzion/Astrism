import { escapeHtml, formatCompactNumber } from "../../scripts/store.js";
import { formatShortDateTime } from "../../scripts/ui-utils.js";

function niceScale(maxVal) {
  if (!maxVal || maxVal <= 0) return 100;
  const exp = Math.floor(Math.log10(maxVal));
  const frac = maxVal / 10 ** exp;
  const step = frac <= 1.2 ? 1.2 : frac <= 2 ? 2 : frac <= 3 ? 3 : frac <= 5 ? 5 : 10;
  return step * 10 ** exp;
}

/**
 * Single-ink Iceberg Chart + Dimension Distribution + Sortable Cross-Filter Breakdown Table.
 */
export function createMonoUsageController(hostEl, { loadQuotaHistory }) {
  const state = {
    range: "30d",
    dim: "models",
    providerFilter: "",
    modelFilter: "",
    agentFilter: "",
    dateFilter: "",
    sortKey: "calls",
    sortAsc: false,
    cachedQuotaRows: null,
  };

  let tooltipEl = null;
  function ensureTooltip() {
    if (!tooltipEl) {
      tooltipEl = document.createElement("div");
      tooltipEl.className = "um-tooltip is-hidden";
      document.body.appendChild(tooltipEl);
    }
    return tooltipEl;
  }

  function hideTooltip() {
    if (tooltipEl) tooltipEl.classList.add("is-hidden");
  }

  function showTooltip(clientX, clientY, html) {
    const tip = ensureTooltip();
    tip.innerHTML = html;
    tip.classList.remove("is-hidden");
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const rect = tip.getBoundingClientRect();
    const x = Math.min(vw - rect.width - 10, Math.max(10, clientX + 12));
    const y = Math.min(vh - rect.height - 10, Math.max(10, clientY - rect.height - 10));
    tip.style.left = `${x}px`;
    tip.style.top = `${y}px`;
  }

  function filterSeries(rawSeries) {
    const list = Array.isArray(rawSeries) ? rawSeries.slice() : [];
    // Sort chronological oldest -> newest
    list.sort((a, b) => String(a.id || a.host).localeCompare(String(b.id || b.host)));
    if (state.range === "7d") return list.slice(-7);
    if (state.range === "14d") return list.slice(-14);
    if (state.range === "30d") return list.slice(-30);
    return list;
  }

  function buildIcebergSvg(series) {
    if (!series.length) {
      return `<div class="empty-state" style="padding:16px;">暂无时间序列数据</div>`;
    }
    const W = 760;
    const H = 228;
    const L = 56;
    const R = 16;
    const TOP = 16;
    const BOT = 28;
    const plotW = W - L - R;
    const plotH = H - TOP - BOT;

    const points = series.map((s) => {
      const fresh = (Number(s.input_tokens) || 0) + (Number(s.output_tokens) || 0);
      const cache = Number(s.cache_read_tokens) || 0;
      const calls = Number(s.calls) || 0;
      return {
        id: s.id || s.host || s.name,
        label: s.name || s.id,
        fresh,
        cache,
        total: fresh + cache,
        calls,
        cost: Number(s.cost) || 0,
      };
    });

    const maxFresh = Math.max(1, ...points.map((p) => p.fresh));
    const maxCache = Math.max(1, ...points.map((p) => p.cache));
    const freshCap = niceScale(maxFresh);
    const cacheCap = niceScale(maxCache);

    // Clamp waterline proportion so both fresh (above) and cache (below) stay clearly legible
    const ratio = freshCap / (freshCap + cacheCap);
    const clampedRatio = Math.max(0.28, Math.min(0.68, ratio));
    const waterY = TOP + plotH * clampedRatio;
    const aboveH = waterY - TOP;
    const belowH = TOP + plotH - waterY;

    const colW = plotW / points.length;
    const barW = Math.max(6, Math.min(28, colW * 0.64));
    const hatchId = "um-hatch-pattern";

    const colsHtml = points
      .map((p, idx) => {
        const cx = L + idx * colW + colW / 2;
        const bx = cx - barW / 2;
        const fh = p.fresh > 0 ? Math.max(2, (p.fresh / freshCap) * aboveH) : 0;
        const ch = p.cache > 0 ? Math.max(2, (p.cache / cacheCap) * belowH) : 0;
        const isSel = state.dateFilter === p.id;
        const showLabel = points.length <= 12 || idx % Math.ceil(points.length / 8) === 0 || idx === points.length - 1;

        return `
          <g class="um-col-group ${isSel ? "is-selected" : ""}" data-series-idx="${idx}" tabindex="0">
            <rect class="um-col-hit" x="${L + idx * colW}" y="${TOP}" width="${colW}" height="${plotH}" />
            ${
              p.calls === 0 && p.total === 0
                ? `<circle class="um-rest-dot" cx="${cx}" cy="${waterY}" r="3" />`
                : `
                  ${fh > 0 ? `<rect class="um-bar-fresh" x="${bx}" y="${waterY - fh}" width="${barW}" height="${fh}" rx="1.5" />` : ""}
                  ${ch > 0 ? `<rect class="um-bar-cache" x="${bx}" y="${waterY}" width="${barW}" height="${ch}" rx="1.5" fill="url(#${hatchId})" />` : ""}
                `
            }
            ${showLabel ? `<text class="um-axis-label" x="${cx}" y="${H - 8}" text-anchor="middle">${escapeHtml(p.label)}</text>` : ""}
          </g>
        `;
      })
      .join("");

    return {
      points,
      html: `
        <svg class="um-chart" viewBox="0 0 ${W} ${H}" role="img" aria-label="Token 消耗冰山图">
          <defs>
            <pattern id="${hatchId}" width="5" height="5" patternUnits="userSpaceOnUse" patternTransform="rotate(45)">
              <line x1="0" y1="0" x2="0" y2="5" stroke="currentColor" stroke-width="1.4" opacity="0.45" />
            </pattern>
          </defs>
          <line class="um-axis-line" x1="${L}" y1="${TOP}" x2="${W - R}" y2="${TOP}" />
          <line class="um-axis-line" x1="${L}" y1="${TOP + plotH}" x2="${W - R}" y2="${TOP + plotH}" />
          <line class="um-waterline" x1="${L}" y1="${waterY}" x2="${W - R}" y2="${waterY}" />
          <text class="um-axis-label" x="${L - 6}" y="${TOP + 8}" text-anchor="end">${formatCompactNumber(freshCap)}</text>
          <text class="um-axis-label" x="${L - 6}" y="${waterY + 3}" text-anchor="end">0</text>
          <text class="um-axis-label" x="${L - 6}" y="${TOP + plotH}" text-anchor="end">-${formatCompactNumber(cacheCap)}</text>
          ${colsHtml}
        </svg>
      `,
    };
  }

  function renderDimDistribution(title, rows, activeVal, onKind) {
    if (!rows.length) return "";
    const topRows = rows.slice(0, 5);
    const maxTotal = Math.max(
      1,
      ...topRows.map((r) => (r.input_tokens || 0) + (r.output_tokens || 0) + (r.cache_read_tokens || 0))
    );
    return `
      <div class="um-dim-card">
        <div class="um-dim-title">
          <span>${escapeHtml(title)}</span>
          <span style="font-weight:400;color:var(--ink-muted);">点击筛选</span>
        </div>
        ${topRows
          .map((r) => {
            const key = r.name || r.id;
            const total = (r.input_tokens || 0) + (r.output_tokens || 0) + (r.cache_read_tokens || 0);
            const pct = Math.max(3, (total / maxTotal) * 100);
            const isAct = activeVal === key;
            return `
              <button type="button" class="um-dim-row ${isAct ? "is-active" : ""}" data-filter-kind="${onKind}" data-filter-val="${escapeHtml(key)}">
                <div class="um-dim-row-top">
                  <span style="overflow:hidden;text-overflow:ellipsis;white-space:nowrap;">${escapeHtml(key)}</span>
                  <span>${formatCompactNumber(total)}</span>
                </div>
                <div class="um-dim-bar-track"><div class="um-dim-bar-fill" style="width:${pct}%"></div></div>
              </button>
            `;
          })
          .join("")}
      </div>
    `;
  }

  function getFilteredSortedRows(usage) {
    let rows = Array.isArray(usage?.[state.dim]) ? usage[state.dim].slice() : [];
    if (state.dim === "series") {
      rows = filterSeries(rows).reverse();
    }
    if (state.providerFilter) {
      rows = rows.filter(
        (r) =>
          String(r.provider || "").toLowerCase() === state.providerFilter.toLowerCase() ||
          String(r.name || r.id).toLowerCase() === state.providerFilter.toLowerCase()
      );
    }
    if (state.modelFilter && state.dim === "models") {
      rows = rows.filter((r) => String(r.name || r.id) === state.modelFilter);
    }
    if (state.agentFilter && state.dim === "agents") {
      rows = rows.filter((r) => String(r.name || r.id) === state.agentFilter);
    }
    if (state.dateFilter && state.dim === "series") {
      rows = rows.filter((r) => String(r.id || r.host) === state.dateFilter);
    }

    const valOf = (r) => {
      switch (state.sortKey) {
        case "input":
          return Number(r.input_tokens) || 0;
        case "output":
          return Number(r.output_tokens) || 0;
        case "cache":
          return Number(r.cache_read_tokens) || 0;
        case "cost":
          return Number(r.cost) || 0;
        case "ttft":
          return Number(r.ttft_ms) || 0;
        default:
          return Number(r.calls) || 0;
      }
    };
    if (state.dim !== "series") {
      rows.sort((a, b) => (state.sortAsc ? valOf(a) - valOf(b) : valOf(b) - valOf(a)));
    }
    return rows;
  }

  async function render(usage) {
    const series = filterSeries(usage?.series || []);
    const iceberg = buildIcebergSvg(series);

    const totalFresh = series.reduce((a, s) => a + (s.input_tokens || 0) + (s.output_tokens || 0), 0) ||
      ((usage?.input_tokens || 0) + (usage?.output_tokens || 0));
    const totalCache = series.reduce((a, s) => a + (s.cache_read_tokens || 0), 0) || (usage?.cache_read_tokens || 0);
    const totalTok = totalFresh + totalCache;
    const cacheRatio = totalTok > 0 ? ((totalCache / totalTok) * 100).toFixed(1) : "0.0";
    const totalCost = series.length ? series.reduce((a, s) => a + (Number(s.cost) || 0), 0) : Number(usage?.cost || 0);
    const ttftText =
      usage?.ttft_ms !== null && usage?.ttft_ms !== undefined
        ? `${(Number(usage.ttft_ms) / 1000).toFixed(2)}s`
        : "--";

    const hasFilters = Boolean(
      state.providerFilter || state.modelFilter || state.agentFilter || state.dateFilter
    );

    const filterChips = [
      state.providerFilter && { key: "providerFilter", label: `供应商: ${state.providerFilter}` },
      state.modelFilter && { key: "modelFilter", label: `模型: ${state.modelFilter}` },
      state.agentFilter && { key: "agentFilter", label: `Agent: ${state.agentFilter}` },
      state.dateFilter && { key: "dateFilter", label: `日期: ${state.dateFilter}` },
    ].filter(Boolean);

    const dims = [
      { id: "models", label: "按模型" },
      { id: "sessions", label: "按会话" },
      { id: "agents", label: "按 Agent" },
      { id: "providers", label: "按供应商" },
      { id: "series", label: "每日历史" },
      { id: "quotas_history", label: "额度历史" },
    ];

    let tableHtml = "";
    if (state.dim === "quotas_history") {
      if (!state.cachedQuotaRows) {
        tableHtml = `<div style="color:var(--ink-muted);padding:12px;">正在拉取额度历史...</div>`;
        hostEl.innerHTML = `<div class="um-panel">${tableHtml}</div>`;
        try {
          const res = await loadQuotaHistory();
          state.cachedQuotaRows = Array.isArray(res?.rows) ? res.rows : [];
        } catch (err) {
          tableHtml = `<div style="color:var(--danger);padding:12px;">${escapeHtml(String(err?.message || err))}</div>`;
          hostEl.innerHTML = `<div class="um-panel">${tableHtml}</div>`;
          return;
        }
      }
      tableHtml = state.cachedQuotaRows.length
        ? `
          <table class="history-table">
            <thead>
              <tr><th>服务</th><th>账号</th><th>窗口</th><th>剩余额度</th><th>采样时间</th><th>重置时间</th></tr>
            </thead>
            <tbody>
              ${state.cachedQuotaRows
                .slice(0, 60)
                .map(
                  (r) => `
                <tr>
                  <td><span class="tag">${escapeHtml(r.provider)}</span></td>
                  <td style="font-family:var(--font-mono)">${escapeHtml(r.user)}</td>
                  <td>${escapeHtml(r.window_name)}</td>
                  <td style="font-family:var(--font-mono);font-weight:600;">${r.left_pct != null ? `${Number(r.left_pct).toFixed(1)}%` : "--"}</td>
                  <td style="font-family:var(--font-mono)">${escapeHtml(formatShortDateTime(r.at))}</td>
                  <td style="font-family:var(--font-mono)">${escapeHtml(formatShortDateTime(r.resets_at))}</td>
                </tr>`
                )
                .join("")}
            </tbody>
          </table>`
        : `<div class="empty-state">暂无额度采样历史</div>`;
    } else {
      const rows = getFilteredSortedRows(usage);
      const sortArrow = (k) => (state.sortKey === k ? (state.sortAsc ? " ↑" : " ↓") : "");
      tableHtml = rows.length
        ? `
          <table class="history-table">
            <thead>
              <tr>
                <th>${state.dim === "series" ? "日期" : "名称 / ID"}</th>
                <th>来源 / 账号</th>
                <th class="is-sortable" data-sort="calls">调用${sortArrow("calls")}</th>
                <th class="is-sortable" data-sort="input">输入${sortArrow("input")}</th>
                <th class="is-sortable" data-sort="output">输出${sortArrow("output")}</th>
                <th class="is-sortable" data-sort="cache">缓存${sortArrow("cache")}</th>
                <th class="is-sortable" data-sort="cost">费用${sortArrow("cost")}</th>
                <th class="is-sortable" data-sort="ttft">TTFT${sortArrow("ttft")}</th>
              </tr>
            </thead>
            <tbody>
              ${rows
                .map((r) => {
                  const source =
                    state.dim === "series"
                      ? formatShortDateTime(r.host) || "-"
                      : [r.provider, r.host].filter(Boolean).join(" · ") || "-";
                  const ttft = r.ttft_ms ? `${(Number(r.ttft_ms) / 1000).toFixed(2)}s` : "--";
                  return `
                    <tr>
                      <td style="font-family:var(--font-mono);font-weight:600;">${escapeHtml(r.name || r.id)}</td>
                      <td style="font-family:var(--font-mono);color:var(--ink-soft);">${escapeHtml(source)}</td>
                      <td style="font-family:var(--font-mono);">${r.calls} <span style="color:var(--ink-muted);">(${r.errors}/${r.retried}/${r.canceled})</span></td>
                      <td style="font-family:var(--font-mono);">${formatCompactNumber(r.input_tokens)}</td>
                      <td style="font-family:var(--font-mono);">${formatCompactNumber(r.output_tokens)}</td>
                      <td style="font-family:var(--font-mono);">${formatCompactNumber(r.cache_read_tokens)}</td>
                      <td style="font-family:var(--font-mono);font-weight:600;">$${Number(r.cost || 0).toFixed(2)}</td>
                      <td style="font-family:var(--font-mono);">${ttft}</td>
                    </tr>`;
                })
                .join("")}
            </tbody>
          </table>`
        : `<div class="empty-state">当前筛选条件下暂无用量明细数据</div>`;
    }

    hostEl.innerHTML = `
      <div class="um-panel">
        <div class="um-toolbar">
          <div class="tab-group" role="group" aria-label="统计范围">
            ${[
              ["7d", "近 7 天"],
              ["14d", "14 天"],
              ["30d", "30 天"],
              ["all", "全部"],
            ]
              .map(
                ([r, lbl]) =>
                  `<button type="button" class="tab-btn ${state.range === r ? "is-active" : ""}" data-um-range="${r}">${lbl}</button>`
              )
              .join("")}
          </div>

          <div class="tab-group">
            ${dims
              .map(
                (d) =>
                  `<button type="button" class="tab-btn ${state.dim === d.id ? "is-active" : ""}" data-um-dim="${d.id}">${d.label}</button>`
              )
              .join("")}
          </div>
        </div>

        ${
          hasFilters
            ? `
          <div class="um-filter-bar">
            <span style="color:var(--ink-muted);">交叉筛选:</span>
            ${filterChips
              .map(
                (c) =>
                  `<button type="button" class="um-filter-chip" data-clear-filter="${c.key}">${escapeHtml(c.label)} ×</button>`
              )
              .join("")}
            <button type="button" class="btn btn-sm" id="um-clear-all" style="margin-left:auto;">清除筛选</button>
          </div>`
            : ""
        }

        <div class="um-stats">
          <div class="um-stat">
            <span class="um-stat-k">累计 Token 吞吐</span>
            <span class="um-stat-v">${formatCompactNumber(totalTok)}</span>
            <span class="um-stat-s">净消耗 ${formatCompactNumber(totalFresh)} · 缓存 ${formatCompactNumber(totalCache)}</span>
          </div>
          <div class="um-stat">
            <span class="um-stat-k">缓存命中占比</span>
            <span class="um-stat-v">${cacheRatio}%</span>
            <span class="um-stat-s">水线下斜线为缓存读取</span>
          </div>
          <div class="um-stat">
            <span class="um-stat-k">估算费用</span>
            <span class="um-stat-v">$${totalCost.toFixed(2)}</span>
            <span class="um-stat-s">${escapeHtml(state.range)} 周期汇总</span>
          </div>
          <div class="um-stat">
            <span class="um-stat-k">平均首字 TTFT</span>
            <span class="um-stat-v">${ttftText}</span>
            <span class="um-stat-s">全上游均值</span>
          </div>
        </div>

        <div class="um-chart-card">
          <div class="um-chart-head">
            <strong style="font-size:12.5px;">净消耗 vs 缓存读取冰山图</strong>
            <div class="um-legend">
              <span class="um-legend-item"><span class="um-swatch is-solid"></span>水线上：净消耗 (输入+输出)</span>
              <span class="um-legend-item"><span class="um-swatch is-hatch"></span>水线下：缓存读取</span>
            </div>
          </div>
          <div class="um-chart-scroll">${typeof iceberg === "string" ? iceberg : iceberg.html}</div>
        </div>

        <div class="um-dim-grid">
          ${renderDimDistribution("按供应商分布", usage?.providers || [], state.providerFilter, "providerFilter")}
          ${renderDimDistribution("按模型分布", usage?.models || [], state.modelFilter, "modelFilter")}
          ${renderDimDistribution("按 Agent 分布", usage?.agents || [], state.agentFilter, "agentFilter")}
        </div>

        <div style="overflow-x:auto;">${tableHtml}</div>
      </div>
    `;

    // Wire events
    for (const btn of hostEl.querySelectorAll("[data-um-range]")) {
      btn.addEventListener("click", () => {
        state.range = btn.dataset.umRange;
        render(usage);
      });
    }
    for (const btn of hostEl.querySelectorAll("[data-um-dim]")) {
      btn.addEventListener("click", () => {
        state.dim = btn.dataset.umDim;
        render(usage);
      });
    }
    for (const chip of hostEl.querySelectorAll("[data-clear-filter]")) {
      chip.addEventListener("click", () => {
        state[chip.dataset.clearFilter] = "";
        render(usage);
      });
    }
    hostEl.querySelector("#um-clear-all")?.addEventListener("click", () => {
      state.providerFilter = "";
      state.modelFilter = "";
      state.agentFilter = "";
      state.dateFilter = "";
      render(usage);
    });
    for (const dimBtn of hostEl.querySelectorAll("[data-filter-kind]")) {
      dimBtn.addEventListener("click", () => {
        const k = dimBtn.dataset.filterKind;
        const v = dimBtn.dataset.filterVal;
        state[k] = state[k] === v ? "" : v;
        render(usage);
      });
    }
    for (const th of hostEl.querySelectorAll("th[data-sort]")) {
      th.addEventListener("click", () => {
        const k = th.dataset.sort;
        if (state.sortKey === k) state.sortAsc = !state.sortAsc;
        else {
          state.sortKey = k;
          state.sortAsc = false;
        }
        render(usage);
      });
    }

    if (typeof iceberg !== "string" && iceberg.points?.length) {
      for (const col of hostEl.querySelectorAll(".um-col-group")) {
        const idx = Number(col.dataset.seriesIdx);
        const pt = iceberg.points[idx];
        if (!pt) continue;
        col.addEventListener("pointerenter", (e) => {
          col.classList.add("is-hot");
          showTooltip(
            e.clientX,
            e.clientY,
            `<strong>${escapeHtml(pt.id)}</strong><br/>净消耗: ${formatCompactNumber(pt.fresh)}<br/>缓存读: ${formatCompactNumber(pt.cache)}<br/>调用: ${pt.calls} · $${pt.cost.toFixed(2)}`
          );
        });
        col.addEventListener("pointermove", (e) => {
          showTooltip(
            e.clientX,
            e.clientY,
            `<strong>${escapeHtml(pt.id)}</strong><br/>净消耗: ${formatCompactNumber(pt.fresh)}<br/>缓存读: ${formatCompactNumber(pt.cache)}<br/>调用: ${pt.calls} · $${pt.cost.toFixed(2)}`
          );
        });
        col.addEventListener("pointerleave", () => {
          col.classList.remove("is-hot");
          hideTooltip();
        });
        col.addEventListener("click", () => {
          hideTooltip();
          state.dateFilter = state.dateFilter === pt.id ? "" : pt.id;
          if (state.dateFilter) state.dim = "series";
          render(usage);
        });
      }
    }
  }

  return {render,dispose:()=>tooltipEl?.remove()};
}
