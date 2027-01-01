import { mountDreamScene } from "./dream-scene.js";
import { renderMemoryCloudSvg } from "./memory-cloud.js";
import { mountPopoverSelect } from "astrism/scripts/popover-select.js";
import { escapeHtml, store } from "astrism/scripts/store.js";
import { agentKeys } from "astrism/plugins/agents/shared.js";

const CATEGORY_LABELS = {
  profile: "画像",
  preference: "偏好",
  constraint: "约束",
  project: "项目",
  timeline: "时间线",
  fact: "事实",
};

const LABEL_TO_CATEGORY = Object.fromEntries(
  Object.entries(CATEGORY_LABELS).map(([k, v]) => [v, k]),
);

const TEMPORAL_LABELS = {
  active: { text: "生效中", cls: "is-live" },
  planned: { text: "计划中", cls: "is-violet" },
  completed: { text: "已完成", cls: "is-muted" },
  expired: { text: "已过期", cls: "is-warn" },
};

const INJECTION_LABELS = {
  "hub-system-prompt": "Stella 主控提示词",
  "swarm-context": "Galaxia 协作上下文",
  "native-system-prompt": "原生 System Prompt",
  "prompt-context-prefix": "提示词前置块",
};

const MODE_LABELS = {
  "llm-synthesis": "LLM 异步合成",
  "local-heuristic": "本地启发归纳",
  "legacy-import": "旧记忆导入",
  "sleep-consolidation": "三层睡眠整理",
};

const INTERVAL_PRESETS = [
  { min: 0, label: "手动" },
  { min: 15, label: "15m" },
  { min: 30, label: "30m" },
  { min: 60, label: "1h" },
  { min: 180, label: "3h" },
];

function formatAge(ms) {
  const n = Number(ms || 0);
  if (!n) return "尚未巩固";
  const diff = Math.max(0, Math.floor((Date.now() - n) / 60000));
  if (diff < 1) return "刚刚";
  if (diff < 60) return `${diff} 分钟前`;
  const h = Math.floor(diff / 60);
  if (h < 24) return `${h} 小时前`;
  return `${Math.floor(h / 24)} 天前`;
}

function formatClock(ms) {
  const n = Number(ms || 0);
  if (!n) return "--";
  return new Date(n).toLocaleString("zh-CN", {
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12: false,
  });
}

function formatSentAtLabel(item) {
  const sent = String(item?.sent_at || "").trim();
  if (!sent) return "";
  const tz = String(item?.time_zone || "").trim();
  if (tz && !sent.endsWith(tz)) return `${sent} ${tz}`;
  return sent;
}

function formatTimeMetaHtml(item) {
  const eventStr = formatSentAtLabel(item);
  const savedMs = Number(item?.created_at_ms || 0);
  const parts = [];
  if (eventStr) {
    parts.push(
      `<span class="mrg-time-tag is-event" title="源消息事件时间">事件 ${escapeHtml(eventStr)}</span>`,
    );
  }
  if (savedMs > 0) {
    parts.push(
      `<span class="mrg-time-tag is-saved" title="保存时间：${escapeHtml(formatClock(savedMs))}">保存 ${escapeHtml(formatAge(savedMs))}</span>`,
    );
  }
  return parts.length ? `<span class="mrg-time-meta">${parts.join("")}</span>` : "";
}

function sortItemsByCreatedAt(items) {
  return [...items].sort((a, b) => {
    const pinDiff = Number(Boolean(b?.pinned)) - Number(Boolean(a?.pinned));
    if (pinDiff !== 0) return pinDiff;
    const mergedDiff = Number(Boolean(a?.merged_into)) - Number(Boolean(b?.merged_into));
    if (mergedDiff !== 0) return mergedDiff;
    const expDiff =
      Number(a?.temporal_state === "expired") - Number(b?.temporal_state === "expired");
    if (expDiff !== 0) return expDiff;
    return Number(b?.created_at_ms || 0) - Number(a?.created_at_ms || 0);
  });
}

function errMsg(err) {
  return String(err?.message || err || "未知错误").slice(0, 260);
}

function toBool(v, fallback = true) {
  if (typeof v === "boolean") return v;
  const s = String(v ?? "").trim().toLowerCase();
  if (["true", "1", "yes", "on"].includes(s)) return true;
  if (["false", "0", "no", "off"].includes(s)) return false;
  return fallback;
}

