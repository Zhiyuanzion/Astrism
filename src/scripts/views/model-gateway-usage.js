import { escapeHtml, formatCompactNumber } from "../store.js";
import { formatShortDateTime, showConfirmDialog } from "../ui-utils.js";

/**
 * Magpie-parity Usage Analytics Dashboard for Astrism's native Model Gateway.
 * Includes: 4-KPI summary, 12-month heatmap / weekly bars / cumulative area chart,
 * 3-column cross-filter distribution cards, sortable breakdown table, and recent request log.
 */
export function createGatewayUsageController(hostEl, { onPeriodChange, onClearUsage }) {
  const state = {
    range: "30d",
    activityMode: "daily", // "daily" | "weekly" | "cumulative"
    dim: "models", // "models" | "providers" | "agents" | "series" | "recent"
    providerFilter: "",
    modelFilter: "",
    agentFilter: "",
    dateFilter: "",
    sortKey: "calls",
    sortAsc: false,
  };

  let tooltipEl = null;
  function ensureTooltip() {
    if (!tooltipEl) {
      tooltipEl = document.createElement("div");
      tooltipEl.className = "gw-um-tooltip is-hidden";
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
    list.sort((a, b) => String(a.id || a.host).localeCompare(String(b.id || b.host)));
    if (state.range === "7d") return list.slice(-7);
    if (state.range === "14d") return list.slice(-14);
    if (state.range === "30d") return list.slice(-30);
    return list;
  }

  function buildYearlyActivityChart(allSeries) {
    const rawList = Array.isArray(allSeries) ? allSeries : [];
    const byDay = new Map();
    let latestYear = new Date().getFullYear();

    for (const s of rawList) {
      const rawId = String(s.id || s.host || s.name || "");
      const m = /^(\d{4})-(\d{2})-(\d{2})/.exec(rawId);
      if (!m) continue;
      const y = Number(m[1]);
      if (y > latestYear || byDay.size === 0) latestYear = y;
      const iso = `${m[1]}-${m[2]}-${m[3]}`;
      const fresh = (Number(s.input_tokens) || 0) + (Number(s.output_tokens) || 0);
      const cache = Number(s.cache_read_tokens) || 0;
      const prev = byDay.get(iso);
      byDay.set(iso, {
        id: rawId,
        iso,
        fresh: (prev?.fresh || 0) + fresh,
        cache: (prev?.cache || 0) + cache,
        total: (prev?.total || 0) + fresh + cache,
        calls: (prev?.calls || 0) + (Number(s.calls) || 0),
        errors: (prev?.errors || 0) + (Number(s.errors) || 0),
        cost: (prev?.cost || 0) + (Number(s.cost) || 0),
      });
    }

    const jan1 = new Date(latestYear, 0, 1);
    const dec31 = new Date(latestYear, 11, 31);
    const startDow = jan1.getDay();
    const totalDays = Math.round((dec31 - jan1) / 86400000) + 1;
    const weeks = Math.ceil((startDow + totalDays) / 7);

    const dayCells = [];
    const monthCol = new Array(12).fill(-1);
    for (let d = 0; d < totalDays; d++) {
      const dt = new Date(latestYear, 0, 1 + d);
      const mm = dt.getMonth();
      const iso = `${latestYear}-${String(mm + 1).padStart(2, "0")}-${String(dt.getDate()).padStart(2, "0")}`;
      const slot = startDow + d;
      const col = Math.floor(slot / 7);
      const row = slot % 7;
      if (monthCol[mm] === -1) monthCol[mm] = col;
      const hit = byDay.get(iso);
      dayCells.push({
        iso,
        id: hit?.id || iso,
        col,
        row,
        fresh: hit?.fresh || 0,
        cache: hit?.cache || 0,
        total: hit?.total || 0,
        calls: hit?.calls || 0,
        errors: hit?.errors || 0,
        cost: hit?.cost || 0,
        hasData: Boolean(hit),
      });
    }

    const nonZero = dayCells.map((c) => c.total || c.calls).filter((v) => v > 0).sort((a, b) => a - b);
    const maxDay = nonZero.length ? nonZero[nonZero.length - 1] : 0;
    const q = (p) => nonZero[Math.min(nonZero.length - 1, Math.floor(nonZero.length * p))] || 0;
    const t1 = q(0.25);
    const t2 = q(0.5);
    const t3 = q(0.75);
    const levelOf = (val) => {
      if (!val || val <= 0 || maxDay <= 0) return 0;
      if (nonZero.length < 4) {
        const r = val / maxDay;
        return r <= 0.25 ? 1 : r <= 0.5 ? 2 : r <= 0.75 ? 3 : 4;
      }
      if (val <= t1) return 1;
      if (val <= t2) return 2;
      if (val <= t3) return 3;
      return 4;
    };

    const padL = 4;
    const padR = 4;
    const padT = 6;
    const padB = 24;
    const cell = 13;
    const gap = 3.5;
    const step = cell + gap;
    const W = padL + weeks * step - gap + padR;
    const H = padT + 7 * step - gap + padB;

    const monthLabelsHtml = monthCol
      .map((col, idx) => {
        if (col < 0) return "";
        const x = padL + col * step;
        return `<text class="gw-um-month-label" x="${x}" y="${H - 5}">${idx + 1}月</text>`;
      })
      .join("");

    if (state.activityMode === "weekly") {
      const weekBuckets = Array.from({ length: weeks }, (_, w) => ({
        week: w,
        startIso: "",
        endIso: "",
        fresh: 0,
        cache: 0,
        total: 0,
        calls: 0,
        cost: 0,
      }));
      for (const c of dayCells) {
        const b = weekBuckets[c.col];
        if (!b.startIso) b.startIso = c.iso;
        b.endIso = c.iso;
        b.fresh += c.fresh;
        b.cache += c.cache;
        b.total += c.total;
        b.calls += c.calls;
        b.cost += c.cost;
      }
      const maxWeek = Math.max(1, ...weekBuckets.map((b) => b.total));
      const plotH = H - padT - padB;
      const bars = weekBuckets
        .map((b, idx) => {
          const x = padL + idx * step;
          const h = b.total > 0 ? Math.max(4, (b.total / maxWeek) * plotH) : 3;
          const y = padT + plotH - h;
          const r = b.total / maxWeek;
          const lvl = b.total === 0 ? 0 : r <= 0.25 ? 1 : r <= 0.5 ? 2 : r <= 0.75 ? 3 : 4;
          return `<rect class="gw-um-hm-cell is-l${lvl}" data-hm-kind="week" data-hm-idx="${idx}" x="${x}" y="${y}" width="${cell}" height="${h}" rx="3.5" />`;
        })
        .join("");

      return {
        mode: "weekly",
        items: weekBuckets,
        html: `
          <svg class="gw-um-year-svg" viewBox="0 0 ${W} ${H}" preserveAspectRatio="xMidYMid meet" role="img" aria-label="每周 Token 活动">
            ${bars}
            ${monthLabelsHtml}
          </svg>
        `,
      };
    }

    if (state.activityMode === "cumulative") {
      let acc = 0;
      const cumPoints = dayCells.map((c) => {
        acc += c.total;
        return { ...c, cumulative: acc };
      });
      const maxCum = Math.max(1, acc);
      const plotW = W - padL - padR;
      const plotH = H - padT - padB;
      const coords = cumPoints.map((p, i) => {
        const x = padL + (i / Math.max(1, cumPoints.length - 1)) * plotW;
        const y = padT + plotH - (p.cumulative / maxCum) * (plotH - 6) - 2;
        return [x, y];
      });
      const linePath = coords.map(([x, y], i) => `${i === 0 ? "M" : "L"}${x.toFixed(1)},${y.toFixed(1)}`).join(" ");
      const areaPath = `${linePath} L${(padL + plotW).toFixed(1)},${(padT + plotH).toFixed(1)} L${padL.toFixed(1)},${(padT + plotH).toFixed(1)} Z`;
      const hitStep = Math.max(1, Math.floor(cumPoints.length / 53));
      const hitRects = [];
      for (let i = 0; i < cumPoints.length; i += hitStep) {
        const x = coords[i][0];
        const w = Math.max(6, plotW / 53);
        hitRects.push(
          `<rect class="gw-um-col-hit" data-hm-kind="cum" data-hm-idx="${i}" x="${(x - w / 2).toFixed(1)}" y="${padT}" width="${w.toFixed(1)}" height="${plotH}" />`
        );
      }

      return {
        mode: "cumulative",
        items: cumPoints,
        html: `
          <svg class="gw-um-year-svg" viewBox="0 0 ${W} ${H}" preserveAspectRatio="xMidYMid meet" role="img" aria-label="累计 Token 总量">
            <defs>
              <linearGradient id="gw-um-cum-fill" x1="0" y1="0" x2="0" y2="1">
                <stop offset="0%" stop-color="#0b72f5" stop-opacity="0.28" />
                <stop offset="100%" stop-color="#0b72f5" stop-opacity="0.02" />
              </linearGradient>
            </defs>
            <path d="${areaPath}" fill="url(#gw-um-cum-fill)" />
            <path d="${linePath}" fill="none" stroke="#0b72f5" stroke-width="2" stroke-linejoin="round" stroke-linecap="round" />
            <text class="gw-um-month-label" x="${W - padR}" y="${padT + 10}" text-anchor="end">累计 ${formatCompactNumber(acc)}</text>
            ${hitRects.join("")}
            ${monthLabelsHtml}
          </svg>
        `,
      };
    }

    const rects = dayCells
      .map((c, idx) => {
        const x = padL + c.col * step;
        const y = padT + c.row * step;
        const lvl = levelOf(c.total || c.calls);
        const isSel = c.hasData && state.dateFilter === c.id;
        return `<rect class="gw-um-hm-cell is-l${lvl} ${isSel ? "is-selected" : ""}" data-hm-kind="day" data-hm-idx="${idx}" x="${x.toFixed(1)}" y="${y.toFixed(1)}" width="${cell}" height="${cell}" rx="3.4" />`;
      })
      .join("");

    return {
      mode: "daily",
      items: dayCells,
      html: `
        <svg class="gw-um-year-svg" viewBox="0 0 ${W} ${H}" preserveAspectRatio="xMidYMid meet" role="img" aria-label="Token 活动热力图">
          ${rects}
          ${monthLabelsHtml}
        </svg>
      `,
    };
  }

  function renderDimDistribution(title, rows, activeVal, filterKind) {
    if (!rows.length) {
      return `
        <div class="gw-um-dim-card">
          <div class="gw-um-dim-title"><span>${escapeHtml(title)}</span></div>
          <div style="font-size:11.5px;color:var(--ink-muted);padding:6px 0;">暂无数据</div>
        </div>
      `;
    }
    const topRows = rows.slice(0, 5);
    const maxVal = Math.max(
      1,
      ...topRows.map((r) => (r.input_tokens || 0) + (r.output_tokens || 0) + (r.cache_read_tokens || 0) || r.calls || 0)
    );
    return `
      <div class="gw-um-dim-card">
        <div class="gw-um-dim-title">
          <span>${escapeHtml(title)}</span>
          <span style="font-weight:400;color:var(--ink-muted);">点击筛选</span>
        </div>
        ${topRows
          .map((r) => {
            const key = r.name || r.id;
            const total = (r.input_tokens || 0) + (r.output_tokens || 0) + (r.cache_read_tokens || 0);
            const metric = total || r.calls || 0;
            const pct = Math.max(3, (metric / maxVal) * 100);
            const isAct = activeVal === key;
            const displayMetric = total > 0 ? formatCompactNumber(total) : `${r.calls} 次`;
            return `
              <button type="button" class="gw-um-dim-row ${isAct ? "is-active" : ""}" data-filter-kind="${filterKind}" data-filter-val="${escapeHtml(key)}">
                <div class="gw-um-dim-row-top">
                  <span style="overflow:hidden;text-overflow:ellipsis;white-space:nowrap;">${escapeHtml(key)}</span>
                  <span>${displayMetric}</span>
                </div>
                <div class="gw-um-dim-bar-track"><div class="gw-um-dim-bar-fill" style="width:${pct}%"></div></div>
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
      const pf = state.providerFilter.toLowerCase();
      rows = rows.filter(
        (r) =>
          String(r.provider || r.route || "").toLowerCase() === pf ||
          String(r.name || r.id).toLowerCase() === pf
      );
    }
    if (state.modelFilter && (state.dim === "models" || state.dim === "recent")) {
      rows = rows.filter((r) => String(r.model || r.name || r.id) === state.modelFilter);
    }
    if (state.agentFilter && (state.dim === "agents" || state.dim === "recent")) {
      rows = rows.filter((r) => String(r.agent || r.name || r.id) === state.agentFilter);
    }
    if (state.dateFilter && state.dim === "series") {
      rows = rows.filter((r) => String(r.id || r.host) === state.dateFilter);
    }
    if (state.dim === "recent") return rows;

    const valOf = (r) => {
      switch (state.sortKey) {
        case "input": return Number(r.input_tokens) || 0;
        case "output": return Number(r.output_tokens) || 0;
        case "cache": return Number(r.cache_read_tokens) || 0;
        case "cost": return Number(r.cost) || 0;
        case "ttft": return Number(r.ttft_ms) || 0;
        default: return Number(r.calls) || 0;
      }
    };
    if (state.dim !== "series") {
      rows.sort((a, b) => (state.sortAsc ? valOf(a) - valOf(b) : valOf(b) - valOf(a)));
    }
    return rows;
  }

  function render(usage) {
    const data = usage || {
      period: state.range,
      calls: 0,
      errors: 0,
      retried: 0,
      canceled: 0,
      input_tokens: 0,
      output_tokens: 0,
      cache_read_tokens: 0,
      cost: 0,
      ttft_ms: null,
      avg_duration_ms: null,
      models: [],
      providers: [],
      agents: [],
      sessions: [],
      series: [],
      recent: [],
    };
    const activity = buildYearlyActivityChart(data.series || []);
    const totalFresh = (Number(data.input_tokens) || 0) + (Number(data.output_tokens) || 0);
    const totalCache = Number(data.cache_read_tokens) || 0;
    const totalTok = totalFresh + totalCache;
    const cacheRatio = totalTok > 0 ? ((totalCache / totalTok) * 100).toFixed(1) : "0.0";
    const totalCost = Number(data.cost) || 0;
    const ttftText =
      data.ttft_ms !== null && data.ttft_ms !== undefined
        ? `${(Number(data.ttft_ms) / 1000).toFixed(2)}s`
        : "--";
    const durText =
      data.avg_duration_ms !== null && data.avg_duration_ms !== undefined
        ? `平均总耗时 ${(Number(data.avg_duration_ms) / 1000).toFixed(2)}s`
        : "全上游均值";

    const filterChips = [
      state.providerFilter && { key: "providerFilter", label: `供应商: ${state.providerFilter}` },
      state.modelFilter && { key: "modelFilter", label: `模型: ${state.modelFilter}` },
      state.agentFilter && { key: "agentFilter", label: `来源: ${state.agentFilter}` },
      state.dateFilter && { key: "dateFilter", label: `日期: ${state.dateFilter}` },
    ].filter(Boolean);

    const dims = [
      { id: "models", label: "按模型" },
      { id: "providers", label: "按供应商" },
      { id: "agents", label: "按来源" },
      { id: "series", label: "每日历史" },
      { id: "recent", label: `最近请求 (${(data.recent || []).length})` },
    ];

    let tableHtml = "";
    const rows = getFilteredSortedRows(data);
    if (state.dim === "recent") {
      tableHtml = rows.length
        ? `
          <table class="gw-table">
            <thead>
              <tr>
                <th>时间</th>
                <th>供应商</th>
                <th>模型</th>
                <th>状态</th>
                <th>输入 / 输出 / 缓存</th>
                <th>TTFT</th>
                <th>总耗时</th>
                <th>估算费用</th>
              </tr>
            </thead>
            <tbody>
              ${rows
                .map((r) => {
                  const ok = r.status !== "error" && r.status !== "canceled";
                  const ttft = r.ttft_ms != null ? `${(Number(r.ttft_ms) / 1000).toFixed(2)}s` : "--";
                  const dur = r.duration_ms != null ? `${(Number(r.duration_ms) / 1000).toFixed(2)}s` : "--";
                  const statusLabel = r.status === "error" ? "失败" : r.status === "canceled" ? "取消" : "成功";
                  return `
                    <tr>
                      <td style="font-family:var(--font-mono);white-space:nowrap;">${escapeHtml(formatShortDateTime(r.time_ms))}</td>
                      <td><span class="tag">${escapeHtml(r.route || r.provider_id || "-")}</span></td>
                      <td style="font-family:var(--font-mono);font-weight:600;">${escapeHtml(r.model || "-")}</td>
                      <td title="${escapeHtml(r.error || "")}">
                        <span class="gw-status-pill ${ok ? "is-ok" : "is-error"}">${statusLabel}</span>
                        ${r.retried ? `<span class="tag" style="margin-left:4px;">重试 ${r.retried}</span>` : ""}
                      </td>
                      <td style="font-family:var(--font-mono);">
                        ${r.input != null ? formatCompactNumber(r.input) : "—"} /
                        ${r.output != null ? formatCompactNumber(r.output) : "—"} /
                        ${r.cached != null ? formatCompactNumber(r.cached) : "—"}
                      </td>
                      <td style="font-family:var(--font-mono);">${ttft}</td>
                      <td style="font-family:var(--font-mono);">${dur}</td>
                      <td style="font-family:var(--font-mono);font-weight:600;">$${Number(r.cost || 0).toFixed(4)}</td>
                    </tr>`;
                })
                .join("")}
            </tbody>
          </table>`
        : `<div class="empty-state">暂无本机请求记录</div>`;
    } else {
      const sortArrow = (k) => (state.sortKey === k ? (state.sortAsc ? " ↑" : " ↓") : "");
      tableHtml = rows.length
        ? `
          <table class="gw-table">
            <thead>
              <tr>
                <th>${state.dim === "series" ? "日期" : "名称 / ID"}</th>
                <th>来源 / 标识</th>
                <th class="is-sortable" data-sort="calls">调用 (错/重/取)${sortArrow("calls")}</th>
                <th class="is-sortable" data-sort="input">输入${sortArrow("input")}</th>
                <th class="is-sortable" data-sort="output">输出${sortArrow("output")}</th>
                <th class="is-sortable" data-sort="cache">缓存${sortArrow("cache")}</th>
                <th class="is-sortable" data-sort="cost">估算费用${sortArrow("cost")}</th>
                <th class="is-sortable" data-sort="ttft">平均 TTFT${sortArrow("ttft")}</th>
              </tr>
            </thead>
            <tbody>
              ${rows
                .map((r) => {
                  const source =
                    state.dim === "series"
                      ? r.host || "-"
                      : [r.provider, r.host].filter(Boolean).join(" · ") || "-";
                  const ttft = r.ttft_ms != null ? `${(Number(r.ttft_ms) / 1000).toFixed(2)}s` : "--";
                  return `
                    <tr>
                      <td style="font-family:var(--font-mono);font-weight:600;">${escapeHtml(r.name || r.id)}</td>
                      <td style="font-family:var(--font-mono);color:var(--ink-soft);">${escapeHtml(source)}</td>
                      <td style="font-family:var(--font-mono);">${r.calls} <span style="color:var(--ink-muted);">(${r.errors || 0}/${r.retried || 0}/${r.canceled || 0})</span></td>
                      <td style="font-family:var(--font-mono);">${formatCompactNumber(r.input_tokens)}</td>
                      <td style="font-family:var(--font-mono);">${formatCompactNumber(r.output_tokens)}</td>
                      <td style="font-family:var(--font-mono);">${formatCompactNumber(r.cache_read_tokens)}</td>
                      <td style="font-family:var(--font-mono);font-weight:600;">$${Number(r.cost || 0).toFixed(3)}</td>
                      <td style="font-family:var(--font-mono);">${ttft}</td>
                    </tr>`;
                })
                .join("")}
            </tbody>
          </table>`
        : `<div class="empty-state">当前筛选条件下暂无本机用量数据</div>`;
    }

    hostEl.innerHTML = `
      <div class="gw-um-panel">
        <div class="gw-um-toolbar">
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

          <div style="display:flex;gap:8px;align-items:center;flex-wrap:wrap;">
            <div class="tab-group">
              ${dims
                .map(
                  (d) =>
                    `<button type="button" class="tab-btn ${state.dim === d.id ? "is-active" : ""}" data-um-dim="${d.id}">${d.label}</button>`
                )
                .join("")}
            </div>
            <button type="button" class="btn btn-sm" id="gw-um-clear-usage" title="清空本机记录的 model-usage.jsonl">清空统计</button>
          </div>
        </div>

        ${
          filterChips.length
            ? `
          <div class="gw-um-filter-bar">
            <span style="color:var(--ink-muted);">交叉筛选:</span>
            ${filterChips
              .map(
                (c) =>
                  `<button type="button" class="gw-um-filter-chip" data-clear-filter="${c.key}">${escapeHtml(c.label)} ×</button>`
              )
              .join("")}
            <button type="button" class="btn btn-sm" id="gw-um-clear-all" style="margin-left:auto;">清除筛选</button>
          </div>`
            : ""
        }

        <div class="gw-um-stats">
          <div class="gw-um-stat">
            <span class="gw-um-stat-k">累计 Token 吞吐</span>
            <span class="gw-um-stat-v">${formatCompactNumber(totalTok)}</span>
            <span class="gw-um-stat-s">净消耗 ${formatCompactNumber(totalFresh)} · 缓存 ${formatCompactNumber(totalCache)}</span>
          </div>
          <div class="gw-um-stat">
            <span class="gw-um-stat-k">缓存命中占比</span>
            <span class="gw-um-stat-v">${cacheRatio}%</span>
            <span class="gw-um-stat-s">总调用 ${formatCompactNumber(data.calls)} · 错误 ${data.errors || 0}</span>
          </div>
          <div class="gw-um-stat">
            <span class="gw-um-stat-k">估算费用 (${escapeHtml(state.range)})</span>
            <span class="gw-um-stat-v">$${totalCost.toFixed(2)}</span>
            <span class="gw-um-stat-s">按主流模型公开单价估算</span>
          </div>
          <div class="gw-um-stat">
            <span class="gw-um-stat-k">平均首字 TTFT</span>
            <span class="gw-um-stat-v">${ttftText}</span>
            <span class="gw-um-stat-s">${escapeHtml(durText)}</span>
          </div>
        </div>

        <div class="gw-um-chart-card">
          <div class="gw-um-chart-head">
            <strong style="font-size:14px;font-weight:600;color:var(--ink);">Token 活动</strong>
            <div class="gw-um-activity-tabs" role="tablist" aria-label="Token 活动视图">
              <button type="button" class="gw-um-act-tab ${state.activityMode === "daily" ? "is-active" : ""}" data-um-act="daily" role="tab">每天</button>
              <button type="button" class="gw-um-act-tab ${state.activityMode === "weekly" ? "is-active" : ""}" data-um-act="weekly" role="tab">每周</button>
              <button type="button" class="gw-um-act-tab ${state.activityMode === "cumulative" ? "is-active" : ""}" data-um-act="cumulative" role="tab">累计总量</button>
            </div>
          </div>
          <div style="overflow-x:auto;">${activity.html}</div>
        </div>

        <div class="gw-um-dim-grid">
          ${renderDimDistribution("按供应商分布", data.providers || [], state.providerFilter, "providerFilter")}
          ${renderDimDistribution("按模型分布", data.models || [], state.modelFilter, "modelFilter")}
          ${renderDimDistribution("按来源分布", data.agents || [], state.agentFilter, "agentFilter")}
        </div>

        <div class="gw-table-wrap">${tableHtml}</div>
      </div>
    `;

    for (const btn of hostEl.querySelectorAll("[data-um-range]")) {
      btn.addEventListener("click", () => {
        state.range = btn.dataset.umRange;
        onPeriodChange?.(state.range);
      });
    }
    for (const btn of hostEl.querySelectorAll("[data-um-dim]")) {
      btn.addEventListener("click", () => {
        state.dim = btn.dataset.umDim;
        render(data);
      });
    }
    for (const chip of hostEl.querySelectorAll("[data-clear-filter]")) {
      chip.addEventListener("click", () => {
        state[chip.dataset.clearFilter] = "";
        render(data);
      });
    }
    hostEl.querySelector("#gw-um-clear-all")?.addEventListener("click", () => {
      state.providerFilter = "";
      state.modelFilter = "";
      state.agentFilter = "";
      state.dateFilter = "";
      render(data);
    });
    hostEl.querySelector("#gw-um-clear-usage")?.addEventListener("click", async () => {
      const ok = await showConfirmDialog({
        title: "清空本机模型用量统计？",
        message: "将删除本机记录的 model-usage.jsonl 历史请求与 Token 统计数据，此操作不可撤销。",
        confirmText: "确认清空",
        danger: true,
      });
      if (ok) await onClearUsage?.();
    });
    for (const dimBtn of hostEl.querySelectorAll("[data-filter-kind]")) {
      dimBtn.addEventListener("click", () => {
        const k = dimBtn.dataset.filterKind;
        const v = dimBtn.dataset.filterVal;
        state[k] = state[k] === v ? "" : v;
        render(data);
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
        render(data);
      });
    }
    for (const btn of hostEl.querySelectorAll("[data-um-act]")) {
      btn.addEventListener("click", () => {
        state.activityMode = btn.dataset.umAct;
        render(data);
      });
    }

    if (activity.items?.length) {
      for (const el of hostEl.querySelectorAll("[data-hm-idx]")) {
        const idx = Number(el.dataset.hmIdx);
        const kind = el.dataset.hmKind;
        const pt = activity.items[idx];
        if (!pt) continue;
        const tipHtml =
          kind === "week"
            ? `<strong>${escapeHtml(pt.startIso)} ~ ${escapeHtml(pt.endIso)}</strong><br/>周总 Token: ${formatCompactNumber(pt.total)}<br/>调用: ${pt.calls} · $${pt.cost.toFixed(2)}`
            : kind === "cum"
              ? `<strong>截至 ${escapeHtml(pt.iso)}</strong><br/>累计 Token: ${formatCompactNumber(pt.cumulative)}<br/>当日: ${formatCompactNumber(pt.total)}`
              : `<strong>${escapeHtml(pt.iso)}</strong><br/>总 Token: ${formatCompactNumber(pt.total)}<br/>净消耗: ${formatCompactNumber(pt.fresh)} · 缓存读: ${formatCompactNumber(pt.cache)}<br/>调用: ${pt.calls} (错 ${pt.errors || 0}) · $${pt.cost.toFixed(2)}`;
        el.addEventListener("pointerenter", (e) => {
          el.classList.add("is-hot");
          showTooltip(e.clientX, e.clientY, tipHtml);
        });
        el.addEventListener("pointermove", (e) => {
          showTooltip(e.clientX, e.clientY, tipHtml);
        });
        el.addEventListener("pointerleave", () => {
          el.classList.remove("is-hot");
          hideTooltip();
        });
        if (kind === "day" && pt.hasData) {
          el.addEventListener("click", () => {
            hideTooltip();
            state.dateFilter = state.dateFilter === pt.id ? "" : pt.id;
            if (state.dateFilter) state.dim = "series";
            render(data);
          });
        }
      }
    }
  }

  return {
    get period() { return state.range; },
    render,
    dispose: () => tooltipEl?.remove(),
  };
}
