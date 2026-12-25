import { escapeHtml as esc } from "../../scripts/store.js";

export function createState() {
  return {
    data: {
      takeover_codex: true,
      timeout_secs: 30,
      agent_policies: { codex: true },
      agents: [],
      codex_takeover: {},
      prompt_preview: "",
      cache_entries: 0,
    },
    busy: false,
    feedback: "",
    feedbackError: false,
  };
}

export function initComposerPredictionsView(ctx, state) {
  const root = ctx.root;

  function setStatus(text, isError = false) {
    state.feedback = text;
    state.feedbackError = isError;
    const enabledCount = (state.data.agents || []).filter((a) => a.enabled).length;
    const total = (state.data.agents || []).length;
    ctx.status(
      isError ? "error" : "active",
      text || `已启用 ${enabledCount}/${total} 个 Agent · 预测模型跟随主对话`,
    );
  }

  function applySnapshot(next) {
    if (next && typeof next === "object") {
      state.data = { ...state.data, ...next };
      ctx.changed();
    }
    render();
  }

  async function refresh() {
    try {
      const next = await ctx.call("state", {});
      applySnapshot(next);
      setStatus("");
    } catch (err) {
      setStatus(String(err?.message || err), true);
      render();
    }
  }

  async function toggleAgent(agentKey, nextEnabled) {
    if (state.busy) return;
    state.busy = true;
    render();
    try {
      const next = await ctx.call("setAgentPolicies", {
        agent_policies: { [agentKey]: nextEnabled },
      });
      applySnapshot(next);
      setStatus(
        `${agentKey} 输入预测已${nextEnabled ? "启用" : "关闭"}${
          agentKey === "codex" && state.data.takeover_codex ? "（已同步 Codex 设置）" : ""
        }`,
      );
    } catch (err) {
      setStatus(String(err?.message || err), true);
    } finally {
      state.busy = false;
      render();
    }
  }

  async function toggleCodexTakeover(nextTakeover) {
    if (state.busy) return;
    state.busy = true;
    render();
    try {
      const next = await ctx.call("setAgentPolicies", {
        takeover_codex: nextTakeover,
      });
      applySnapshot(next);
      setStatus(
        nextTakeover
          ? "已接管 Codex 的 composer-predictions-enabled 设置"
          : "已释放 Codex 接管并恢复原配置",
      );
    } catch (err) {
      setStatus(String(err?.message || err), true);
    } finally {
      state.busy = false;
      render();
    }
  }

  async function syncCodex() {
    if (state.busy) return;
    state.busy = true;
    render();
    try {
      const next = await ctx.call("syncCodex", {});
      applySnapshot(next);
      setStatus("已重新同步 ~/.codex/config.toml");
    } catch (err) {
      setStatus(String(err?.message || err), true);
    } finally {
      state.busy = false;
      render();
    }
  }

  function render() {
    const d = state.data;
    const agents = d.agents || [];
    const codexInfo = d.codex_takeover || {};
    const enabledCount = agents.filter((a) => a.enabled).length;

    root.innerHTML = `
      <div class="view-header">
        <div class="view-title-group">
          <span class="view-title">输入预测</span>
          <small>实验性 · 已启用 ${enabledCount} / ${agents.length} 个 Agent · 缓存 ${d.cache_entries || 0} 条</small>
        </div>
        <div class="cp-head-actions">
          <button type="button" class="btn btn-sm" data-cp-refresh ${state.busy ? "disabled" : ""}>刷新</button>
          <button type="button" class="btn btn-sm" data-cp-settings>插件设置</button>
        </div>
      </div>

      <div class="cp-scroll">
        <div class="cp-warning-card" role="note">
          <div class="cp-warning-title">实验性功能 · Token 消耗提示</div>
          <p>每轮对话结束后都会使用<strong>当前主对话模型</strong>额外发起一次预测采样，可能导致 Token 消耗大幅度增加。已严格保持系统提示词、MCP 工具与会话前缀一致以最大化 KV / Prompt Cache 命中率；输入框按 <code>Tab</code> 采纳为可编辑草稿，按 <code>Esc</code> 忽略。</p>
        </div>

        ${
          state.feedback
            ? `<div class="cp-feedback ${state.feedbackError ? "is-error" : ""}" role="status">${esc(state.feedback)}</div>`
            : ""
        }

        <section class="cp-card">
          <div class="cp-card-head">
            <div>
              <h3>按 Agent 单独配置</h3>
              <p>所有 Agent 的预测模型均严格跟随当前主对话模型，不在预测时切换模型。</p>
            </div>
          </div>
          <div class="cp-agent-list">
            ${agents
              .map(
                (a) => `
              <div class="cp-agent-row ${a.agent_plugin_disabled ? "is-muted" : ""}">
                <div class="cp-agent-info">
                  <div class="cp-agent-title">
                    <strong>${esc(a.name)}</strong>
                    <code>${esc(a.key)}</code>
                    ${a.key === "codex" && d.takeover_codex ? '<span class="cp-badge is-accent">接管原生设置</span>' : ""}
                    ${a.agent_plugin_disabled ? '<span class="cp-badge">Agent 已停用</span>' : ""}
                  </div>
                  <div class="cp-agent-sub">${esc(a.strategy_desc || "")}</div>
                </div>
                <button
                  type="button"
                  role="switch"
                  class="plugin-toggle"
                  aria-checked="${a.enabled ? "true" : "false"}"
                  aria-label="为 ${esc(a.name)} 启用输入预测"
                  data-cp-agent="${esc(a.key)}"
                  data-cp-next="${a.enabled ? "false" : "true"}"
                  ${state.busy ? "disabled" : ""}
                >
                  <span>${a.enabled ? "已启用" : "已关闭"}</span><i></i>
                </button>
              </div>
            `,
              )
              .join("")}
          </div>
        </section>

        <section class="cp-card">
          <div class="cp-card-head">
            <div>
              <h3>Codex 原生设置接管</h3>
              <p>同步管理 <code>~/.codex/config.toml</code> 中的 <code>[desktop] composer-predictions-enabled</code>，停用插件或关闭接管时自动恢复原值。</p>
            </div>
            <div class="cp-card-actions">
              <button type="button" class="btn btn-sm" data-cp-sync-codex ${state.busy ? "disabled" : ""}>立即同步</button>
              <button
                type="button"
                role="switch"
                class="plugin-toggle"
                aria-checked="${d.takeover_codex ? "true" : "false"}"
                data-cp-takeover="${d.takeover_codex ? "false" : "true"}"
                ${state.busy ? "disabled" : ""}
              >
                <span>${d.takeover_codex ? "接管中" : "未接管"}</span><i></i>
              </button>
            </div>
          </div>
          <div class="cp-meta-grid">
            <div><span>配置文件</span><code>${esc(codexInfo.config_path || "未检测到 ~/.codex/config.toml")}</code></div>
            <div><span>当前值</span><strong>${codexInfo.current_value === true ? "true" : codexInfo.current_value === false ? "false" : "未设置"}</strong></div>
            <div><span>接管前原值</span><strong>${esc(codexInfo.original_setting || "未记录")}</strong></div>
            <div><span>同步状态</span><strong>${codexInfo.in_sync ? "已同步" : "待同步"}</strong></div>
          </div>
        </section>

        <section class="cp-card">
          <div class="cp-card-head">
            <div>
              <h3>前缀缓存与预测提示词</h3>
              <p>严格保留主对话系统提示词、工具列表与历史消息前缀，仅在末尾追加以下结构化 JSON 指令。</p>
            </div>
          </div>
          <pre class="cp-prompt-pre">${esc(d.prompt_preview || "")}</pre>
        </section>
      </div>
    `;
  }

  ctx.listen(root, "click", (e) => {
    const btn = e.target.closest("button");
    if (!btn || btn.disabled) return;
    if (btn.hasAttribute("data-cp-refresh")) {
      void refresh();
      return;
    }
    if (btn.hasAttribute("data-cp-settings")) {
      ctx.settings.open();
      return;
    }
    if (btn.hasAttribute("data-cp-sync-codex")) {
      void syncCodex();
      return;
    }
    if (btn.hasAttribute("data-cp-takeover")) {
      void toggleCodexTakeover(btn.dataset.cpTakeover === "true");
      return;
    }
    if (btn.dataset.cpAgent) {
      void toggleAgent(btn.dataset.cpAgent, btn.dataset.cpNext === "true");
    }
  });

  render();

  return {
    refresh,
    applySnapshot,
    syncCodex,
  };
}
