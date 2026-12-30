import { api } from "../api.js";
import { escapeHtml as esc, formatCompactNumber, formatTime, notifyStore, subscribeStore } from "../store.js";
import { copyTextToClipboard, showConfirmDialog } from "../ui-utils.js";
import { getService, provideService } from "../plugins/services.js";
import { createGatewayUsageController } from "./model-gateway-usage.js";

const fmt = (n) => Number(n || 0).toLocaleString();

const PRESET_CATEGORIES = [
  { id: "all", label: "全部" },
  { id: "global", label: "国际官方" },
  { id: "china", label: "国内平台" },
  { id: "aggregator", label: "聚合路由" },
  { id: "local", label: "本地部署" },
  { id: "custom", label: "自定义" },
];

const PROTOCOL_LABELS = {
  openai: "OpenAI 兼容",
  anthropic: "Anthropic 原生",
  gemini: "Gemini 原生",
};

export function initModelGateway(open) {
  let models = [];
  let usage = [];
  let usageSummary = null;
  let usagePeriod = "30d";
  let settings = { providers: [], presets: [], magpieEnabled: false };
  let pending, latest;
  let revision = 0;
  let error = "";
  let usageError = "";
  let updatedAtMs = 0;
  const listeners = new Set();

  function changed() {
    for (const fn of listeners) fn();
    notifyStore("plugin:modelGateway");
  }

  function loadModels() {
    if (pending) return pending;
    const version = revision;
    latest = pending = api
      .modelGateway("catalog")
      .then(
        (report) => {
          if (version !== revision) return latest;
          models = Array.isArray(report?.models) ? report.models : [];
          error = Array.isArray(report?.errors) ? report.errors.join("\n") : "";
          updatedAtMs = Date.now();
          changed();
          return models;
        },
        (e) => {
          if (version !== revision) return latest;
          error = String(e.message || e);
          models = [];
          changed();
          throw e;
        }
      )
      .finally(() => {
        if (version === revision) pending = null;
      });
    return pending;
  }

  async function loadUsage(period = usagePeriod) {
    usagePeriod = period;
    try {
      const [summary, rows] = await Promise.all([
        api.modelGateway("usage_summary", { period }),
        api.modelGateway("usage").catch(() => []),
      ]);
      usageSummary = summary;
      usage = Array.isArray(rows) ? rows : [];
      usageError = "";
    } catch (e) {
      usageError = String(e.message || e);
    }
    changed();
    return usageSummary;
  }

  async function clearUsage() {
    usageSummary = await api.modelGateway("clear_usage");
    usage = [];
    usageError = "";
    changed();
    return usageSummary;
  }

  async function refresh() {
    const version = revision;
    await Promise.allSettled([
      api.modelGateway("settings").then((next) => {
        if (version === revision) {
          settings = next;
          changed();
        }
      }),
      loadModels(),
      loadUsage(usagePeriod),
    ]);
  }

  function invalidate() {
    revision++;
    pending = null;
    models = [];
    error = "";
    changed();
  }

  async function update(action, params) {
    settings = await api.modelGateway(action, params);
    invalidate();
    void refresh();
  }

  const service = {
    name: "模型网关",
    open,
    refresh,
    loadModels,
    loadUsage,
    clearUsage,
    get online() { return models.length > 0; },
    get models() { return models; },
    get settings() { return settings; },
    get usage() { return usage; },
    get usageSummary() { return usageSummary; },
    get usagePeriod() { return usagePeriod; },
    get error() { return error; },
    get usageError() { return usageError; },
    get updatedAtMs() { return updatedAtMs; },
    summary() {
      const n = usageSummary?.calls ?? usage.reduce((sum, row) => sum + (row.usage?.requests || 0), 0);
      return n ? `本机 ${fmt(n)} 次请求` : "暂无本机用量";
    },
    update,
    subscribe(fn) {
      listeners.add(fn);
      return () => listeners.delete(fn);
    },
  };

  provideService({ id: "core-gateway", phase: "active" }, "modelGateway", service);
  subscribeStore((topic) => {
    if (topic !== "gateway-mode") return;
    invalidate();
    void refresh();
  });
  void refresh();
  return service;
}

/**
 * Full standalone Model Gateway page (#view-gateway).
 * Tabs: 提供商管理 | 请求与用量 | 模型目录
 */