function escapeRegex(str) {
  return str.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function compactMatchedTerms(matchedTerms) {
  const raw = [...new Set((matchedTerms || []).map((t) => String(t || "").trim()).filter(Boolean))].sort(
    (a, b) => b.length - a.length,
  );
  const multi = raw.filter((t) => [...t].length >= 2);
  return raw.filter((t) => [...t].length >= 2 || !multi.some((m) => m.includes(t)));
}

function highlightMatches(rawText, matchedTerms) {
  const text = String(rawText ?? "");
  const terms = compactMatchedTerms(matchedTerms);
  if (!terms.length) return escapeHtml(text);
  const pattern = new RegExp(terms.map(escapeRegex).join("|"), "gi");
  let out = "";
  let last = 0;
  let m;
  while ((m = pattern.exec(text)) !== null) {
    if (m.index > last) out += escapeHtml(text.slice(last, m.index));
    out += `<mark class="mrg-mark">${escapeHtml(m[0])}</mark>`;
    last = m.index + m[0].length;
    if (m[0].length === 0) pattern.lastIndex++;
  }
  if (last < text.length) out += escapeHtml(text.slice(last));
  return out;
}

function hasActiveSearch(search) {
  return Boolean(
    String(search.query || "").trim() ||
      (search.category && search.category !== "all") ||
      (search.scope && search.scope !== "all") ||
      search.pinnedOnly,
  );
}

export function createState() {
  return {
    loaded: false,
    consolidating: false,
    busy: false,
    tab: "memory", // "memory" | "agents" | "runs"
    categoryFilter: "all",
    scopeFilter: "all", // "all" | "global" | "scoped"
    showExpired: false,
    showMerged: false,
    sleepPreview: null,
    sleeping: false,
    selectedItemId: "",
    statusText: "",
    statusError: false,
    previewTarget: "",
    previewData: null,
    confirmReset: false,
    summaryDraft: null,
    budgetDraft: null,
    search: {
      query: "",
      category: "all",
      scope: "all",
      pinnedOnly: false,
      loading: false,
      hits: null,
      error: "",
      seq: 0,
    },
    data: {
      enabled: true,
      takeover_nexus: true,
      unified_memory: true,
      default_for_custom: false,
      settings: {
        takeover_nexus: "true",
        unified_memory: "true",
        synthesis_model: "",
        synthesis_provider: "magpie",
        synthesis_cli_path: "",
        synthesis_cli_model: "",
        auto_dream_minutes: 30,
        scan_agent_logs: "true",
        max_prompt_chars: 3200,
        default_for_custom: "false",
      },
      apply_agents: {},
      source_agents: {},
      agents_catalog: [],
      summary_md: "",
      cross_agent_brief: "",
      agent_signals: [],
      items: [],
      runs: [],
      last_dream_at_ms: 0,
      last_source_watermark_ms: 0,
      extraction_health: {
        model: "",
        fallback_model: "",
        last_error: "",
        consecutive_failures: 0,
        last_failed_at_ms: 0,
        last_succeeded_at_ms: 0,
      },
      stats: {
        total_items: 0,
        pinned_items: 0,
        unified_items: 0,
        active_items: 0,
        expired_items: 0,
        applied_agent_count: 0,
        source_agent_count: 0,
        total_agent_count: 0,
        legacy_memory_count: 0,
      },
    },
  };
}

export function initMirageView(ctx, state) {
  const root = ctx.root;
  root.innerHTML = `
    <div class="view-header">
      <div class="view-title-group">
        <span class="view-title">Mirage 记忆</span>
        <span class="mrg-pill is-violet" data-mrg-takeover-badge>已接管 Stella 记忆</span>
        <span class="mrg-pill is-blue" data-mrg-unified-badge>共享记忆</span>
      </div>
      <div class="mrg-header-actions">
        <button class="btn btn-sm btn-primary" type="button" data-mrg-action="dream">立即巩固</button>
        <button class="btn btn-sm" type="button" data-mrg-action="sleep-preview">睡眠整理</button>
        <button class="btn btn-sm" type="button" data-mrg-action="copy-unified">复制统一记忆</button>
        <button class="btn btn-sm" type="button" data-mrg-action="import-legacy">导入旧记忆</button>
        <button class="btn btn-sm" type="button" data-mrg-action="preview-stella">预览注入</button>
      </div>
    </div>
    <div class="mrg-scroll">
    <section class="mrg-dream" aria-label="Stella 的梦境与记忆来源"></section>
    <div class="mrg-search-shell" data-mrg-search-shell>
      <div class="mrg-search-row">
        <span class="mrg-search-icon" aria-hidden="true">⌕</span>
        <input
          class="input mrg-search-input"
          type="search"
          data-mrg-search-input
          placeholder="记忆检索栏：输入中文或英文关键词，按 BM25 + 时间衰减 + 置顶权重实时召回…"
          aria-label="Mirage 记忆检索"
        />
        <button class="btn btn-sm" type="button" data-mrg-search-clear hidden>清空</button>
        <button class="btn btn-sm btn-primary" type="button" data-mrg-search-run>检索</button>
      </div>
      <div class="mrg-search-filters" data-mrg-search-filters></div>
      <div class="mrg-search-results" data-mrg-search-results hidden></div>
    </div>
    <div class="mrg-kpi-strip" data-mrg-kpis></div>
    <div class="mrg-tuning-bar" data-mrg-tuning></div>
    <div class="mrg-health-banner-host" data-mrg-health-banner hidden></div>
    <div class="mrg-toolbar">
      <div class="tab-group" role="tablist">
        <button class="tab-btn is-active" type="button" role="tab" data-mrg-tab="memory">云图 &amp; 记忆摘要</button>
        <button class="tab-btn" type="button" role="tab" data-mrg-tab="agents">统一记忆 &amp; Agent 开关</button>
        <button class="tab-btn" type="button" role="tab" data-mrg-tab="runs">巩固日志</button>
      </div>
      <div class="mrg-status-msg" data-mrg-status role="status"></div>
    </div>
    <div class="mrg-body" data-mrg-body></div>
    </div>
  `;

  const updateDreamScene = mountDreamScene(ctx, root.querySelector(".mrg-dream"));
  const takeoverBadgeEl = root.querySelector("[data-mrg-takeover-badge]");
  const unifiedBadgeEl = root.querySelector("[data-mrg-unified-badge]");
  const dreamBtn = root.querySelector('[data-mrg-action="dream"]');
  const searchInputEl = root.querySelector("[data-mrg-search-input]");
  const searchClearEl = root.querySelector("[data-mrg-search-clear]");
  const searchFiltersEl = root.querySelector("[data-mrg-search-filters]");
  const searchResultsEl = root.querySelector("[data-mrg-search-results]");
  const kpisEl = root.querySelector("[data-mrg-kpis]");
  const tuningEl = root.querySelector("[data-mrg-tuning]");
  const healthBannerEl = root.querySelector("[data-mrg-health-banner]");
  const statusEl = root.querySelector("[data-mrg-status]");
  const bodyEl = root.querySelector("[data-mrg-body]");

  let searchTimer = null;
  ctx.onDispose(() => {
    if (searchTimer) clearTimeout(searchTimer);
  });

  function setStatus(text, isErr = false) {
    state.statusText = text;
    state.statusError = isErr;
    statusEl.textContent = text;
    statusEl.classList.toggle("is-err", isErr);
  }

  function renderSearchFilters() {
    const s = state.search;
    const catPills = [["all", "全部分类"], ...Object.entries(CATEGORY_LABELS)]
      .map(
        ([k, label]) =>
          `<button class="mrg-chip ${s.category === k ? "is-active" : ""}" type="button" data-mrg-search-cat="${k}">${label}</button>`,
      )
      .join("");
    const scopePills = [
      ["all", "全部作用域"],
      ["global", "统一记忆"],
      ["scoped", "单 Agent 专属"],
    ]
      .map(
        ([k, label]) =>
          `<button class="mrg-chip ${s.scope === k ? "is-active" : ""}" type="button" data-mrg-search-scope="${k}">${label}</button>`,
      )
      .join("");

    searchFiltersEl.innerHTML = `
      <div class="mrg-search-pill-group">${catPills}</div>
      <span class="mrg-filter-sep" aria-hidden="true"></span>
      <div class="mrg-search-pill-group">
        ${scopePills}
        <button class="mrg-chip ${s.pinnedOnly ? "is-active" : ""}" type="button" data-mrg-search-pinned>仅置顶</button>
      </div>
    `;
  }

  function renderSearchResults() {
    const s = state.search;
    const active = hasActiveSearch(s);
    searchClearEl.hidden = !active;
    if (!active) {
      searchResultsEl.hidden = true;
      searchResultsEl.innerHTML = "";
      return;
    }
    searchResultsEl.hidden = false;

    if (s.loading && !s.hits) {
      searchResultsEl.innerHTML = `<div class="mrg-search-empty">正在执行 Mirage 混合检索…</div>`;
      return;
    }
    if (s.error) {
      searchResultsEl.innerHTML = `<div class="mrg-search-empty is-err">检索失败：${escapeHtml(s.error)}</div>`;
      return;
    }
    const hits = Array.isArray(s.hits) ? s.hits : [];
    const qText = String(s.query || "").trim();
    const head = `
      <div class="mrg-search-head">
        <span>${qText ? `检索 “<strong>${escapeHtml(qText)}</strong>”` : "筛选结果"} · 命中 <strong>${hits.length}</strong> 条${s.loading ? " · 更新中…" : ""}</span>
        <span class="mrg-panel-sub">BM25 + 时间衰减 + 置顶/置信度加权</span>
      </div>
    `;
    if (!hits.length) {
      searchResultsEl.innerHTML = `${head}<div class="mrg-search-empty">未找到匹配的记忆条目，请尝试更短的中英文关键词或放宽筛选条件。</div>`;
      return;
    }
    const rows = hits
      .map((hit, idx) => {
        const it = hit.item || {};
        const scoreNum = Number(hit.score ?? 0);
        const terms = Array.isArray(hit.matched_terms) ? hit.matched_terms : [];
        const temp = TEMPORAL_LABELS[it.temporal_state] || TEMPORAL_LABELS.active;
        const catLabel = CATEGORY_LABELS[it.category] || it.category || "事实";
        const scope = it.scope || "global";
        const isGlobal = scope === "global";
        const highlighted = highlightMatches(it.content, terms);
        return `
          <article class="mrg-hit-card ${it.pinned ? "is-pinned" : ""}" data-mrg-hit="${escapeHtml(it.id)}">
            <div class="mrg-hit-head">
              <div class="mrg-item-badges">
                <span class="mrg-rank-badge">#${idx + 1}</span>
                <span class="mrg-score-badge" title="混合检索分值">${scoreNum.toFixed(3)}</span>
                <span class="mrg-pill ${isGlobal ? "is-blue" : "is-warn"}">${isGlobal ? "统一" : escapeHtml(scope)}</span>
                <span class="mrg-pill is-violet">${escapeHtml(catLabel)}</span>
                <span class="mrg-pill ${temp.cls}">${escapeHtml(temp.text)}</span>
                ${it.pinned ? `<span class="mrg-pill is-live">置顶</span>` : ""}
              </div>
              <div class="mrg-hit-actions">
                <button class="btn btn-sm ${it.pinned ? "btn-primary" : ""}" type="button" data-mrg-pin="${escapeHtml(it.id)}">${it.pinned ? "取消置顶" : "置顶"}</button>
                <button class="btn btn-sm btn-danger" type="button" data-mrg-del="${escapeHtml(it.id)}">删除</button>
              </div>
            </div>
            <div class="mrg-hit-content">${highlighted}</div>
            <div class="mrg-hit-foot">
              <div class="mrg-sources">
                <span>来源：</span>
                ${(it.sources && it.sources.length ? it.sources : ["manual"])
                  .map((src) => `<span class="mrg-src-tag">${escapeHtml(src)}</span>`)
                  .join("")}
              </div>
              ${
                terms.length
                  ? `<div class="mrg-hit-terms">命中词：${compactMatchedTerms(terms)
                      .slice(0, 6)
                      .map((t) => `<span class="mrg-term-pill">${escapeHtml(t)}</span>`)
                      .join("")}</div>`
                  : formatTimeMetaHtml(it)
              }
            </div>
          </article>
        `;
      })
      .join("");

    searchResultsEl.innerHTML = `${head}<div class="mrg-hit-list">${rows}</div>`;
  }

  async function runSearch() {
    const s = state.search;
    if (!hasActiveSearch(s)) {
      s.loading = false;
      s.hits = null;
      s.error = "";
      renderSearchResults();
      return;
    }
    const seq = ++s.seq;
    s.loading = true;
    s.error = "";
    renderSearchResults();
    try {
      const res = await ctx.call("search", {
        query: String(s.query || "").trim(),
        category: s.category !== "all" ? s.category : undefined,
        scope: s.scope !== "all" ? s.scope : undefined,
        pinned_only: Boolean(s.pinnedOnly),
        limit: 12,
      });
      if (seq !== s.seq) return;
      s.hits = Array.isArray(res?.hits) ? res.hits : [];
      s.error = "";
    } catch (err) {
      if (seq !== s.seq) return;
      s.error = errMsg(err);
      s.hits = [];
    } finally {
      if (seq === s.seq) {
        s.loading = false;
        renderSearchResults();
      }
    }
  }

  function scheduleSearch(immediate = false) {
    if (searchTimer) clearTimeout(searchTimer);
    if (immediate) {
      void runSearch();
      return;
    }
    searchTimer = setTimeout(() => {
      void runSearch();
    }, 120);
  }

  function clearSearch() {
    state.search.query = "";
    state.search.category = "all";
    state.search.scope = "all";
    state.search.pinnedOnly = false;
    state.search.hits = null;
    state.search.error = "";
    state.search.loading = false;
    state.search.seq++;
    if (searchInputEl) searchInputEl.value = "";
    renderSearchFilters();
    renderSearchResults();
  }

  function buildGatewayModelOptions(currentValue = "") {
    const gw = ctx.services.get("modelGateway");
    const models = Array.isArray(gw?.models) ? gw.models : [];
    const brain = String(store.stella?.brain_model || "").trim();
    const opts = [
      {
        value: "",
        label: "跟随 Stella 主脑模型",
        sub: brain || "默认",
      },
    ];
    for (const m of models) {
      const id = String(m?.id || "").trim();
      if (!id || opts.some((o) => o.value === id)) continue;
      opts.push({
        value: id,
        label: String(m.display_name || id),
        sub: String(m.owned_by || gw?.name || ""),
      });
    }
    const cur = String(currentValue || "").trim();
    if (cur && !opts.some((o) => o.value === cur)) {
      opts.splice(1, 0, { value: cur, label: cur, sub: "当前已选" });
    }
    return opts;
  }

  function ensureGatewayModelsLoaded() {
    const gw = ctx.services.get("modelGateway");
    if (gw && (!gw.models || !gw.models.length) && typeof gw.loadModels === "function") {
      void gw
        .loadModels()
        .then(() => {
          if (!ctx.signal.aborted) renderTuningBar();
        })
        .catch(() => {});
    }
  }

  function applySnapshot(next) {
    if (!next || typeof next !== "object") return;
    state.data = {
      ...state.data,
      ...next,
      settings: { ...state.data.settings, ...(next.settings || {}) },
      stats: { ...state.data.stats, ...(next.stats || {}) },
      extraction_health: {
        model: "",
        fallback_model: "",
        last_error: "",
        consecutive_failures: 0,
        last_failed_at_ms: 0,
        last_succeeded_at_ms: 0,
        ...(next.extraction_health && typeof next.extraction_health === "object"
          ? next.extraction_health
          : {}),
      },
      items: Array.isArray(next.items) ? next.items : [],
      runs: Array.isArray(next.runs) ? next.runs : [],
      agent_signals: Array.isArray(next.agent_signals) ? next.agent_signals : [],
      agents_catalog: Array.isArray(next.agents_catalog) ? next.agents_catalog : [],
      apply_agents: next.apply_agents && typeof next.apply_agents === "object" ? next.apply_agents : {},
      source_agents: next.source_agents && typeof next.source_agents === "object" ? next.source_agents : {},
    };
    state.loaded = true;
    if (state.summaryDraft?.trim() === state.data.summary_md) state.summaryDraft = null;
    state.budgetDraft = null;

    const stats = state.data.stats;
    const totalTargets = stats.total_agent_count || state.data.agents_catalog.length;
    const applied = stats.applied_agent_count ?? state.data.agents_catalog.filter((a) => a.enabled).length;
    ctx.metric("记忆", `${stats.active_items} 条 · ${applied}/${totalTargets}`);
    if (state.data.load_error) {
      ctx.status("error", String(state.data.load_error).slice(0, 200));
    } else {
      ctx.status(
        state.data.takeover_nexus ? "active" : "online",
        `${state.data.takeover_nexus ? "已接管 Stella" : "未接管 Stella"} · 共享记忆 · ${applied}/${totalTargets} 目标`,
      );
    }
    ctx.changed();
    render();
    if (hasActiveSearch(state.search)) {
      void runSearch();
    }
  }

  async function refresh() {
    ensureGatewayModelsLoaded();
    const snapshot = await ctx.call("state");
    applySnapshot(snapshot);
    return snapshot;
  }

  async function runDreamNow({ force = true, prefer_llm = true } = {}) {
    if (state.consolidating) return;
    state.consolidating = true;
    setStatus("正在扫描 Stella 对话、Galaxia 协作与各 Agent RollLog 并巩固 Mirage 记忆…");
    renderHeaderAndKpis();
    try {
      const next = await ctx.call("dreamNow", { force, prefer_llm });
      applySnapshot(next);
      const latest = state.data.runs[0];
      const health = state.data.extraction_health || {};
      const modeText = latest ? MODE_LABELS[latest.mode] || latest.mode : "完成";
      if (
        latest?.mode === "local-heuristic" &&
        Number(health.consecutive_failures || 0) > 0 &&
        String(health.last_error || "").trim()
      ) {
        setStatus(`LLM 合成失败（已回退本地启发归纳，未推进水位线）：${health.last_error}`, true);
      } else if (String(latest?.note || "").includes("已回退")) {
        setStatus(`主模型失败已回退备用模型：${latest.note}`, true);
      } else {
        setStatus(`记忆巩固完成（${modeText}）：${latest?.note || "活体记忆已更新"}`);
      }
    } catch (err) {
      setStatus(`巩固失败：${errMsg(err)}`, true);
    } finally {
      state.consolidating = false;
      renderHeaderAndKpis();
    }
  }

  async function openSleepPreview() {
    if (state.sleeping) return;
    state.sleeping = true;
    updateDreamScene(state.data, true);
    setStatus("正在执行三层睡眠整理干跑预览（Layer 1 聚类 + Layer 3 零丢失预检）…");
    try {
      const res = await ctx.call("sleepConsolidate", { dry_run: true });
      state.sleepPreview = res;
      state.tab = "memory";
      setStatus(res?.plan?.summary || "已生成睡眠整理干跑预览");
      renderBody();
    } catch (err) {
      setStatus(`睡眠整理预览失败：${errMsg(err)}`, true);
    } finally {
      state.sleeping = false;
      updateDreamScene(state.data, state.consolidating);
    }
  }

  async function applySleepConsolidation() {
    if (state.sleeping) return;
    state.sleeping = true;
    updateDreamScene(state.data, true);
    setStatus("正在执行三层睡眠整理并运行零丢失校验…");
    try {
      const res = await ctx.call("sleepConsolidate", { dry_run: false });
      state.sleepPreview = res;
      if (res?.state) applySnapshot(res.state);
      const count = res?.plan?.total_merged_sources || 0;
      setStatus(
        res?.applied
          ? `睡眠整理完成：归档 ${count} 条重复来源并保留完整溯源，零丢失校验通过`
          : "当前无需要合并的重复记忆簇，零丢失校验通过",
      );
      renderBody();
    } catch (err) {
      setStatus(`睡眠整理已中止：${errMsg(err)}`, true);
    } finally {
      state.sleeping = false;
      updateDreamScene(state.data, state.consolidating);
    }
  }

  async function openPreview(target) {
    state.previewTarget = target || "nexus";
    setStatus(`正在生成 ${state.previewTarget} 的注入预览…`);
    try {
      state.previewData = await ctx.call("previewPrompt", { target: state.previewTarget });
      setStatus(`已生成 ${state.previewData.canonical_target} 注入预览（${state.previewData.chars} 字符）`);
      renderBody();
    } catch (err) {
      setStatus(`预览失败：${errMsg(err)}`, true);
    }
  }

  async function updateTuning(patch) {
    if (state.busy) return;
    state.busy = true;
    try {
      const next = await ctx.call("setTuning", patch);
      applySnapshot(next);
      let previewError = "";
      if (state.previewTarget) {
        state.previewData = await ctx.call("previewPrompt", { target: state.previewTarget }).catch((err) => {
          previewError = errMsg(err);
          return null;
        });
        renderBody();
      }
      setStatus(previewError ? `设置已保存，但预览失败：${previewError}` : "", Boolean(previewError));
    } catch (err) {
      setStatus(`保存失败：${errMsg(err)}`, true);
    } finally {
      state.busy = false;
    }
  }

  async function updatePolicies(patch) {
    if (state.busy) return;
    state.busy = true;
    try {
      const next = await ctx.call("setAgentPolicies", patch);
      applySnapshot(next);
      let previewError = "";
      if (state.previewTarget) {
        state.previewData = await ctx.call("previewPrompt", { target: state.previewTarget }).catch((err) => {
          previewError = errMsg(err);
          return null;
        });
        renderBody();
      }
      setStatus(previewError ? `设置已保存，但预览失败：${previewError}` : "", Boolean(previewError));
    } catch (err) {
      setStatus(`策略更新失败：${errMsg(err)}`, true);
    } finally {
      state.busy = false;
    }
  }

  function openFullscreenCloudModal() {
    const existing = document.getElementById("mrg-cloud-modal");
    if (existing) existing.remove();
    const items = (state.data.items || []).filter((it) => state.showExpired || it.temporal_state !== "expired");
    const cloudInputs = items.map((it) => ({
      id: it.id,
      tag: CATEGORY_LABELS[it.category] || it.category || "事实",
      content: it.content,
      pinned: Boolean(it.pinned),
    }));

    const backdrop = document.createElement("div");
    backdrop.id = "mrg-cloud-modal";
    backdrop.className = "hub-modal-backdrop";
    backdrop.innerHTML = `
      <div class="hub-modal" style="width:min(820px, 94vw);max-width:94vw;">
        <div class="hub-modal-head">
          <h4>Mirage 跨 Agent 知识云图</h4>
          <button class="icon-mini-btn" type="button" data-mrg-modal-close>✕</button>
        </div>
        <div class="mem-cloud-modal-stage" data-mrg-modal-stage></div>
        <div class="account-note" data-mrg-modal-info>点击标签中心聚焦分类，或点击任意记忆圆点查看完整条目</div>
      </div>
    `;
    document.body.appendChild(backdrop);

    const stage = backdrop.querySelector("[data-mrg-modal-stage]");
    const info = backdrop.querySelector("[data-mrg-modal-info]");
    let selTag = "";
    let selId = state.selectedItemId;

    const paint = () => {
      stage.innerHTML = renderMemoryCloudSvg(cloudInputs, {
        selectedTag: selTag,
        selectedId: selId,
        width: 740,
        height: 380,
      });
    };
    paint();

    stage.addEventListener("click", (e) => {
      const tagNode = e.target.closest("[data-cloud-tag]");
      if (tagNode) {
        selTag = selTag === tagNode.dataset.cloudTag ? "" : tagNode.dataset.cloudTag;
        selId = "";
        info.textContent = selTag ? `已聚焦分类：${selTag}` : "显示全部分类节点";
        paint();
        return;
      }
      const leaf = e.target.closest("[data-cloud-mem]");
      if (leaf) {
        const hit = items.find((x) => x.id === leaf.dataset.cloudMem);
        selId = hit?.id || "";
        if (hit) {
          const scopeLabel = !hit.scope || hit.scope === "global" ? "跨 Agent 统一" : `专属:${hit.scope}`;
          info.textContent = `[${CATEGORY_LABELS[hit.category] || hit.category} · ${scopeLabel}] ${hit.content}`;
        }
        paint();
      }
    });

    const close = () => backdrop.remove();
    backdrop.querySelector("[data-mrg-modal-close]").addEventListener("click", close);
    backdrop.addEventListener("click", (e) => {
      if (e.target === backdrop) close();
    });
    ctx.onDispose(close);
  }

  function renderHeaderAndKpis() {
    updateDreamScene(state.data, state.consolidating || state.sleeping);
    const d = state.data;
    const stats = d.stats || {};
    const totalTargets = stats.total_agent_count || d.agents_catalog.length;
    const applied = stats.applied_agent_count ?? d.agents_catalog.filter((a) => a.enabled).length;
    const sourcesCount = stats.source_agent_count ?? d.agents_catalog.filter((a) => a.source_enabled !== false).length;
    const latestRun = d.runs[0] || null;

    takeoverBadgeEl.textContent = d.takeover_nexus ? "已接管 Stella 记忆" : "原生记忆模式";
    takeoverBadgeEl.className = `mrg-pill ${d.takeover_nexus ? "is-violet" : "is-muted"}`;

    unifiedBadgeEl.textContent = "混合检索 · 共享记忆";
    unifiedBadgeEl.className = "mrg-pill is-blue";

    dreamBtn.disabled = state.consolidating;
    dreamBtn.textContent = state.consolidating ? "巩固中…" : "立即巩固";

    kpisEl.innerHTML = `
      <div class="mrg-kpi-card">
        <div class="mrg-kpi-top"><span class="mrg-kpi-label">活体记忆</span><span class="mrg-pill is-live">${stats.pinned_items || 0} 置顶</span></div>
        <div class="mrg-kpi-value">${stats.active_items || 0} <span class="mrg-panel-sub">/ 共 ${stats.total_items || 0} 条</span></div>
        <div class="mrg-kpi-sub">跨 Agent 统一 ${stats.unified_items ?? stats.active_items ?? 0} 条 · 已过期 ${stats.expired_items || 0} 条</div>
      </div>
      <div class="mrg-kpi-card">
        <div class="mrg-kpi-top">
          <span class="mrg-kpi-label">近期交接简报</span>
          <button
            type="button"
            class="mrg-switch"
            role="switch"
            aria-label="注入近期交接简报"
            aria-checked="${d.unified_memory ? "true" : "false"}"
            data-mrg-toggle-unified
          ></button>
        </div>
        <div class="mrg-kpi-value">${d.unified_memory ? "记忆与简报" : "仅共享记忆"}</div>
        <div class="mrg-kpi-sub">采集源 ${sourcesCount}/${totalTargets} · 注入目标 ${applied}/${totalTargets}</div>
      </div>
      <div class="mrg-kpi-card">
        <div class="mrg-kpi-top"><span class="mrg-kpi-label">最近巩固</span><span class="mrg-pill is-muted">${escapeHtml(latestRun ? MODE_LABELS[latestRun.mode] || latestRun.mode : "待运行")}</span></div>
        <div class="mrg-kpi-value">${escapeHtml(formatAge(d.last_dream_at_ms))}</div>
        <div class="mrg-kpi-sub">${escapeHtml(latestRun ? `RollLog ${latestRun.scanned_rollout_sessions} 会话 · Stella ${latestRun.scanned_nexus_msgs} 条` : "点击「立即巩固」启动首次合成")}</div>
      </div>
      <div class="mrg-kpi-card">
        <div class="mrg-kpi-top">
          <span class="mrg-kpi-label">接管 Stella 记忆</span>
          <button
            type="button"
            class="mrg-switch"
            role="switch"
            aria-label="接管 Stella 记忆"
            aria-checked="${d.takeover_nexus ? "true" : "false"}"
            data-mrg-toggle-takeover
          ></button>
        </div>
        <div class="mrg-kpi-value">${d.takeover_nexus ? "接管中" : "已暂停接管"}</div>
        <div class="mrg-kpi-sub">${d.takeover_nexus ? "同步主控提示词与 MEMORY.md" : "Stella 回退至原生静态记忆列表"}</div>
      </div>
    `;
  }

  function renderTuningBar() {
    const d = state.data;
    const s = d.settings || {};
    const curModel = String(s.synthesis_model ?? "");
    const curMinutes = Number(s.auto_dream_minutes ?? 30);
    const curBudget = Number(state.budgetDraft ?? s.max_prompt_chars ?? 3200);
    const scanLogs = toBool(s.scan_agent_logs, true);

    tuningEl.innerHTML = `
      <div class="mrg-tune-group">
        <div class="mrg-tune-head">
          <span>合成模型</span>
        </div>
        <div class="mrg-tune-model-host" data-mrg-model-picker></div>
      </div>

      <div class="mrg-tune-group">
        <div class="mrg-tune-head">
          <span>自动巩固间隔</span>
          <span class="mrg-tune-val">${curMinutes === 0 ? "仅手动" : `${curMinutes} 分钟`}</span>
        </div>
        <div class="mrg-tune-presets">
          ${INTERVAL_PRESETS.map(
            (p) =>
              `<button class="mrg-mini-pill ${curMinutes === p.min ? "is-active" : ""}" type="button" data-mrg-interval="${p.min}">${p.label}</button>`,
          ).join("")}
        </div>
      </div>

      <div class="mrg-tune-group">
        <div class="mrg-tune-head">
          <span>注入字符预算</span>
          <span class="mrg-tune-val" data-mrg-budget-label>${curBudget} 字</span>
        </div>
        <input
          class="mrg-range"
          type="range"
          min="400"
          max="12000"
          step="200"
          value="${Math.min(12000, Math.max(400, curBudget))}"
          aria-label="注入字符预算"
          data-mrg-budget-range
        />
      </div>

      <div class="mrg-tune-switches">
        <label class="mrg-switch-item">
          <button
            type="button"
            class="mrg-switch"
            role="switch"
            aria-label="扫描本地 Agent RollLog"
            aria-checked="${scanLogs ? "true" : "false"}"
            data-mrg-toggle-scan
          ></button>
          <span>扫描 RollLog</span>
        </label>
        <button class="btn btn-sm" type="button" data-mrg-action="settings" title="打开插件设置">更多设置</button>
      </div>
    `;

    const modelHost = tuningEl.querySelector("[data-mrg-model-picker]");
    if (modelHost && s.synthesis_provider && s.synthesis_provider !== "magpie") {
      const provider = s.synthesis_provider === "qoder" ? "Qoder CN CLI" : s.synthesis_provider === "codebuddy" ? "CodeBuddy CLI" : s.synthesis_provider;
      modelHost.textContent = provider + " · " + (s.synthesis_cli_model || "CLI 默认模型");
      modelHost.title = "在更多设置中修改合成提供方和模型";
    } else if (modelHost) {
      mountPopoverSelect(modelHost, {
        value: curModel,
        options: buildGatewayModelOptions(curModel),
        placeholder: "跟随 Stella 主脑模型",
        searchable: true,
        compact: true,
        dropDirection: "down",
        onChange: (val) => {
          void updateTuning({ synthesis_model: val });
        },
      });
    }
  }

  function renderPreviewPanel() {
    if (!state.previewData) return "";
    const p = state.previewData;
    const modeLabel = INJECTION_LABELS[p.injection_mode] || p.injection_mode;
    return `
      <div class="mrg-preview-box" data-mrg-preview-box>
        <div class="mrg-panel-head">
          <div>
            <span class="mrg-panel-title">注入上下文预览 · ${escapeHtml(p.canonical_target)}</span>
            <span class="mrg-pill ${p.enabled ? "is-live" : "is-warn"}" style="margin-left:6px;">${p.enabled ? "已启用注入" : "当前目标已关闭"}</span>
            <span class="mrg-pill is-blue" style="margin-left:4px;">共享记忆</span>
            <span class="mrg-pill is-muted" style="margin-left:4px;">${escapeHtml(modeLabel)} · ${p.chars} 字符</span>
          </div>
          <div style="display:flex;gap:6px;">
            ${p.prompt ? `<button class="btn btn-sm" type="button" data-mrg-copy-preview>复制注入块</button>` : ""}
            <button class="btn btn-sm" type="button" data-mrg-close-preview>关闭</button>
          </div>
        </div>
        <pre class="mrg-preview-code">${escapeHtml(
          p.prompt || (p.enabled ? "（当前没有可注入的活跃记忆内容，请先写入条目或执行一次记忆巩固）" : "（该目标已关闭 Mirage 记忆注入）"),
        )}</pre>
      </div>
    `;
  }

  function renderSleepPreviewPanel() {
    const sp = state.sleepPreview;
    if (!sp?.plan) return "";
    const plan = sp.plan;
    const ver = sp.verification || {};
    const clusters = Array.isArray(plan.clusters) ? plan.clusters : [];
    const issues = Array.isArray(ver.issues) ? ver.issues : [];
    const canApply = !sp.applied && clusters.length > 0 && ver.verified !== false;
    return `
      <div class="mrg-preview-box mrg-sleep-panel" data-mrg-sleep-panel>
        <div class="mrg-panel-head">
          <div>
            <span class="mrg-panel-title">三层睡眠整理${sp.applied ? "（已应用）" : "（干跑预览）"}</span>
            <span class="mrg-pill ${ver.verified ? "is-live" : "is-warn"}" style="margin-left:6px;">
              ${ver.verified ? "零丢失校验通过" : `校验发现 ${issues.length} 个问题`}
            </span>
            <span class="mrg-pill is-muted" style="margin-left:4px;">
              活跃 ${plan.total_active_before || 0} → ${plan.total_active_after || 0} · 保留置顶 ${ver.pinned_preserved_count || 0}
            </span>
          </div>
          <div style="display:flex;gap:6px;">
            ${
              canApply
                ? `<button class="btn btn-sm btn-primary" type="button" data-mrg-sleep-apply ${state.sleeping ? "disabled" : ""}>确认执行整理</button>`
                : ""
            }
            <button class="btn btn-sm" type="button" data-mrg-sleep-close>关闭</button>
          </div>
        </div>
        <div class="mrg-panel-sub">${escapeHtml(plan.summary || "")}</div>
        ${
          issues.length
            ? `<div class="mrg-search-empty is-err">${issues.map((m) => escapeHtml(m)).join("；")}</div>`
            : ""
        }
        ${
          clusters.length
            ? `<div class="mrg-sleep-clusters">
                ${clusters
                  .map(
                    (c) => `
                  <div class="mrg-sleep-cluster">
                    <div class="mrg-sleep-head">
                      <div class="mrg-item-badges">
                        <span class="mrg-pill is-violet">${escapeHtml(CATEGORY_LABELS[c.category] || c.category)}</span>
                        <span class="mrg-pill is-blue">${escapeHtml(c.scope === "global" ? "统一" : c.scope)}</span>
                        ${c.target_pinned ? `<span class="mrg-pill is-live">置顶保留原文</span>` : ""}
                      </div>
                      <span class="mrg-panel-sub">归档 ${c.merged_source_ids?.length || 0} 条 → ${escapeHtml(c.target_id)}</span>
                    </div>
                    <div class="mrg-item-content">${escapeHtml(c.proposed_content || c.target_content || "")}</div>
                    ${
                      c.earliest_sent_at || c.latest_sent_at
                        ? `<div class="mrg-sleep-bounds">事件时间跨度：${escapeHtml(c.earliest_sent_at || "--")} ~ ${escapeHtml(c.latest_sent_at || "--")}</div>`
                        : ""
                    }
                    <div class="mrg-panel-sub">${escapeHtml(c.rationale || "")}</div>
                  </div>`,
                  )
                  .join("")}
              </div>`
            : `<div class="mrg-search-empty">未发现需要合并归档的重复记忆簇，现有记忆库保持干净。</div>`
        }
      </div>
    `;
  }

  function renderMemoryTab() {
    const d = state.data;
    const items = d.items || [];
    const filtered = sortItemsByCreatedAt(
      items.filter((it) => {
        if (!state.showMerged && it.merged_into) return false;
        if (!state.showExpired && it.temporal_state === "expired") return false;
        if (state.categoryFilter !== "all" && it.category !== state.categoryFilter) return false;
        const scope = it.scope || "global";
        if (state.scopeFilter === "global" && scope !== "global") return false;
        if (state.scopeFilter === "scoped" && scope === "global") return false;
        return true;
      }),
    );
    const cloudInputs = items
      .filter((it) => !it.merged_into && (state.showExpired || it.temporal_state !== "expired"))
      .map((it) => ({
        id: it.id,
        tag: CATEGORY_LABELS[it.category] || it.category || "事实",
        content: it.content,
        pinned: Boolean(it.pinned),
      }));
    const selectedCloudTag = state.categoryFilter !== "all" ? CATEGORY_LABELS[state.categoryFilter] || "" : "";
    const selectedItem = state.selectedItemId ? items.find((x) => x.id === state.selectedItemId) : null;
    const summaryVal = state.summaryDraft !== null ? state.summaryDraft : d.summary_md || "";
    const budget = Math.max(400, Number(d.settings?.max_prompt_chars) || 3200);
    const budgetPct = Math.min(100, Math.round((summaryVal.length / budget) * 100));
    const scopeOptions = [
      { value: "global", label: "跨 Agent 统一" },
      ...(d.agents_catalog || [])
        .filter((a) => a.kind !== "hub")
        .map((a) => ({ value: a.key, label: `仅 ${a.label}` })),
    ];

    return `
      ${renderSleepPreviewPanel()}
      ${renderPreviewPanel()}
      <div class="mrg-split">
        <div class="mrg-col mrg-col-left">
          <div class="mrg-panel">
            <div class="mrg-panel-head">
              <div>
                <div class="mrg-panel-title">长期记忆知识云图</div>
                <div class="mrg-panel-sub">点击分类节点筛选条目，点击记忆圆点查看详情</div>
              </div>
              <div style="display:flex;gap:6px;">
                ${state.categoryFilter !== "all" ? `<button class="btn btn-sm" type="button" data-mrg-cat="all">显示全部</button>` : ""}
                <button class="btn btn-sm" type="button" data-mrg-cloud-expand>放大云图</button>
              </div>
            </div>
            <div class="mrg-cloud-box">
              ${renderMemoryCloudSvg(cloudInputs, {
                selectedTag: selectedCloudTag,
                selectedId: state.selectedItemId,
                width: 460,
                height: 228,
              })}
            </div>
            ${
              selectedItem
                ? `<div class="mrg-cloud-selected">
                    <strong>[${escapeHtml(CATEGORY_LABELS[selectedItem.category] || selectedItem.category)} · ${
                      !selectedItem.scope || selectedItem.scope === "global" ? "跨 Agent 统一" : `专属:${escapeHtml(selectedItem.scope)}`
                    }]</strong> ${escapeHtml(selectedItem.content)}
                  </div>`
                : ""
            }
          </div>

          <div class="mrg-panel mrg-panel-summary">
            <div class="mrg-panel-head">
              <div>
                <div class="mrg-panel-title">活体记忆摘要（Memory Summary）</div>
                <div class="mrg-panel-sub">每次巩固综合多源 RollLog 重写画像，可随时手动修订并同步 MEMORY.md</div>
              </div>
              <button class="btn btn-sm btn-primary" type="button" data-mrg-save-summary>保存摘要</button>
            </div>
            <textarea
              class="input mrg-summary-editor"
              data-mrg-summary-input
              placeholder="尚未生成活体摘要。可点击「立即巩固」自动合成，或直接在此编辑用户画像、约束与项目上下文…"
            >${escapeHtml(summaryVal)}</textarea>
            <div class="mrg-budget-bar">
              <div class="mrg-budget-fill ${budgetPct > 85 ? "is-warn" : ""}" style="width:${budgetPct}%"></div>
            </div>
            <div class="mrg-panel-head">
              <span class="mrg-panel-sub">摘要长度：${summaryVal.length} / 单次注入预算 ${budget} 字符（${budgetPct}%）</span>
              <span class="mrg-panel-sub">${d.takeover_nexus ? "保存后自动同步 Stella MEMORY.md" : "未接管 Stella，仅保存于插件"}</span>
            </div>
          </div>
        </div>

        <div class="mrg-col mrg-col-right">
          <div class="mrg-col-right-inner">
          ${
            d.unified_memory && (d.cross_agent_brief?.trim() || (d.agent_signals || []).length)
              ? `<div class="mrg-unified-brief">
                  <div class="mrg-panel-head">
                    <span class="mrg-panel-title">跨 Agent 统一交接上下文（自动融合各 Agent RollLog）</span>
                    <span class="mrg-pill is-blue">${(d.agent_signals || []).length} 个活跃来源</span>
                  </div>
                  ${
                    d.cross_agent_brief?.trim()
                      ? `<div class="mrg-unified-brief-body">${escapeHtml(d.cross_agent_brief.trim())}</div>`
                      : ""
                  }
                  ${
                    (d.agent_signals || []).length
                      ? `<div class="mrg-signal-row">
                          ${d.agent_signals
                            .map(
                              (sig) =>
                                `<span class="mrg-src-tag" title="${escapeHtml(sig.latest_cwd || sig.latest_title)}">${escapeHtml(sig.agent)} · ${sig.session_count} 会话</span>`,
                            )
                            .join("")}
                        </div>`
                      : ""
                  }
                </div>`
              : ""
          }

          <div class="mrg-panel mrg-panel-items">
            <div class="mrg-panel-head">
              <div>
                <div class="mrg-panel-title">结构化记忆条目（${filtered.length}）</div>
                <div class="mrg-panel-sub">置顶条目受保护不被裁剪；按创建时间（created_at）倒序排列，区分事件时间与保存时间</div>
              </div>
              <div style="display:flex;gap:10px;align-items:center;flex-wrap:wrap;">
                <label class="toggle-check" style="font-size:11.5px;">
                  <input type="checkbox" data-mrg-show-merged ${state.showMerged ? "checked" : ""} />
                  <span>显示已归档合并</span>
                </label>
                <label class="toggle-check" style="font-size:11.5px;">
                  <input type="checkbox" data-mrg-show-expired ${state.showExpired ? "checked" : ""} />
                  <span>显示已过期</span>
                </label>
              </div>
            </div>

            <div class="mrg-chip-bar">
              ${[
                ["all", "全部作用域"],
                ["global", "跨 Agent 统一"],
                ["scoped", "单 Agent 专属"],
              ]
                .map(
                  ([k, label]) =>
                    `<button class="mrg-chip ${state.scopeFilter === k ? "is-active" : ""}" type="button" data-mrg-scope-filter="${k}">${label}</button>`,
                )
                .join("")}
            </div>

            <div class="mrg-chip-bar">
              ${[["all", "全部分类"], ...Object.entries(CATEGORY_LABELS)]
                .map(
                  ([k, label]) =>
                    `<button class="mrg-chip ${state.categoryFilter === k ? "is-active" : ""}" type="button" data-mrg-cat="${k}">${label}</button>`,
                )
                .join("")}
            </div>

            <form class="mrg-add-form" data-mrg-add-form>
              <div class="mrg-add-row">
                <select class="input" name="category" aria-label="记忆分类">
                  ${Object.entries(CATEGORY_LABELS)
                    .map(([k, label]) => `<option value="${k}">${label}</option>`)
                    .join("")}
                </select>
                <select class="input" name="scope" aria-label="记忆作用域">
                  ${scopeOptions
                    .map((opt) => `<option value="${escapeHtml(opt.value)}">${escapeHtml(opt.label)}</option>`)
                    .join("")}
                </select>
                <select class="input" name="temporal_state" aria-label="时效状态">
                  <option value="active">生效中</option>
                  <option value="planned">计划中</option>
                  <option value="completed">已完成</option>
                </select>
                <label class="toggle-check" style="font-size:12px;">
                  <input type="checkbox" name="pinned" checked />
                  <span>置顶</span>
                </label>
              </div>
              <textarea class="input" name="content" rows="2" placeholder="写入一条长期记忆（跨 Agent 统一共享或单 Agent 专属规则）…" required></textarea>
              <div style="display:flex;justify-content:flex-end;">
                <button class="btn btn-sm btn-primary" type="submit">写入记忆条目</button>
              </div>
            </form>

            <div class="mrg-item-list">
              ${
                filtered.length
                  ? filtered
                      .map((it) => {
                        const temp = TEMPORAL_LABELS[it.temporal_state] || TEMPORAL_LABELS.active;
                        const catLabel = CATEGORY_LABELS[it.category] || it.category || "事实";
                        const scope = it.scope || "global";
                        const isGlobal = scope === "global";
                        const mergedFrom = Array.isArray(it.merged_from) ? it.merged_from : [];
                        const isMerged = Boolean(it.merged_into);
                        return `
                          <article class="mrg-item-card ${it.pinned ? "is-pinned" : ""} ${it.temporal_state === "expired" ? "is-expired" : ""} ${isMerged ? "is-merged" : ""}" data-mrg-item="${escapeHtml(it.id)}">
                            <div class="mrg-item-head">
                              <div class="mrg-item-badges">
                                <span class="mrg-pill ${isGlobal ? "is-blue" : "is-warn"}">${isGlobal ? "跨 Agent 统一" : `专属: ${escapeHtml(scope)}`}</span>
                                <span class="mrg-pill is-violet">${escapeHtml(catLabel)}</span>
                                <span class="mrg-pill ${temp.cls}">${escapeHtml(temp.text)}</span>
                                ${it.pinned ? `<span class="mrg-pill is-live">置顶</span>` : ""}
                                ${isMerged ? `<span class="mrg-pill is-muted" title="已归档并入目标 ${escapeHtml(it.merged_into)}">已合并归档</span>` : ""}
                                ${mergedFrom.length ? `<span class="mrg-pill is-blue" title="吸收来源：${escapeHtml(mergedFrom.join(", "))}">合并来源 ${mergedFrom.length}</span>` : ""}
                              </div>
                              ${formatTimeMetaHtml(it)}
                            </div>
                            <div class="mrg-item-content">${escapeHtml(it.content)}</div>
                            ${
                              isMerged || it.earliest_sent_at || it.latest_sent_at
                                ? `<div class="mrg-provenance-row">
                                    ${isMerged ? `<span>mergedInto：<code>${escapeHtml(it.merged_into)}</code></span>` : ""}
                                    ${it.earliest_sent_at || it.latest_sent_at ? `<span>事件时间跨度：${escapeHtml(it.earliest_sent_at || "--")} ~ ${escapeHtml(it.latest_sent_at || "--")}</span>` : ""}
                                  </div>`
                                : ""
                            }
                            <div class="mrg-item-foot">
                              <div class="mrg-sources">
                                <span>来源：</span>
                                ${(it.sources && it.sources.length ? it.sources : ["manual"])
                                  .map((s) => `<span class="mrg-src-tag">${escapeHtml(s)}</span>`)
                                  .join("")}
                              </div>
                              <div class="mrg-item-actions">
                                <button class="btn btn-sm" type="button" data-mrg-toggle-scope="${escapeHtml(it.id)}">${isGlobal ? "设为专属" : "升为统一"}</button>
                                <button class="btn btn-sm ${it.pinned ? "btn-primary" : ""}" type="button" data-mrg-pin="${escapeHtml(it.id)}">${it.pinned ? "取消置顶" : "置顶"}</button>
                                <button class="btn btn-sm" type="button" data-mrg-cycle-temporal="${escapeHtml(it.id)}">切状态</button>
                                <button class="btn btn-sm btn-danger" type="button" data-mrg-del="${escapeHtml(it.id)}">删除</button>
                              </div>
                            </div>
                          </article>
                        `;
                      })
                      .join("")
                  : `<div class="empty-state">当前筛选条件下暂无记忆条目。</div>`
              }
            </div>
          </div>
          </div>
        </div>
      </div>
    `;
  }

  function renderAgentCard(agent) {
    const modeLabel = INJECTION_LABELS[agent.injection_mode] || agent.injection_mode;
    const sourceOn = agent.source_enabled !== false;
    const signal = (state.data.agent_signals || []).find((s) => s.agent === agent.key);
    return `
      <div class="mrg-agent-card ${agent.enabled ? "is-on" : "is-off"}" data-mrg-agent-card="${escapeHtml(agent.key)}">
        <div class="mrg-agent-top">
          <div class="mrg-agent-id">
            <span class="mrg-agent-name">${escapeHtml(agent.label)}</span>
            <span class="mrg-agent-key">${escapeHtml(agent.key)}</span>
          </div>
          <span class="mrg-pill ${agent.enabled ? "is-live" : "is-muted"}">${escapeHtml(modeLabel)}</span>
        </div>
        <div class="mrg-agent-toggles">
          <div class="mrg-agent-toggle-cell">
            <span>接收记忆注入</span>
            <button
              type="button"
              class="mrg-switch"
              role="switch"
              aria-label="应用记忆到 ${escapeHtml(agent.label)}"
              aria-checked="${agent.enabled ? "true" : "false"}"
              data-mrg-agent-toggle="${escapeHtml(agent.key)}"
            ></button>
          </div>
          <div class="mrg-agent-toggle-cell">
            <span>贡献 RollLog</span>
            <button
              type="button"
              class="mrg-switch"
              role="switch"
              aria-label="从 ${escapeHtml(agent.label)} 采集 RollLog"
              aria-checked="${sourceOn ? "true" : "false"}"
              data-mrg-source-toggle="${escapeHtml(agent.key)}"
            ></button>
          </div>
        </div>
        ${
          signal
            ? `<div class="mrg-agent-signal" title="${escapeHtml(signal.excerpt || signal.latest_title)}">近期日志：${signal.session_count} 会话 · ${escapeHtml(signal.latest_title || signal.excerpt)}</div>`
            : `<div class="mrg-agent-signal">近期日志：暂无扫描记录</div>`
        }
        <div class="mrg-agent-meta">
          <span class="mrg-panel-sub">${agent.enabled ? "按查询召回 + 共享记忆" : "当前不注入记忆"}</span>
          <button class="btn btn-sm" type="button" data-mrg-preview-target="${escapeHtml(agent.key)}">预览注入</button>
        </div>
      </div>
    `;
  }

  function renderAgentsTab() {
    const d = state.data;
    const catalog = d.agents_catalog || [];
    const hubs = catalog.filter((a) => a.kind === "hub");
    const builtins = catalog.filter((a) => a.kind === "agent");
    const customs = catalog.filter((a) => a.kind === "custom");

    return `
      ${renderPreviewPanel()}
      ${
        hubs.length
          ? `<div class="mrg-policy-group-title">Stella 主控与 Galaxia 协作面</div>
             <div class="mrg-agent-grid">${hubs.map(renderAgentCard).join("")}</div>`
          : ""
      }

      ${
        builtins.length
          ? `<div class="mrg-policy-group-title">内置本地 Agent（6 个）</div>
             <div class="mrg-agent-grid">${builtins.map(renderAgentCard).join("")}</div>`
          : ""
      }

      ${
        customs.length
          ? `<div class="mrg-policy-group-title">自定义 Agent</div>
             <div class="mrg-agent-grid">${customs.map(renderAgentCard).join("")}</div>`
          : ""
      }
    `;
  }

  function renderRunsTab() {
    const runs = state.data.runs || [];
    return `
      <div class="mrg-policy-banner">
        <div>
          <div class="mrg-panel-title">异步巩固与扫描历史（最近 ${runs.length} 次）</div>
          <div class="mrg-panel-sub">每次巩固读取 Stella 对话、Galaxia 协作与已启用采集的 Agent RollLog，并自动剥离已注入记忆块防止循环回声</div>
        </div>
        <div style="display:flex;gap:6px;align-items:center;">
          ${
            state.confirmReset
              ? `<span class="mrg-panel-sub" style="color:var(--danger);">确认清空记忆条目与摘要？</span>
                 <button class="btn btn-sm btn-danger" type="button" data-mrg-reset-confirm>确认清空</button>
                 <button class="btn btn-sm" type="button" data-mrg-reset-cancel>取消</button>`
              : `<button class="btn btn-sm" type="button" data-mrg-clear-runs>清空日志</button>
                 <button class="btn btn-sm btn-danger" type="button" data-mrg-reset-ask>重置记忆库</button>`
          }
        </div>
      </div>
      <div class="mrg-run-list">
        ${
          runs.length
            ? runs
                .map((r) => {
                  const durMs = Math.max(0, Number(r.finished_at_ms || 0) - Number(r.started_at_ms || 0));
                  return `
                    <div class="mrg-run-card">
                      <div class="mrg-run-head">
                        <div style="display:flex;align-items:center;gap:6px;flex-wrap:wrap;">
                          <span class="mrg-pill is-violet">${escapeHtml(MODE_LABELS[r.mode] || r.mode)}</span>
                          <strong>${escapeHtml(r.model || "local")}</strong>
                          <span class="mrg-panel-sub">${escapeHtml(formatClock(r.finished_at_ms || r.started_at_ms))}</span>
                        </div>
                        <span class="mrg-panel-sub">${durMs >= 1000 ? `${(durMs / 1000).toFixed(1)}s` : `${durMs}ms`}</span>
                      </div>
                      <div class="mrg-run-metrics">
                        <span>Stella 消息 ${r.scanned_nexus_msgs || 0}</span>
                        <span>Galaxia ${r.scanned_swarm_msgs || 0}</span>
                        <span>RollLog 会话 ${r.scanned_rollout_sessions || 0}</span>
                        <span>+${r.added || 0} 新增</span>
                        <span>~${r.updated || 0} 更新</span>
                        <span>⏱${r.expired || 0} 过期</span>
                        <span>⚡${r.conflicts_resolved || 0} 冲突消解</span>
                      </div>
                      ${r.note ? `<div class="mrg-panel-sub">${escapeHtml(r.note)}</div>` : ""}
                    </div>
                  `;
                })
                .join("")
            : `<div class="empty-state">暂无巩固记录，点击「立即巩固」触发首次记忆合成。</div>`
        }
      </div>
    `;
  }

  function renderBody() {
    for (const btn of root.querySelectorAll("[data-mrg-tab]")) {
      btn.classList.toggle("is-active", btn.dataset.mrgTab === state.tab);
    }
    if (state.tab === "agents") bodyEl.innerHTML = renderAgentsTab();
    else if (state.tab === "runs") bodyEl.innerHTML = renderRunsTab();
    else bodyEl.innerHTML = renderMemoryTab();
  }

  function renderHealthBanner() {
    if (!healthBannerEl) return;
    const h = state.data.extraction_health || {};
    const failures = Number(h.consecutive_failures || 0);
    const errText = String(h.last_error || "").trim();
    if (failures <= 0 || !errText) {
      healthBannerEl.hidden = true;
      healthBannerEl.innerHTML = "";
      return;
    }
    const model = String(h.model || "").trim() || "默认合成模型";
    const fallback = String(h.fallback_model || "").trim();
    const failedAt = Number(h.last_failed_at_ms || 0);
    const fallbackSucceeded =
      fallback && Number(h.last_succeeded_at_ms || 0) >= failedAt && failedAt > 0;
    const hint = fallbackSucceeded
      ? `已临时回退至 ${fallback} 完成本轮合成；请检查或更换合成模型。`
      : fallback
        ? `已尝试回退至 ${fallback} 仍失败，本次已回退本地启发归纳且未推进水位线，后续巩固将自动重试。`
        : "本次已回退本地启发归纳且未推进水位线，后续巩固将自动重试。";

    healthBannerEl.hidden = false;
    healthBannerEl.innerHTML = `
      <div class="mrg-health-banner" role="alert">
        <div class="mrg-health-main">
          <div class="mrg-health-head">
            <span class="mrg-pill is-warn">连续失败 ${failures} 次</span>
            <strong>记忆合成模型异常：${escapeHtml(model)}</strong>
            ${fallback ? `<span class="mrg-panel-sub">回退模型：${escapeHtml(fallback)}</span>` : ""}
            ${failedAt > 0 ? `<span class="mrg-panel-sub">${escapeHtml(formatClock(failedAt))}</span>` : ""}
          </div>
          <div class="mrg-health-error">${escapeHtml(errText)}</div>
          <div class="mrg-panel-sub">${escapeHtml(hint)}</div>
        </div>
        <div class="mrg-health-actions">
          <button class="btn btn-sm" type="button" data-mrg-action="dream" ${state.consolidating ? "disabled" : ""}>立即重试</button>
        </div>
      </div>
    `;
  }

  function render() {
    renderSearchFilters();
    renderSearchResults();
    renderHeaderAndKpis();
    renderTuningBar();
    renderHealthBanner();
    renderBody();
  }

  ctx.listen(root, "click", async (e) => {
    const searchCat = e.target.closest("[data-mrg-search-cat]");
    if (searchCat) {
      state.search.category = searchCat.dataset.mrgSearchCat;
      renderSearchFilters();
      scheduleSearch(true);
      return;
    }

    const searchScope = e.target.closest("[data-mrg-search-scope]");
    if (searchScope) {
      state.search.scope = searchScope.dataset.mrgSearchScope;
      renderSearchFilters();
      scheduleSearch(true);
      return;
    }

    if (e.target.closest("[data-mrg-search-pinned]")) {
      state.search.pinnedOnly = !state.search.pinnedOnly;
      renderSearchFilters();
      scheduleSearch(true);
      return;
    }

    if (e.target.closest("[data-mrg-search-run]")) {
      state.search.query = searchInputEl.value;
      scheduleSearch(true);
      return;
    }

    if (e.target.closest("[data-mrg-search-clear]")) {
      clearSearch();
      return;
    }

    const tabBtn = e.target.closest("[data-mrg-tab]");
    if (tabBtn) {
      state.tab = tabBtn.dataset.mrgTab;
      state.confirmReset = false;
      renderBody();
      return;
    }

    const actionBtn = e.target.closest("[data-mrg-action]");
    if (actionBtn) {
      const act = actionBtn.dataset.mrgAction;
      if (act === "dream") return void runDreamNow({ force: true, prefer_llm: true });
      if (act === "sleep-preview") return void openSleepPreview();
      if (act === "settings") return void ctx.settings.open();
      if (act === "preview-stella") return void openPreview(state.previewTarget || "nexus");
      if (act === "copy-unified") {
        try {
          const prev = await ctx.call("previewPrompt", { target: "nexus" });
          const text = prev?.prompt || state.data.summary_md || "";
          if (!text) {
            setStatus("暂无可复制的统一记忆内容", true);
            return;
          }
          await ctx.copy(text);
          setStatus(`已复制跨 Agent 统一记忆（${text.length} 字符）`);
        } catch (err) {
          setStatus(`复制失败：${errMsg(err)}`, true);
        }
        return;
      }
      if (act === "import-legacy") {
        setStatus("正在导入 Stella 旧版静态记忆…");
        try {
          applySnapshot(await ctx.call("importLegacy"));
          setStatus("已完成 Stella 旧记忆导入");
        } catch (err) {
          setStatus(`导入失败：${errMsg(err)}`, true);
        }
      }
      return;
    }

    if (e.target.closest("[data-mrg-toggle-takeover]")) {
      await updateTuning({ takeover_nexus: !state.data.takeover_nexus });
      return;
    }

    if (e.target.closest("[data-mrg-toggle-unified]")) {
      await updateTuning({ unified_memory: !state.data.unified_memory });
      return;
    }

    if (e.target.closest("[data-mrg-toggle-scan]")) {
      const cur = toBool(state.data.settings?.scan_agent_logs, true);
      await updateTuning({ scan_agent_logs: !cur });
      return;
    }

    const intervalBtn = e.target.closest("[data-mrg-interval]");
    if (intervalBtn) {
      const minutes = Number(intervalBtn.dataset.mrgInterval);
      await updateTuning({ auto_dream_minutes: minutes });
      return;
    }

    if (e.target.closest("[data-mrg-cloud-expand]")) {
      openFullscreenCloudModal();
      return;
    }

    const scopeChip = e.target.closest("[data-mrg-scope-filter]");
    if (scopeChip) {
      state.scopeFilter = scopeChip.dataset.mrgScopeFilter;
      renderBody();
      return;
    }

    const catChip = e.target.closest("[data-mrg-cat]");
    if (catChip) {
      state.categoryFilter = catChip.dataset.mrgCat;
      renderBody();
      return;
    }

    const cloudTag = e.target.closest("[data-cloud-tag]");
    if (cloudTag) {
      const mapped = LABEL_TO_CATEGORY[cloudTag.dataset.cloudTag] || "all";
      state.categoryFilter = state.categoryFilter === mapped ? "all" : mapped;
      state.selectedItemId = "";
      renderBody();
      return;
    }

    const cloudLeaf = e.target.closest("[data-cloud-mem]");
    if (cloudLeaf) {
      state.selectedItemId = state.selectedItemId === cloudLeaf.dataset.cloudMem ? "" : cloudLeaf.dataset.cloudMem;
      renderBody();
      return;
    }

    if (e.target.closest("[data-mrg-save-summary]")) {
      const editor = bodyEl.querySelector("[data-mrg-summary-input]");
      if (!editor) return;
      setStatus("正在保存活体记忆摘要…");
      try {
        applySnapshot(await ctx.call("saveSummary", { summary_md: editor.value }));
        setStatus("摘要已保存，清空后可恢复自动生成");
      } catch (err) {
        setStatus(`保存失败：${errMsg(err)}`, true);
      }
      return;
    }

    const scopeBtn = e.target.closest("[data-mrg-toggle-scope]");
    if (scopeBtn) {
      const id = scopeBtn.dataset.mrgToggleScope;
      const item = (state.data.items || []).find((x) => x.id === id);
      if (!item) return;
      const curScope = item.scope || "global";
      const activeAgents = agentKeys();
      const fallbackAgent = (item.sources || []).find((s) => activeAgents.includes(s)) || activeAgents[0];
      if (curScope === "global" && !fallbackAgent) return ctx.status("warn", "没有可用的 Agent");
      const nextScope = curScope === "global" ? fallbackAgent : "global";
      try {
        applySnapshot(
          await ctx.call("upsertItem", {
            id: item.id,
            category: item.category,
            content: item.content,
            temporal_state: item.temporal_state,
            scope: nextScope,
            pinned: item.pinned,
            confidence: item.confidence,
            sources: item.sources,
          }),
        );
        setStatus(nextScope === "global" ? "已升级为跨 Agent 统一记忆" : `已切换为 ${nextScope} 专属记忆`);
      } catch (err) {
        setStatus(`切换作用域失败：${errMsg(err)}`, true);
      }
      return;
    }

    const pinBtn = e.target.closest("[data-mrg-pin]");
    if (pinBtn) {
      try {
        applySnapshot(await ctx.call("togglePin", { id: pinBtn.dataset.mrgPin }));
        setStatus("置顶状态已更新");
      } catch (err) {
        setStatus(`操作失败：${errMsg(err)}`, true);
      }
      return;
    }

    const cycleBtn = e.target.closest("[data-mrg-cycle-temporal]");
    if (cycleBtn) {
      const id = cycleBtn.dataset.mrgCycleTemporal;
      const item = (state.data.items || []).find((x) => x.id === id);
      if (!item) return;
      const order = ["active", "planned", "completed", "expired"];
      const nextState = order[(order.indexOf(item.temporal_state) + 1) % order.length];
      try {
        applySnapshot(
          await ctx.call("upsertItem", {
            id: item.id,
            category: item.category,
            content: item.content,
            temporal_state: nextState,
            scope: item.scope || "global",
            pinned: item.pinned,
            confidence: item.confidence,
            sources: item.sources,
          }),
        );
        setStatus(`已切换时效状态为 ${TEMPORAL_LABELS[nextState]?.text || nextState}`);
      } catch (err) {
        setStatus(`切换失败：${errMsg(err)}`, true);
      }
      return;
    }

    const delBtn = e.target.closest("[data-mrg-del]");
    if (delBtn) {
      try {
        applySnapshot(await ctx.call("deleteItem", { id: delBtn.dataset.mrgDel }));
        setStatus("记忆条目已删除");
      } catch (err) {
        setStatus(`删除失败：${errMsg(err)}`, true);
      }
      return;
    }

    const agentToggle = e.target.closest("[data-mrg-agent-toggle]");
    if (agentToggle) {
      const key = agentToggle.dataset.mrgAgentToggle;
      const cur = agentToggle.getAttribute("aria-checked") === "true";
      await updatePolicies({ apply_agents: { [key]: !cur } });
      return;
    }

    const sourceToggle = e.target.closest("[data-mrg-source-toggle]");
    if (sourceToggle) {
      const key = sourceToggle.dataset.mrgSourceToggle;
      const cur = sourceToggle.getAttribute("aria-checked") === "true";
      await updatePolicies({ source_agents: { [key]: !cur } });
      return;
    }

    const prevTarget = e.target.closest("[data-mrg-preview-target]");
    if (prevTarget) {
      await openPreview(prevTarget.dataset.mrgPreviewTarget);
      return;
    }

    if (e.target.closest("[data-mrg-sleep-apply]")) {
      await applySleepConsolidation();
      return;
    }

    if (e.target.closest("[data-mrg-sleep-close]")) {
      state.sleepPreview = null;
      renderBody();
      return;
    }

    if (e.target.closest("[data-mrg-close-preview]")) {
      state.previewData = null;
      state.previewTarget = "";
      renderBody();
      return;
    }

    if (e.target.closest("[data-mrg-copy-preview]")) {
      if (state.previewData?.prompt) {
        await ctx.copy(state.previewData.prompt);
        setStatus("已复制记忆注入上下文");
      }
      return;
    }

    if (e.target.closest("[data-mrg-clear-runs]")) {
      try {
        applySnapshot(await ctx.call("reset", { clear_runs: true }));
        setStatus("已清空巩固日志");
      } catch (err) {
        setStatus(`清空失败：${errMsg(err)}`, true);
      }
      return;
    }

    if (e.target.closest("[data-mrg-reset-ask]")) {
      state.confirmReset = true;
      renderBody();
      return;
    }
    if (e.target.closest("[data-mrg-reset-cancel]")) {
      state.confirmReset = false;
      renderBody();
      return;
    }
    if (e.target.closest("[data-mrg-reset-confirm]")) {
      state.confirmReset = false;
      try {
        const reset = await ctx.call("reset", { clear_items: true, clear_summary: true });
        state.summaryDraft = null;
        state.previewData = null;
        applySnapshot(reset);
        setStatus("已重置 Mirage 记忆库");
      } catch (err) {
        setStatus(`重置失败：${errMsg(err)}`, true);
      }
    }
  });

  ctx.listen(root, "input", (e) => {
    if (e.target.matches("[data-mrg-search-input]")) {
      state.search.query = e.target.value;
      scheduleSearch(false);
    } else if (e.target.matches("[data-mrg-summary-input]")) {
      state.summaryDraft = e.target.value;
    } else if (e.target.matches("[data-mrg-budget-range]")) {
      state.budgetDraft = Number(e.target.value);
      const lbl = tuningEl.querySelector("[data-mrg-budget-label]");
      if (lbl) lbl.textContent = `${state.budgetDraft} 字`;
    }
  });

  ctx.listen(root, "keydown", (e) => {
    if (!e.target.matches("[data-mrg-search-input]")) return;
    if (e.key === "Enter") {
      e.preventDefault();
      state.search.query = e.target.value;
      scheduleSearch(true);
    } else if (e.key === "Escape") {
      e.preventDefault();
      clearSearch();
    }
  });

  ctx.listen(root, "change", async (e) => {
    if (e.target.matches("[data-mrg-budget-range]")) {
      const val = Number(e.target.value);
      await updateTuning({ max_prompt_chars: val });
      return;
    }
    if (e.target.matches("[data-mrg-show-merged]")) {
      state.showMerged = Boolean(e.target.checked);
      renderBody();
      return;
    }
    if (e.target.matches("[data-mrg-show-expired]")) {
      state.showExpired = Boolean(e.target.checked);
      renderBody();
      return;
    }
  });

  ctx.listen(root, "submit", async (e) => {
    if (!e.target.matches("[data-mrg-add-form]")) return;
    e.preventDefault();
    const fd = new FormData(e.target);
    const content = String(fd.get("content") || "").trim();
    if (!content) return;
    const scope = String(fd.get("scope") || "global").trim() || "global";
    try {
      applySnapshot(
        await ctx.call("upsertItem", {
          category: String(fd.get("category") || "fact"),
          scope,
          temporal_state: String(fd.get("temporal_state") || "active"),
          pinned: Boolean(fd.get("pinned")),
          content,
          sources: [scope === "global" ? "manual" : scope],
        }),
      );
      setStatus(scope === "global" ? "已写入跨 Agent 统一记忆条目" : `已写入 ${scope} 专属记忆条目`);
    } catch (err) {
      setStatus(`写入失败：${errMsg(err)}`, true);
    }
  });

  render();

  return {
    refresh,
    runDreamNow,
    openSleepPreview,
    refreshModelPicker: renderTuningBar,
    focusSearch() {
      searchInputEl?.focus();
    },
    setSearchQuery(q) {
      const val = String(q || "");
      state.search.query = val;
      if (searchInputEl) {
        searchInputEl.value = val;
        searchInputEl.focus();
      }
      renderSearchFilters();
      scheduleSearch(true);
    },
    openAgentsTab() {
      state.tab = "agents";
      renderBody();
    },
    applySnapshot,
  };
}
