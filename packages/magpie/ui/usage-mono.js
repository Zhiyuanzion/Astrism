import { escapeHtml, formatCompactNumber } from "astrism/scripts/store.js";
import { formatShortDateTime } from "astrism/scripts/ui-utils.js";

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
    activityMode: "daily", // "daily" | "weekly" | "cumulative"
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
      const next = {
        id: rawId,
        iso,
        fresh: (prev?.fresh || 0) + fresh,
        cache: (prev?.cache || 0) + cache,
        total: (prev?.total || 0) + fresh + cache,
        calls: (prev?.calls || 0) + (Number(s.calls) || 0),
        cost: (prev?.cost || 0) + (Number(s.cost) || 0),
      };
      byDay.set(iso, next);
    }

    // Full 12-month calendar for latestYear (Jan 1 .. Dec 31), matching 52-53 week grid
    const jan1 = new Date(latestYear, 0, 1);
    const dec31 = new Date(latestYear, 11, 31);
    const startDow = jan1.getDay(); // 0=Sun..6=Sat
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
        cost: hit?.cost || 0,
        hasData: Boolean(hit),
      });
    }

    const nonZero = dayCells.map((c) => c.total).filter((v) => v > 0).sort((a, b) => a - b);
    const maxDay = nonZero.length ? nonZero[nonZero.length - 1] : 0;
    const q = (p) => nonZero[Math.min(nonZero.length - 1, Math.floor(nonZero.length * p))] || 0;
    const t1 = q(0.25);
    const t2 = q(0.5);
    const t3 = q(0.75);
    const levelOf = (total) => {
      if (!total || total <= 0 || maxDay <= 0) return 0;
      if (nonZero.length < 4) {
        const r = total / maxDay;
        return r <= 0.25 ? 1 : r <= 0.5 ? 2 : r <= 0.75 ? 3 : 4;
      }
      if (total <= t1) return 1;
      if (total <= t2) return 2;
      if (total <= t3) return 3;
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
        return `<text class="um-month-label" x="${x}" y="${H - 5}">${idx + 1}月</text>`;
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
          const lvl = b.total === 0 ? 0 : b.total / maxWeek <= 0.25 ? 1 : b.total / maxWeek <= 0.5 ? 2 : b.total / maxWeek <= 0.75 ? 3 : 4;
          return `<rect class="um-hm-cell is-l${lvl}" data-hm-kind="week" data-hm-idx="${idx}" x="${x}" y="${y}" width="${cell}" height="${h}" rx="3.5" />`;
        })
        .join("");

      return {
        mode: "weekly",
        items: weekBuckets,
        html: `
          <svg class="um-year-svg" viewBox="0 0 ${W} ${H}" preserveAspectRatio="xMidYMid meet" role="img" aria-label="每周 Token 活动">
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
          `<rect class="um-col-hit" data-hm-kind="cum" data-hm-idx="${i}" x="${(x - w / 2).toFixed(1)}" y="${padT}" width="${w.toFixed(1)}" height="${plotH}" />`
        );
      }

      return {
        mode: "cumulative",
        items: cumPoints,
        html: `
          <svg class="um-year-svg" viewBox="0 0 ${W} ${H}" preserveAspectRatio="xMidYMid meet" role="img" aria-label="累计 Token 总量">
            <defs>
              <linearGradient id="um-cum-fill" x1="0" y1="0" x2="0" y2="1">
                <stop offset="0%" stop-color="#0b72f5" stop-opacity="0.28" />
                <stop offset="100%" stop-color="#0b72f5" stop-opacity="0.02" />
              </linearGradient>
            </defs>
            <path d="${areaPath}" fill="url(#um-cum-fill)" />
            <path d="${linePath}" fill="none" stroke="#0b72f5" stroke-width="2" stroke-linejoin="round" stroke-linecap="round" />
            <text class="um-month-label" x="${W - padR}" y="${padT + 10}" text-anchor="end">累计 ${formatCompactNumber(acc)}</text>
            ${hitRects.join("")}
            ${monthLabelsHtml}
          </svg>
        `,
      };
    }

    // Default: "daily" full 12-month calendar heatmap
    const rects = dayCells
      .map((c, idx) => {
        const x = padL + c.col * step;
        const y = padT + c.row * step;
        const lvl = levelOf(c.total);
        const isSel = c.hasData && state.dateFilter === c.id;
        return `<rect class="um-hm-cell is-l${lvl} ${isSel ? "is-selected" : ""}" data-hm-kind="day" data-hm-idx="${idx}" x="${x.toFixed(1)}" y="${y.toFixed(1)}" width="${cell}" height="${cell}" rx="3.4" />`;
      })
      .join("");

    return {
      mode: "daily",
      items: dayCells,
      html: `
        <svg class="um-year-svg" viewBox="0 0 ${W} ${H}" preserveAspectRatio="xMidYMid meet" role="img" aria-label="Token 活动热力图">
          ${rects}
          ${monthLabelsHtml}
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
    const activity = buildYearlyActivityChart(usage?.series || []);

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
            <span class="um-stat-s">缓存读取 / 总 Token</span>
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
            <strong class="um-activity-title">Token 活动</strong>
            <div class="um-activity-tabs" role="tablist" aria-label="Token 活动视图">
              <button type="button" class="um-act-tab ${state.activityMode === "daily" ? "is-active" : ""}" data-um-act="daily" role="tab" aria-selected="${state.activityMode === "daily"}">每天</button>
              <button type="button" class="um-act-tab ${state.activityMode === "weekly" ? "is-active" : ""}" data-um-act="weekly" role="tab" aria-selected="${state.activityMode === "weekly"}">每周</button>
              <button type="button" class="um-act-tab ${state.activityMode === "cumulative" ? "is-active" : ""}" data-um-act="cumulative" role="tab" aria-selected="${state.activityMode === "cumulative"}">累计总量</button>
            </div>
          </div>
          <div class="um-chart-scroll">${activity.html}</div>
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

    for (const btn of hostEl.querySelectorAll("[data-um-act]")) {
      btn.addEventListener("click", () => {
        state.activityMode = btn.dataset.umAct;
        render(usage);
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
              : `<strong>${escapeHtml(pt.iso)}</strong><br/>总 Token: ${formatCompactNumber(pt.total)}<br/>净消耗: ${formatCompactNumber(pt.fresh)} · 缓存读: ${formatCompactNumber(pt.cache)}<br/>调用: ${pt.calls} · $${pt.cost.toFixed(2)}`;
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
            render(usage);
          });
        }
      }
    }
  }

  return {render,dispose:()=>tooltipEl?.remove()};
}
