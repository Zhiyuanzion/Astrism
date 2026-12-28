import { api } from "../api.js";
import { escapeHtml as esc } from "../store.js";

const CALLER_LABELS = {
  all: "全部",
  chat: "主聊天",
  stella: "Stella",
  galaxia: "群聊",
  galaxia: "分光",
  background: "后台",
  mission: "任务",
};

const STATUS_LABELS = {
  injected: "已注入",
  active: "参与执行",
  skipped: "已跳过",
  dedup: "复聊去重",
  fallback: "降级回退",
  error: "错误",
  running: "运行中",
  ok: "完成",
  cancelled: "已中止",
};

function fmtTime(ms) {
  if (!ms) return "--";
  return new Date(ms).toLocaleTimeString("zh-CN", { hour12: false });
}

function fmtDur(ms) {
  if (ms == null) return "进行中";
  if (ms < 1000) return `${ms}ms`;
  return `${(ms / 1000).toFixed(1)}s`;
}

function callerLabel(c) {
  return CALLER_LABELS[c] || c || "未知";
}

function statusLabel(s) {
  return STATUS_LABELS[s] || s || "未知";
}

export function initTrace(root) {
  let visible = false;
  let traces = [];
  let selectedId = null;
  let filterCaller = "all";
  let listener = null;
  let epoch = 0;
  let refreshTimer = null;

  async function load() {
    const id = ++epoch;
    try {
      const data = await api.agentEngineListTraces();
      if (id !== epoch || !visible) return;
      if (!Array.isArray(data)) throw Error("链路接口返回格式异常");
      traces = data;
      if (!selectedId || !traces.some((t) => t.id === selectedId)) {
        const filtered = filteredTraces();
        selectedId = filtered[0]?.id || null;
      }
      render();
    } catch (err) {
      if (id !== epoch || !visible) return;
      root.innerHTML = `<div class="tr-empty"><button class="btn btn-sm" data-action="refresh">重试</button> 加载调用链路失败：${esc(String(err?.message || err))}</div>`;
    }
  }

  function filteredTraces() {
    if (filterCaller === "all") return traces;
    return traces.filter((t) => t.caller === filterCaller);
  }

  function renderFlow(trace) {
    const stages = Array.isArray(trace.stages) ? trace.stages : [];
    const entryNode = `
      <div class="tr-node-wrap">
        <div class="tr-node st-active">
          <div class="tr-node-head">
            <div class="tr-node-name">
              <span>1. 调用入口 · ${esc(callerLabel(trace.caller))}</span>
              <span class="tr-badge st-active">${esc(trace.agent)}</span>
            </div>
            <span class="tr-item-meta">${esc(fmtTime(trace.started_at_ms))} · Prompt ${trace.prompt_chars} 字</span>
          </div>
          <div class="tr-node-detail">
            ${trace.archived ? "历史摘要" : "工作目录：<code>" + esc(trace.cwd || "未绑定") + "</code>"} · 权限模式：<code>${esc(trace.permission_mode || "inherit")}</code>
            ${trace.model ? ` · 模型：<code>${esc(trace.model)}</code>` : ""}
            ${trace.thinking ? ` · 思考：<code>${esc(trace.thinking)}</code>` : ""}
          </div>
        </div>
      </div>
    `;

    const stageNodes = stages
      .map((st, idx) => {
        const cls = `st-${esc(st.status || "active")}`;
        const charsTag = st.chars > 0 ? `<span class="tr-item-meta">${st.chars} 字</span>` : "";
        const previewHtml = st.preview
          ? `<details class="tr-preview"><summary>展开注入/输出内容预览</summary><pre>${esc(st.preview)}</pre></details>`
          : "";
        return `
          <div class="tr-node-wrap">
            <div class="tr-arrow" aria-hidden="true"></div>
            <div class="tr-node ${cls}">
              <div class="tr-node-head">
                <div class="tr-node-name">
                  <span>${idx + 2}. ${esc(st.component)}</span>
                  <span class="tr-badge ${cls}">${esc(statusLabel(st.status))}</span>
                  <span style="font-weight:400;font-size:12px;color:var(--text-muted)">${esc(st.action)}</span>
                </div>
                ${charsTag}
              </div>
              <div class="tr-node-detail">${esc(st.detail || "")}</div>
              ${previewHtml}
            </div>
          </div>
        `;
      })
      .join("");

    const finalCls = `st-${esc(trace.status || "ok")}`;
    const exitNode = `
      <div class="tr-node-wrap">
        <div class="tr-arrow" aria-hidden="true"></div>
        <div class="tr-node ${finalCls}">
          <div class="tr-node-head">
            <div class="tr-node-name">
              <span>${stages.length + 2}. 执行通道与结果 · ${esc(trace.transport)}</span>
              <span class="tr-badge ${finalCls}">${esc(statusLabel(trace.status))}</span>
            </div>
            <span class="tr-item-meta">耗时 ${esc(fmtDur(trace.duration_ms))} · 回复 ${trace.reply_chars} 字</span>
          </div>
          <div class="tr-node-detail">
            ${trace.fallback_reason ? `降级原因：${esc(trace.fallback_reason)}<br/>` : ""}
            ${trace.error ? `错误：<code>${esc(trace.error)}</code>` : `已记录上下文 <b>${trace.injected_chars}</b> 字，用户输入 <b>${trace.prompt_chars}</b> 字。`}
          </div>
        </div>
      </div>
    `;

    return `
      <div class="tr-summary-card">
        <div class="tr-summary-grid">
          <div class="tr-kv"><span>来源 / Agent</span><strong>${esc(callerLabel(trace.caller))} · ${esc(trace.agent)}</strong></div>
          <div class="tr-kv"><span>实际传输通道</span><strong>${esc(trace.transport)}</strong></div>
          <div class="tr-kv"><span>权限模式</span><strong>${esc(trace.permission_mode || "inherit")}</strong></div>
          <div class="tr-kv"><span>${trace.transport === "native-agent" ? "系统与历史（工具另计）" : "已记录上下文"}</span><strong>${trace.injected_chars} 字</strong></div>
          <div class="tr-kv"><span>耗时 / 状态</span><strong>${esc(fmtDur(trace.duration_ms))} · ${esc(statusLabel(trace.status))}</strong></div>
        </div>
        <div class="tr-prompt-box">${esc(trace.archived ? "历史摘要 · 重启后不保留原文和工作目录" : trace.prompt_preview || "（空输入）")}</div>
      </div>
      <div class="tr-flow">
        <h3 class="tr-flow-title">调用组件与上下文流转链路</h3>
        ${entryNode}
        ${stageNodes}
        ${exitNode}
      </div>
    `;
  }

  function render() {
    const items = filteredTraces();
    const active = items.find((t) => t.id === selectedId) || items[0] || null;
    if (active) selectedId = active.id;

    const filterHtml = Object.entries(CALLER_LABELS)
      .map(
        ([key, label]) =>
          `<button type="button" class="tr-filter-btn ${filterCaller === key ? "is-active" : ""}" data-filter="${key}">${label} ${key === "all" ? traces.length : traces.filter(t => t.caller === key).length}</button>`
      )
      .join("");

    const listHtml = items.length
      ? items
          .map((t) => {
            const selected = active && t.id === active.id;
            const stCls = `st-${esc(t.status || "ok")}`;
            return `
              <button type="button" class="tr-item ${selected ? "is-selected" : ""}" data-trace-id="${esc(t.id)}">
                <div class="tr-item-top">
                  <div class="tr-item-title">
                    <span class="tr-caller-tag">${esc(callerLabel(t.caller))}</span>
                    <span>${esc(t.agent)}</span>
                  </div>
                  <span class="tr-badge ${stCls}">${esc(statusLabel(t.status))}</span>
                </div>
                <div class="tr-item-prompt">${esc(t.archived ? "历史摘要 · " + new Date(t.started_at_ms).toLocaleDateString() : t.prompt_preview || "（无预览）")}</div>
                <div class="tr-item-meta">
                  <span>${esc(t.transport)}</span>
                  <span>·</span>
                  <span>注入 ${t.injected_chars} 字</span>
                  <span>·</span>
                  <span>${esc(fmtDur(t.duration_ms))}</span>
                  <span>·</span>
                  <span>${esc(fmtTime(t.started_at_ms))}</span>
                </div>
              </button>
            `;
          })
          .join("")
      : `<div class="tr-empty">${traces.length ? '当前分类没有记录。<button class="btn btn-sm" data-filter="all">显示全部</button>' : "暂无调用记录。"}<br/>发起一次主聊天、Stella、群聊或分光调用后，这里会实时展示每个参与组件和注入的上下文。</div>`;

    root.innerHTML = `
      <div class="tr-shell">
        <div class="tr-head">
          <h2>调用链路透视 <small>最近 ${traces.length} / 80 条 · 重启后保留摘要</small></h2>
          <div class="tr-head-actions">
            <div class="tr-filters">${filterHtml}</div>
            <button type="button" class="btn btn-sm" data-action="refresh">刷新</button>
            <button type="button" class="btn btn-sm" data-action="clear">清空</button>
          </div>
        </div>
        <div class="tr-body">
          <div class="tr-list">${listHtml}</div>
          <div class="tr-detail">
            ${active ? renderFlow(active) : `<div class="tr-empty">选择左侧任意一条调用记录，查看本次调用中参与的组件、注入/跳过的上下文以及传输通道。</div>`}
          </div>
        </div>
      </div>
    `;
  }

  root.addEventListener("click", async (ev) => {
    const filterBtn = ev.target.closest("[data-filter]");
    if (filterBtn) {
      filterCaller = filterBtn.getAttribute("data-filter") || "all";
      render();
      return;
    }
    const itemBtn = ev.target.closest("[data-trace-id]");
    if (itemBtn) {
      selectedId = itemBtn.getAttribute("data-trace-id");
      render();
      return;
    }
    const actionBtn = ev.target.closest("[data-action]");
    if (actionBtn) {
      const act = actionBtn.getAttribute("data-action");
      if (act === "refresh") {
        await load();
      } else if (act === "clear") {
        if (!window.confirm("清空所有调用记录及本地历史摘要？")) return;
        try {
          await api.agentEngineClearTraces();
          selectedId = null;
          await load();
        } catch (err) {
          window.alert(String(err?.message || err));
        }
      }
    }
  });

  function scheduleReload() {
    if (!visible) return;
    if (refreshTimer) return;
    refreshTimer = setTimeout(() => {
      refreshTimer = null;
      load();
    }, 120);
  }

  return {
    show() {
      visible = true;
      if (!listener) {
        listener = api.listen("hub-agent-trace-updated", scheduleReload)
          .then(() => scheduleReload())
          .catch(() => { listener = null; });
      }
      load();
    },
    hide() {
      visible = false;
      ++epoch;
      clearTimeout(refreshTimer);
      refreshTimer = null;
    },
  };
}