export function mountModelGatewayPage(root, { openMagpie } = {}) {
  const gw = getService("modelGateway");
  let activeTab = "providers"; // "providers" | "usage" | "models"
  let presetCategory = "all";
  let presetDrawerOpen = false;
  let modelSearch = "";
  let modelProviderFilter = "";
  let providersSnapshot = "";
  let editing = false;

  root.innerHTML = `
    <div class="view-header">
      <div class="view-title-group gw-header-meta">
        <span class="view-title">模型网关</span>
        <span class="gw-mode-pill" id="gw-mode-pill">原生模式</span>
        <span class="gw-updated-at" id="gw-updated-at"></span>
      </div>
      <div style="display:flex;gap:8px;align-items:center;flex-wrap:wrap;">
        <div class="tab-group" id="gw-tabs" role="tablist">
          <button type="button" class="tab-btn is-active" data-gw-tab="providers" role="tab">提供商管理</button>
          <button type="button" class="tab-btn" data-gw-tab="usage" role="tab">请求与用量</button>
          <button type="button" class="tab-btn" data-gw-tab="models" role="tab">模型目录</button>
        </div>
        <button type="button" class="btn btn-sm btn-primary" id="gw-refresh-btn">立即刷新</button>
      </div>
    </div>

    <div class="view-scroll gw-scroll">
      <div class="gw-magpie-banner is-hidden" id="gw-magpie-banner">
        <div>
          <strong>Magpie 插件当前已接管模型网关</strong>
          <span style="color:var(--ink-soft);margin-left:8px;">下方原生提供商配置已保留，停用 Magpie 后自动生效；本机请求用量仍会持续统计。</span>
        </div>
        <button type="button" class="btn btn-sm" id="gw-open-magpie-btn">前往 Magpie</button>
      </div>

      <div class="gw-kpi-strip" id="gw-kpi-strip"></div>

      <!-- Tab 1: Providers -->
      <section class="gw-section-card" id="gw-pane-providers">
        <div class="gw-section-head">
          <div>
            <div class="gw-section-title">已配置提供商</div>
            <div class="gw-section-sub">支持 OpenAI 兼容、Anthropic 原生 Messages API、Google Gemini 原生 API 与本地服务</div>
          </div>
          <div style="display:flex;gap:8px;flex-wrap:wrap;">
            <button type="button" class="btn btn-sm btn-primary" id="gw-toggle-presets">+ 快速添加提供商</button>
            <button type="button" class="btn btn-sm" id="gw-add-custom">+ 自定义接口</button>
          </div>
        </div>

        <div class="gw-preset-bar is-hidden" id="gw-preset-bar">
          <div class="gw-preset-cats" id="gw-preset-cats"></div>
          <div class="gw-preset-grid" id="gw-preset-grid"></div>
        </div>

        <div class="gw-masking" id="gw-masking">
          <div class="gw-masking-status">
            <span>请求脱敏</span>
            <button id="gw-masking-toggle" class="dsh-switch" type="button" role="switch" aria-label="请求脱敏" aria-checked="false" title="原生模型网关文本请求；不扫描图片和外部 CLI"><span class="dsh-switch-thumb"></span></button>
            <span id="gw-masking-memory" class="gw-updated-at"></span>
          </div>
          <form id="gw-masking-form" class="gw-masking-status">
            <input id="gw-masking-value" class="input" type="password" placeholder="添加敏感内容" autocomplete="off" aria-label="添加敏感内容" />
            <button type="submit" class="btn btn-sm">记住</button>
            <button id="gw-masking-clear" type="button" class="btn btn-sm">清除记忆</button>
          </form>
          <span id="gw-masking-error" role="status" class="gw-provider-status is-error"></span>
        </div>
        <div class="gw-providers-grid" id="gw-providers-grid"></div>
      </section>

      <!-- Tab 2: Usage Analytics (Magpie-parity) -->
      <section class="gw-section-card is-hidden" id="gw-pane-usage">
        <div class="gw-section-head">
          <div>
            <div class="gw-section-title">请求与用量仪表盘</div>
            <div class="gw-section-sub">统计 Astrism 本机发起的所有模型网关请求、Token 吞吐、缓存命中、TTFT 首字延迟与估算费用</div>
          </div>
        </div>
        <div id="gw-usage-host"></div>
      </section>

      <!-- Tab 3: Model Catalog -->
      <section class="gw-section-card is-hidden" id="gw-pane-models">
        <div class="gw-section-head">
          <div>
            <div class="gw-section-title">可用模型目录</div>
            <div class="gw-section-sub" id="gw-models-sub">实时拉取所有已启用提供商的模型列表与上下文窗口</div>
          </div>
        </div>
        <div class="gw-models-toolbar">
          <input type="search" class="input gw-models-search" id="gw-models-search" placeholder="搜索模型名称或 ID..." />
          <div class="gw-models-chips" id="gw-models-chips"></div>
        </div>
        <div id="gw-models-error"></div>
        <div class="gw-table-wrap" id="gw-models-table"></div>
      </section>
    </div>
  `;

  const modePillEl = root.querySelector("#gw-mode-pill");
  const updatedAtEl = root.querySelector("#gw-updated-at");
  const magpieBannerEl = root.querySelector("#gw-magpie-banner");
  const kpiStripEl = root.querySelector("#gw-kpi-strip");
  const paneProvidersEl = root.querySelector("#gw-pane-providers");
  const paneUsageEl = root.querySelector("#gw-pane-usage");
  const paneModelsEl = root.querySelector("#gw-pane-models");
  const presetBarEl = root.querySelector("#gw-preset-bar");
  const presetCatsEl = root.querySelector("#gw-preset-cats");
  const presetGridEl = root.querySelector("#gw-preset-grid");
  const providersGridEl = root.querySelector("#gw-providers-grid");
  const usageHostEl = root.querySelector("#gw-usage-host");
  const modelsSearchEl = root.querySelector("#gw-models-search");
  const modelsChipsEl = root.querySelector("#gw-models-chips");
  const modelsErrorEl = root.querySelector("#gw-models-error");
  const modelsTableEl = root.querySelector("#gw-models-table");
  const modelsSubEl = root.querySelector("#gw-models-sub");

  const usageCtrl = createGatewayUsageController(usageHostEl, {
    onPeriodChange: (period) => gw.loadUsage(period),
    onClearUsage: () => gw.clearUsage(),
  });

  function renderKpiStrip() {
    const u = gw.usageSummary;
    const enabledCount = (gw.settings.providers || []).filter((p) => p.enabled !== false).length;
    const totalCount = (gw.settings.providers || []).length;
    const ttft = u?.ttft_ms != null ? `${(Number(u.ttft_ms) / 1000).toFixed(2)}s` : "--";
    const calls = u?.calls ?? 0;
    const errors = u?.errors ?? 0;
    const inp = u?.input_reports > 0 ? formatCompactNumber(u.input_tokens) : "—";
    const out = u?.output_reports > 0 ? formatCompactNumber(u.output_tokens) : "—";
    const cache = u?.cache_reports > 0 ? formatCompactNumber(u.cache_read_tokens) : "—";
    const cost = u?.cost == null ? "—" : "$" + Number(u.cost).toFixed(2);
    kpiStripEl.innerHTML = `
      <div class="gw-kpi-card">
        <span class="gw-kpi-label">已接入提供商 / 可用模型</span>
        <span class="gw-kpi-value">${gw.settings.magpieEnabled ? "Magpie" : `${enabledCount}/${totalCount}`} · ${gw.models.length} 模型</span>
        <span class="gw-kpi-sub">${gw.settings.magpieEnabled ? "由 Magpie 统一路由" : "原生多协议直连"}</span>
      </div>
      <div class="gw-kpi-card">
        <span class="gw-kpi-label">${esc(u?.period || "30d")} 请求统计</span>
        <span class="gw-kpi-value">${formatCompactNumber(calls)}</span>
        <span class="gw-kpi-sub">网关 ${u?.gateway_requests ?? 0} · 外部 ${u?.external_turns ?? 0} · 错误 ${errors}</span>
      </div>
      <div class="gw-kpi-card">
        <span class="gw-kpi-label">Token 吞吐 (入 / 出)</span>
        <span class="gw-kpi-value">${inp} / ${out}</span>
        <span class="gw-kpi-sub">缓存命中 ${cache}</span>
      </div>
      <div class="gw-kpi-card">
        <span class="gw-kpi-label">估算费用 &amp; 首字 TTFT</span>
        <span class="gw-kpi-value">${cost} · ${ttft}</span>
        <span class="gw-kpi-sub">本机统计 (${esc(u?.period || "30d")})</span>
      </div>
    `;
  }

  function renderPresets() {
    presetBarEl.classList.toggle("is-hidden", !presetDrawerOpen);
    if (!presetDrawerOpen) return;
    const presets = Array.isArray(gw.settings.presets) ? gw.settings.presets : [];
    presetCatsEl.innerHTML = PRESET_CATEGORIES.map(
      (c) =>
        `<button type="button" class="gw-preset-cat-btn ${presetCategory === c.id ? "is-active" : ""}" data-preset-cat="${c.id}">${c.label}</button>`
    ).join("");
    const list =
      presetCategory === "all" ? presets : presets.filter((p) => p.category === presetCategory);
    presetGridEl.innerHTML = list
      .map(
        (p) => `
      <button type="button" class="gw-preset-item" data-pick-preset="${esc(p.id)}">
        <div class="gw-preset-item-top">
          <span>${esc(p.name)}</span>
          <span class="gw-proto-tag is-${esc(p.protocol || "openai")}">${esc(p.protocol || "openai")}</span>
        </div>
        <div class="gw-preset-item-desc">${esc(p.description || "")}</div>
      </button>`
      )
      .join("");
  }

  function buildProviderCard(provider, fresh = false) {
    const p = {
      id: provider.id || crypto.randomUUID().slice(0, 12),
      name: provider.name || "",
      preset: provider.preset || "custom",
      protocol: provider.protocol || "openai",
      url: provider.url || "",
      models: provider.models || "",
      hasToken: Boolean(provider.hasToken),
      enabled: provider.enabled !== false,
      keyPlaceholder: provider.keyPlaceholder || "",
    };
    const card = document.createElement("div");
    card.className = `gw-provider-card ${p.enabled ? "" : "is-disabled"}`;
    card.dataset.provider = p.id;
    const tokenPlaceholder = p.hasToken
      ? "已配置，留空保留原密钥"
      : p.keyPlaceholder || "可选，本地服务可留空";

    card.innerHTML = `
      <div class="gw-provider-head">
        <div class="gw-provider-title">
          <span class="gw-status-dot"></span>
          <span data-title-text>${esc(p.name || "新建提供商")}</span>
          <span class="gw-proto-tag is-${esc(p.protocol)}" data-proto-badge>${esc(p.protocol)}</span>
        </div>
        ${
          fresh
            ? `<span class="tag">未保存</span>`
            : `<button type="button" class="dsh-switch ${p.enabled ? "is-on" : ""}" data-toggle-enabled role="switch" aria-checked="${p.enabled}" title="${p.enabled ? "停用此提供商" : "启用此提供商"}"><span class="dsh-switch-thumb"></span></button>`
        }
      </div>

      <div class="gw-provider-form">
        <div class="gw-field-row">
          <label class="gw-field">
            <span>名称</span>
            <input class="input" data-name value="${esc(p.name)}" placeholder="例如：DeepSeek / Claude" />
          </label>
          <label class="gw-field">
            <span>接口协议</span>
            <select class="input" data-protocol>
              <option value="openai" ${p.protocol === "openai" ? "selected" : ""}>${PROTOCOL_LABELS.openai}</option>
              <option value="anthropic" ${p.protocol === "anthropic" ? "selected" : ""}>${PROTOCOL_LABELS.anthropic}</option>
              <option value="gemini" ${p.protocol === "gemini" ? "selected" : ""}>${PROTOCOL_LABELS.gemini}</option>
            </select>
          </label>
        </div>

        <label class="gw-field">
          <span>API Base URL</span>
          <input class="input input-mono" data-url value="${esc(p.url)}" placeholder="https://api.example.com/v1" />
        </label>

        <label class="gw-field">
          <span>API Key</span>
          <input class="input input-mono" type="password" data-token autocomplete="off" placeholder="${esc(tokenPlaceholder)}" />
        </label>

        ${
          p.hasToken
            ? `<label class="gw-clear-key"><input type="checkbox" data-clear /> 清除已保存的 API Key</label>`
            : ""
        }

        <label class="gw-field">
          <span>补充 / 回退模型 ID（逗号或换行分隔，可选）</span>
          <textarea class="input input-mono" rows="2" data-models placeholder="服务端不支持 /models 时可手动填写">${esc(p.models)}</textarea>
        </label>

        <div class="gw-provider-actions">
          <button type="button" class="btn btn-sm" data-test>测试连接</button>
          <button type="button" class="btn btn-sm btn-primary" data-save>保存</button>
          <button type="button" class="btn btn-sm" data-remove style="margin-left:auto;">${fresh ? "取消" : "删除"}</button>
        </div>
        <div class="gw-provider-status" role="status" data-status></div>
      </div>
    `;

    const q = (sel) => card.querySelector(sel);
    const readValue = () => {
      const out = {
        id: p.id,
        name: q("[data-name]").value.trim(),
        preset: p.preset,
        protocol: q("[data-protocol]").value || "openai",
        url: q("[data-url]").value.trim(),
        models: q("[data-models]").value,
        enabled: p.enabled,
      };
      if (q("[data-clear]")?.checked) out.token = "";
      else if (q("[data-token]").value) out.token = q("[data-token]").value;
      return out;
    };

    q("[data-protocol]").addEventListener("change", (e) => {
      const proto = e.target.value;
      const badge = q("[data-proto-badge]");
      badge.textContent = proto;
      badge.className = `gw-proto-tag is-${proto}`;
    });

    q("[data-toggle-enabled]")?.addEventListener("click", async () => {
      const nextEnabled = !p.enabled;
      try {
        editing = true;
        await gw.update("toggle", { id: p.id, enabled: nextEnabled });
        providersSnapshot = "";
        renderProviders(true);
      } catch (e) {
        const st = q("[data-status]");
        st.className = "gw-provider-status is-error";
        st.textContent = String(e.message || e);
      } finally {
        editing = false;
      }
    });

    async function run(action) {
      const status = q("[data-status]");
      status.className = "gw-provider-status";
      for (const b of card.querySelectorAll("button")) b.disabled = true;
      try {
        if (action === "test") {
          status.textContent = "正在测试连接...";
          const res = await api.modelGateway("test", readValue());
          const rows = Array.isArray(res) ? res : res?.models || [];
          const latency = res?.latency_ms != null ? ` · ${res.latency_ms} ms` : "";
          status.className = "gw-provider-status is-ok";
          status.textContent = `连接成功，发现 ${rows.length} 个模型${latency}`;
        } else if (action === "remove") {
          const ok = await showConfirmDialog({
            title: `删除提供商「${p.name || p.id}」？`,
            message: "删除后将清除该提供商的配置与已保存的 API Key。",
            confirmText: "删除",
            danger: true,
          });
          if (!ok) return;
          editing = true;
          await gw.update("remove", { id: p.id });
          providersSnapshot = JSON.stringify(gw.settings.providers);
          card.remove();
        } else {
          editing = true;
          await gw.update("save", readValue());
          providersSnapshot = JSON.stringify(gw.settings.providers);
          const updated = gw.settings.providers.find((x) => x.id === p.id);
          if (updated) {
            const replacement = buildProviderCard(updated, false);
            card.replaceWith(replacement);
            const st = replacement.querySelector("[data-status]");
            st.className = "gw-provider-status is-ok";
            st.textContent = "已保存并刷新目录";
          } else {
            card.remove();
          }
        }
      } catch (e) {
        status.className = "gw-provider-status is-error";
        status.textContent = String(e.message || e);
      } finally {
        editing = false;
        for (const b of card.querySelectorAll("button")) b.disabled = false;
      }
    }

    q("[data-test]").onclick = () => run("test");
    q("[data-save]").onclick = () => run("save");
    q("[data-remove]").onclick = () => (fresh ? card.remove() : run("remove"));
    return card;
  }

  function addProviderDraft(preset = null) {
    const existingIds = new Set((gw.settings.providers || []).map((p) => p.id));
    let id = preset?.id && preset.id !== "custom" ? preset.id : `custom-${crypto.randomUUID().slice(0, 6)}`;
    if (existingIds.has(id)) {
      id = `${id}-${crypto.randomUUID().slice(0, 4)}`;
    }
    const card = buildProviderCard(
      {
        id,
        name: preset?.name || "",
        preset: preset?.id || "custom",
        protocol: preset?.protocol || "openai",
        url: preset?.default_url || "",
        models: preset?.sample_models || "",
        keyPlaceholder: preset?.key_placeholder || "",
        hasToken: false,
        enabled: true,
      },
      true
    );
    const emptyEl = providersGridEl.querySelector(".empty-state");
    if (emptyEl) emptyEl.remove();
    providersGridEl.prepend(card);
    card.querySelector("[data-token]")?.focus();
    if (!preset?.default_url) card.querySelector("[data-name]")?.focus();
  }

  function renderProviders(force = false) {
    const list = Array.isArray(gw.settings.providers) ? gw.settings.providers : [];
    const next = JSON.stringify(list);
    if (editing || (!force && providersSnapshot === next)) return;
    providersSnapshot = next;
    providersGridEl.replaceChildren();
    if (!list.length) {
      providersGridEl.innerHTML = `<div class="empty-state" style="grid-column:1/-1;">尚未配置原生提供商，点击上方「+ 快速添加提供商」即可一键接入 OpenAI、Claude、Gemini、DeepSeek、通义千问、智谱、Ollama 等服务。</div>`;
      return;
    }
    for (const p of list) {
      providersGridEl.append(buildProviderCard(p, false));
    }
  }

  function renderModels() {
    const all = Array.isArray(gw.models) ? gw.models : [];
    const owners = [...new Set(all.map((m) => m.owned_by || "其他"))];
    modelsSubEl.textContent = `共 ${all.length} 个可用模型 · 来自 ${owners.length} 个来源`;

    modelsChipsEl.innerHTML = [
      `<button type="button" class="gw-preset-cat-btn ${!modelProviderFilter ? "is-active" : ""}" data-model-owner="">全部 (${all.length})</button>`,
      ...owners.map((owner) => {
        const cnt = all.filter((m) => (m.owned_by || "其他") === owner).length;
        return `<button type="button" class="gw-preset-cat-btn ${modelProviderFilter === owner ? "is-active" : ""}" data-model-owner="${esc(owner)}">${esc(owner)} (${cnt})</button>`;
      }),
    ].join("");

    modelsErrorEl.innerHTML = gw.error
      ? `<div class="quota-error-box" style="margin-bottom:8px;">${esc(gw.error)}</div>`
      : "";

    const q = modelSearch.trim().toLowerCase();
    const filtered = all.filter((m) => {
      if (modelProviderFilter && (m.owned_by || "其他") !== modelProviderFilter) return false;
      if (!q) return true;
      return `${m.display_name || ""} ${m.id || ""} ${m.owned_by || ""}`.toLowerCase().includes(q);
    });

    if (!filtered.length) {
      modelsTableEl.innerHTML = `<div class="empty-state">${all.length ? "没有匹配的模型" : "暂无可用模型，请先添加并启用提供商"}</div>`;
      return;
    }

    modelsTableEl.innerHTML = `
      <table class="gw-table">
        <thead>
          <tr>
            <th>模型名称</th>
            <th>路由 ID（点击复制）</th>
            <th>来源</th>
            <th>上下文窗口</th>
            <th>推理能力</th>
          </tr>
        </thead>
        <tbody>
          ${filtered
            .map((m) => {
              const ctx = m.context_length ? formatCompactNumber(m.context_length) : "—";
              const levels = Array.isArray(m.reasoning_levels) && m.reasoning_levels.length
                ? m.reasoning_levels.map((l) => `<span class="tag">${esc(l)}</span>`).join(" ")
                : m.reasoning
                  ? `<span class="tag">支持思考</span>`
                  : `<span style="color:var(--ink-muted);">—</span>`;
              return `
                <tr>
                  <td style="font-weight:600;">${esc(m.display_name || m.id)}</td>
                  <td><button type="button" class="gw-copy-id" data-copy-model="${esc(m.id)}" title="点击复制模型 ID">${esc(m.id)}</button></td>
                  <td><span class="tag">${esc(m.owned_by || "—")}</span></td>
                  <td style="font-family:var(--font-mono);">${ctx}</td>
                  <td>${levels}</td>
                </tr>`;
            })
            .join("")}
        </tbody>
      </table>
    `;
  }

  function syncTabs() {
    for (const btn of root.querySelectorAll("[data-gw-tab]")) {
      btn.classList.toggle("is-active", btn.dataset.gwTab === activeTab);
    }
    paneProvidersEl.classList.toggle("is-hidden", activeTab !== "providers");
    paneUsageEl.classList.toggle("is-hidden", activeTab !== "usage");
    paneModelsEl.classList.toggle("is-hidden", activeTab !== "models");
  }

  function render() {
    const isMagpie = Boolean(gw.settings.magpieEnabled);
    modePillEl.textContent = isMagpie ? "Magpie 接管中" : "原生多提供商";
    modePillEl.className = `gw-mode-pill ${isMagpie ? "is-magpie" : "is-native"}`;
    updatedAtEl.textContent = gw.updatedAtMs ? `更新于 ${formatTime(gw.updatedAtMs)}` : "";
    magpieBannerEl.classList.toggle("is-hidden", !isMagpie);
    root.querySelector("#gw-masking").classList.toggle("is-hidden", isMagpie);
    const maskingToggle = root.querySelector("#gw-masking-toggle");
    maskingToggle.classList.toggle("is-on", Boolean(gw.settings.maskingEnabled));
    maskingToggle.setAttribute("aria-checked", String(Boolean(gw.settings.maskingEnabled)));
    root.querySelector("#gw-masking-memory").textContent = gw.settings.maskingMemory == null ? "" : `${gw.settings.maskingMemory} 条指纹`;

    renderKpiStrip();
    syncTabs();

    if (activeTab === "providers") {
      renderPresets();
      renderProviders();
    } else if (activeTab === "usage") {
      if (gw.usageError) {
        usageHostEl.innerHTML = `<div class="quota-error-box">${esc(gw.usageError)}</div>`;
      } else {
        usageCtrl.render(gw.usageSummary);
      }
    } else if (activeTab === "models") {
      renderModels();
    }
  }

  root.querySelector("#gw-tabs").addEventListener("click", (e) => {
    const btn = e.target.closest("[data-gw-tab]");
    if (!btn) return;
    activeTab = btn.dataset.gwTab;
    render();
  });

  root.querySelector("#gw-refresh-btn").addEventListener("click", () => gw.refresh());
  root.querySelector("#gw-open-magpie-btn").addEventListener("click", () => openMagpie?.());

  const maskingError = root.querySelector("#gw-masking-error");
  async function updateMasking(action, params) {
    maskingError.textContent = "";
    try { await gw.update(action, params); }
    catch (err) { maskingError.textContent = String(err?.message || err); }
  }
  root.querySelector("#gw-masking-toggle").addEventListener("click", () =>
    updateMasking("masking_toggle", { enabled: !gw.settings.maskingEnabled }));
  root.querySelector("#gw-masking-form").addEventListener("submit", async event => {
    event.preventDefault();
    const input = root.querySelector("#gw-masking-value");
    const value = input.value;
    if (!value) return;
    input.value = "";
    await updateMasking("masking_remember", { value });
  });
  root.querySelector("#gw-masking-clear").addEventListener("click", async () => {
    if (await showConfirmDialog({ title: "清除脱敏记忆？", confirmLabel: "清除", danger: true })) {
      await updateMasking("masking_clear", {});
    }
  });
  root.querySelector("#gw-toggle-presets").addEventListener("click", () => {
    presetDrawerOpen = !presetDrawerOpen;
    renderPresets();
  });

  root.querySelector("#gw-add-custom").addEventListener("click", () => {
    addProviderDraft(null);
  });

  presetCatsEl.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-preset-cat]");
    if (!btn) return;
    presetCategory = btn.dataset.presetCat;
    renderPresets();
  });

  presetGridEl.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-pick-preset]");
    if (!btn) return;
    const preset = (gw.settings.presets || []).find((p) => p.id === btn.dataset.pickPreset);
    presetDrawerOpen = false;
    renderPresets();
    addProviderDraft(preset || null);
  });

  modelsSearchEl.addEventListener("input", () => {
    modelSearch = modelsSearchEl.value;
    renderModels();
  });

  modelsChipsEl.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-model-owner]");
    if (!btn) return;
    modelProviderFilter = btn.dataset.modelOwner;
    renderModels();
  });

  modelsTableEl.addEventListener("click", async (e) => {
    const btn = e.target.closest("[data-copy-model]");
    if (!btn) return;
    const id = btn.dataset.copyModel;
    await copyTextToClipboard(id);
    const prev = btn.textContent;
    btn.textContent = "已复制 ✓";
    setTimeout(() => { btn.textContent = prev; }, 1100);
  });

  gw.subscribe(render);
  render();
  return { refresh: () => gw.refresh(), dispose: () => usageCtrl.dispose() };
}
