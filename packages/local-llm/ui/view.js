import { escapeHtml, formatTime } from "astrism/scripts/store.js";

export function createLocalLlmState() {
  return {
    runtimes: [],
    onlineCount: 0,
    totalCount: 0,
    fetchedAtMs: 0,
    tab: "all",
    error: "",
    busy: false,
    copiedNote: "",
  };
}

function fmtCtx(n) {
  if (!n || !Number.isFinite(Number(n))) return "--";
  const v = Number(n);
  if (v >= 1024) return `${Math.round(v / 1024)}K`;
  return String(v);
}

function fmtBytes(bytes) {
  if (!bytes || !Number.isFinite(Number(bytes))) return "";
  const gib = Number(bytes) / (1024 ** 3);
  if (gib >= 1) return `${gib.toFixed(1)} GiB`;
  return `${Math.round(Number(bytes) / (1024 ** 2))} MiB`;
}

function fmtUptime(sec) {
  if (sec == null || !Number.isFinite(Number(sec))) return "";
  const s = Math.max(0, Math.floor(Number(sec)));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  if (h > 0) return `${h}h ${m}m`;
  if (m > 0) return `${m}m ${s % 60}s`;
  return `${s}s`;
}

function stateBadge(state) {
  switch (state) {
    case "generating":
      return { text: "生成中", cls: "is-active" };
    case "reading":
      return { text: "预填充中", cls: "is-warn" };
    case "loading":
      return { text: "加载中", cls: "is-warn" };
    case "idle":
      return { text: "空闲就绪", cls: "is-online" };
    case "unloaded":
      return { text: "未加载模型", cls: "is-muted" };
    default:
      return { text: "离线", cls: "is-offline" };
  }
}

function engineAccent(engine) {
  switch (engine) {
    case "polystrata":
      return "is-teal";
    case "llama.cpp":
      return "is-blue";
    case "ollama":
      return "is-violet";
    default:
      return "";
  }
}

function renderProgressBar(label, rightText, pct, warnAt = 80, dangerAt = 92) {
  const safePct = Math.max(0, Math.min(100, Number(pct) || 0));
  const fillCls = safePct >= dangerAt ? "is-danger" : safePct >= warnAt ? "is-warn" : "";
  return `
    <div class="lllm-meter">
      <div class="lllm-meter-head">
        <span>${escapeHtml(label)}</span>
        <strong class="lllm-mono">${escapeHtml(rightText)}</strong>
      </div>
      <div class="progress-track">
        <div class="progress-fill ${fillCls}" style="width:${safePct.toFixed(1)}%"></div>
      </div>
    </div>
  `;
}

function renderRuntimeCard(rt) {
  const badge = stateBadge(rt.state);
  const models = Array.isArray(rt.models) ? rt.models : [];
  const activeModel = rt.active_model || models[0]?.id || "未加载模型";
  const primaryModel = models.find((m) => m.id === activeModel) || models[0] || null;
  const levels = primaryModel?.reasoning_levels || [];

  const tags = [];
  if (rt.context_length) tags.push(`<span class="lllm-chip">${escapeHtml(fmtCtx(rt.context_length))} ctx</span>`);
  if (rt.slots_total > 0) {
    tags.push(`<span class="lllm-chip">槽位 ${rt.slots_busy || 0}/${rt.slots_total}</span>`);
  }
  if (rt.vision) tags.push(`<span class="lllm-chip is-accent">Vision</span>`);
  if (levels.length) {
    tags.push(`<span class="lllm-chip is-violet">思考: ${escapeHtml(levels.join(" / "))}</span>`);
  } else if (primaryModel?.reasoning) {
    tags.push(`<span class="lllm-chip is-violet">支持思考</span>`);
  }
  if (rt.engine_version) {
    tags.push(`<span class="lllm-chip">${escapeHtml(rt.engine_version)}</span>`);
  }

  const meters = [];
  if (rt.context_length && rt.context_used != null) {
    const ctxPct = (rt.context_used / rt.context_length) * 100;
    meters.push(
      renderProgressBar(
        "上下文 / KV 缓存",
        `${rt.context_used.toLocaleString()} / ${rt.context_length.toLocaleString()} (${ctxPct.toFixed(1)}%)`,
        ctxPct,
      ),
    );
  }
  if (rt.gpu && (rt.gpu.used_mib != null || rt.gpu.total_mib != null)) {
    const used = rt.gpu.used_mib ?? 0;
    const total = rt.gpu.total_mib;
    const extras = [];
    if (rt.gpu.util_pct != null) extras.push(`GPU ${rt.gpu.util_pct}%`);
    if (rt.gpu.temp_c != null) extras.push(`${rt.gpu.temp_c}°C`);
    if (rt.gpu.power_w != null) extras.push(`${rt.gpu.power_w}W`);
    const label = rt.gpu.name ? `显存 · ${rt.gpu.name}` : "显存占用";
    if (total) {
      const pct = (used / total) * 100;
      const right = `${(used / 1024).toFixed(1)} / ${(total / 1024).toFixed(1)} GiB${extras.length ? ` · ${extras.join(" · ")}` : ""}`;
      meters.push(renderProgressBar(label, right, pct, 85, 95));
    } else {
      meters.push(`
        <div class="lllm-stat-line">
          <span>${escapeHtml(label)}</span>
          <strong class="lllm-mono">${(used / 1024).toFixed(2)} GiB</strong>
        </div>
      `);
    }
  }
  if (rt.ram && rt.ram.used_gib != null && rt.ram.total_gib) {
    const pct = (rt.ram.used_gib / rt.ram.total_gib) * 100;
    meters.push(
      renderProgressBar("系统内存", `${rt.ram.used_gib} / ${rt.ram.total_gib} GiB`, pct, 82, 93),
    );
  }

  const perfItems = [];
  if (rt.tok_s != null) {
    perfItems.push(`<div class="lllm-mini-kpi"><span>生成速度</span><strong>${Number(rt.tok_s).toFixed(1)} tok/s</strong></div>`);
  }
  if (rt.prefill_tok_s != null) {
    perfItems.push(`<div class="lllm-mini-kpi"><span>Prefill</span><strong>${Number(rt.prefill_tok_s).toFixed(0)} tok/s</strong></div>`);
  }
  if (rt.requests_total != null) {
    perfItems.push(`<div class="lllm-mini-kpi"><span>累计请求</span><strong>${rt.requests_total}</strong></div>`);
  }
  if (rt.uptime_s != null) {
    perfItems.push(`<div class="lllm-mini-kpi"><span>运行时长</span><strong>${escapeHtml(fmtUptime(rt.uptime_s))}</strong></div>`);
  }

  const modelRows = models
    .slice(0, 8)
    .map((m) => {
      const sub = [];
      if (m.context_length) sub.push(`${fmtCtx(m.context_length)} ctx`);
      if (m.parameter_size) sub.push(m.parameter_size);
      if (m.quantization) sub.push(m.quantization);
      if (m.size_bytes) sub.push(fmtBytes(m.size_bytes));
      return `
        <div class="lllm-model-row">
          <div class="lllm-model-main">
            <span class="lllm-dot ${m.loaded ? "is-online" : "is-muted"}"></span>
            <span class="lllm-model-id" title="${escapeHtml(m.id)}">${escapeHtml(m.id)}</span>
          </div>
          <div class="lllm-model-meta">
            ${sub.length ? `<span class="lllm-mono">${escapeHtml(sub.join(" · "))}</span>` : ""}
            <button class="btn btn-xs" type="button" data-lllm-copy="${escapeHtml(m.id)}">复制 ID</button>
          </div>
        </div>
      `;
    })
    .join("");

  return `
    <article class="card lllm-card">
      <div class="lllm-card-head">
        <div class="lllm-card-title-wrap">
          <span class="lllm-engine-badge ${engineAccent(rt.engine)}">${escapeHtml(rt.engine_label)}</span>
          <span class="lllm-state-pill ${badge.cls}">
            <span class="lllm-dot ${badge.cls}"></span>
            ${escapeHtml(badge.text)}
          </span>
        </div>
        <div class="lllm-card-endpoint">
          <span class="lllm-mono">${escapeHtml(rt.url)}</span>
          ${rt.latency_ms != null ? `<span class="lllm-latency">${rt.latency_ms}ms</span>` : ""}
        </div>
      </div>

      <div class="lllm-active-model" title="${escapeHtml(activeModel)}">${escapeHtml(activeModel)}</div>
      ${tags.length ? `<div class="lllm-chips">${tags.join("")}</div>` : ""}

      ${perfItems.length ? `<div class="lllm-mini-kpis">${perfItems.join("")}</div>` : ""}
      ${meters.length ? `<div class="lllm-meters">${meters.join("")}</div>` : ""}

      ${
        models.length > 1 || (models.length === 1 && models[0].id !== activeModel)
          ? `<div class="lllm-models-box"><div class="lllm-sub-title">已发现模型（${models.length}）</div>${modelRows}</div>`
          : ""
      }

      <div class="lllm-card-actions">
        <button class="btn btn-xs" type="button" data-lllm-copy="${escapeHtml(rt.api_base_url)}">复制 API 地址</button>
        ${
          activeModel && activeModel !== "未加载模型"
            ? `<button class="btn btn-xs" type="button" data-lllm-copy="${escapeHtml(activeModel)}">复制模型 ID</button>`
            : ""
        }
        ${
          rt.web_ui_url
            ? `<a class="btn btn-xs" href="${escapeHtml(rt.web_ui_url)}" target="_blank" rel="noreferrer">打开 Web UI</a>`
            : ""
        }
      </div>
    </article>
  `;
}

export function initLocalLlmView(ctx, state) {
  const root = ctx.root;
  root.innerHTML = `
    <div class="view-header">
      <div class="view-title-group">
        <span class="view-title">本地推理</span>
        <span class="lllm-header-pill" data-lllm-summary-pill>探测中…</span>
      </div>
      <div class="lllm-header-actions">
        <button class="btn btn-sm" type="button" data-lllm-action="settings">探测地址设置</button>
        <button class="btn btn-sm btn-primary" type="button" data-lllm-action="refresh">立即扫描</button>
      </div>
    </div>
    <div class="lllm-scroll">
      <div class="lllm-kpi-strip" data-lllm-kpis></div>
      <div class="lllm-toolbar">
        <div class="tab-group" role="tablist">
          <button class="tab-btn is-active" type="button" role="tab" data-lllm-tab="all">全部引擎</button>
          <button class="tab-btn" type="button" role="tab" data-lllm-tab="online">仅在线</button>
          <button class="tab-btn" type="button" role="tab" data-lllm-tab="models">模型清单</button>
        </div>
        <div class="lllm-status-note" data-lllm-note role="status"></div>
      </div>
      <div class="lllm-body" data-lllm-body></div>
    </div>
  `;

  const pillEl = root.querySelector("[data-lllm-summary-pill]");
  const kpisEl = root.querySelector("[data-lllm-kpis]");
  const noteEl = root.querySelector("[data-lllm-note]");
  const bodyEl = root.querySelector("[data-lllm-body]");

  function render() {
    const online = state.runtimes.filter((r) => r.online);
    const offline = state.runtimes.filter((r) => !r.online);
    const allModels = online.flatMap((r) =>
      (r.models || []).map((m) => ({ ...m, runtime: r })),
    );
    const maxTokS = online.reduce(
      (acc, r) => (r.tok_s != null ? Math.max(acc, Number(r.tok_s)) : acc),
      0,
    );
    const gpuRt = online.find((r) => r.gpu && r.gpu.used_mib != null);

    pillEl.textContent =
      state.onlineCount > 0
        ? `${state.onlineCount}/${state.totalCount} 在线`
        : state.totalCount > 0
          ? "暂无在线引擎"
          : "未配置端点";
    pillEl.className = `lllm-header-pill ${state.onlineCount > 0 ? "is-online" : "is-muted"}`;

    kpisEl.innerHTML = `
      <div class="lllm-kpi-cell">
        <span class="lllm-kpi-label">在线推理引擎</span>
        <strong class="lllm-kpi-val">${state.onlineCount} / ${state.totalCount}</strong>
        <span class="lllm-kpi-sub">${online.map((r) => r.engine_label).join(" · ") || "等待服务启动"}</span>
      </div>
      <div class="lllm-kpi-cell">
        <span class="lllm-kpi-label">已发现本地模型</span>
        <strong class="lllm-kpi-val">${allModels.length}</strong>
        <span class="lllm-kpi-sub">${allModels.filter((m) => m.loaded).length} 个已加载</span>
      </div>
      <div class="lllm-kpi-cell">
        <span class="lllm-kpi-label">实时吞吐</span>
        <strong class="lllm-kpi-val">${maxTokS > 0 ? `${maxTokS.toFixed(1)} tok/s` : "--"}</strong>
        <span class="lllm-kpi-sub">${online.some((r) => r.state === "generating") ? "正在推理" : "空闲 / 最近一次"}</span>
      </div>
      <div class="lllm-kpi-cell">
        <span class="lllm-kpi-label">显存占用</span>
        <strong class="lllm-kpi-val">${
          gpuRt
            ? `${(gpuRt.gpu.used_mib / 1024).toFixed(1)}${gpuRt.gpu.total_mib ? ` / ${(gpuRt.gpu.total_mib / 1024).toFixed(1)}` : ""} GiB`
            : "--"
        }</strong>
        <span class="lllm-kpi-sub">${escapeHtml(gpuRt?.gpu?.name || "由 PolyStrata / Ollama 上报")}</span>
      </div>
    `;

    noteEl.textContent =
      state.copiedNote ||
      (state.error
        ? state.error
        : state.fetchedAtMs
          ? `最近扫描 ${formatTime(state.fetchedAtMs)}`
          : "");

    for (const btn of root.querySelectorAll("[data-lllm-tab]")) {
      btn.classList.toggle("is-active", btn.dataset.lllmTab === state.tab);
    }

    if (state.tab === "models") {
      if (!allModels.length) {
        bodyEl.innerHTML = `<div class="lllm-empty">当前没有在线引擎返回可用模型，请确认 PolyStrata / llama.cpp / Ollama 已启动。</div>`;
        return;
      }
      bodyEl.innerHTML = `
        <div class="card lllm-table-card">
          ${allModels
            .map(
              (m) => `
              <div class="lllm-model-row is-full">
                <div class="lllm-model-main">
                  <span class="lllm-dot ${m.loaded ? "is-online" : "is-muted"}"></span>
                  <span class="lllm-model-id">${escapeHtml(m.id)}</span>
                  <span class="lllm-engine-badge ${engineAccent(m.runtime.engine)}">${escapeHtml(m.runtime.engine_label)}</span>
                  ${m.context_length ? `<span class="lllm-chip">${escapeHtml(fmtCtx(m.context_length))} ctx</span>` : ""}
                  ${m.vision ? `<span class="lllm-chip is-accent">Vision</span>` : ""}
                  ${m.reasoning_levels?.length ? `<span class="lllm-chip is-violet">${escapeHtml(m.reasoning_levels.join("/"))}</span>` : ""}
                </div>
                <div class="lllm-model-meta">
                  <span class="lllm-mono">${escapeHtml(m.runtime.api_base_url)}</span>
                  <button class="btn btn-xs" type="button" data-lllm-copy="${escapeHtml(m.id)}">复制 ID</button>
                </div>
              </div>
            `,
            )
            .join("")}
        </div>
      `;
      return;
    }

    const parts = [];
    if (online.length) {
      parts.push(`<div class="lllm-grid">${online.map(renderRuntimeCard).join("")}</div>`);
    } else {
      parts.push(
        `<div class="lllm-empty">未检测到在线的本地推理引擎。启动 PolyStrata、llama-server、Ollama 或 LM Studio 后会自动发现，也可以在「探测地址设置」添加自定义端口。</div>`,
      );
    }

    if (state.tab === "all" && offline.length) {
      parts.push(`
        <section class="lllm-offline-section">
          <div class="lllm-sub-title">未运行端点（${offline.length}）</div>
          <div class="lllm-offline-list">
            ${offline
              .map(
                (rt) => `
                <div class="lllm-offline-row">
                  <span class="lllm-dot is-offline"></span>
                  <span class="lllm-mono">${escapeHtml(rt.url)}</span>
                  <span class="lllm-offline-reason">${escapeHtml(rt.error || "离线")}</span>
                </div>
              `,
              )
              .join("")}
          </div>
        </section>
      `);
    }

    bodyEl.innerHTML = parts.join("");
  }

  ctx.listen(root, "click", async (ev) => {
    const tabBtn = ev.target.closest("[data-lllm-tab]");
    if (tabBtn) {
      state.tab = tabBtn.dataset.lllmTab;
      render();
      return;
    }
    const actionBtn = ev.target.closest("[data-lllm-action]");
    if (actionBtn) {
      const action = actionBtn.dataset.lllmAction;
      if (action === "refresh") ctx.refresh();
      else if (action === "settings") ctx.settings.open();
      return;
    }
    const copyBtn = ev.target.closest("[data-lllm-copy]");
    if (copyBtn) {
      const text = copyBtn.dataset.lllmCopy || "";
      if (!text) return;
      await ctx.copy(text);
      state.copiedNote = `已复制：${text}`;
      render();
      setTimeout(() => {
        if (state.copiedNote === `已复制：${text}`) {
          state.copiedNote = "";
          render();
        }
      }, 2000);
    }
  });

  async function refresh() {
    if (state.busy) return;
    state.busy = true;
    try {
      const data = await ctx.call("overview");
      state.runtimes = Array.isArray(data?.runtimes) ? data.runtimes : [];
      state.onlineCount = Number(data?.online_count || 0);
      state.totalCount = Number(data?.total_count || state.runtimes.length);
      state.fetchedAtMs = Number(data?.fetched_at_ms || Date.now());
      state.error = "";

      const generating = state.runtimes.find((r) => r.online && r.state === "generating");
      if (state.onlineCount > 0) {
        const speed = generating?.tok_s ? ` · ${Number(generating.tok_s).toFixed(1)} t/s` : "";
        ctx.status("online", `${state.onlineCount} 个本地引擎在线`);
        ctx.metric("本地推理", `${state.onlineCount} 在线${speed}`, generating ? "warn" : "");
      } else {
        ctx.status("offline", "未检测到运行中的本地推理服务");
        ctx.metric("本地推理", "离线", "");
      }
      ctx.changed();
      render();
    } catch (err) {
      state.error = String(err?.message || err || "扫描失败");
      ctx.status("error", state.error);
      ctx.metric("本地推理", "异常", "danger");
      render();
    } finally {
      state.busy = false;
    }
  }

  render();
  return { refresh };
}
